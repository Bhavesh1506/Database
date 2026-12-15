//! Single-owner page cache. Pool metadata and page bytes have separate borrows.
use crate::{DiskManager, Error, PageId, RecordId, Result, SlottedPage};
#[cfg(test)]
#[path = "write_failure.rs"]
mod write_failure;
use std::{
    cell::{Cell, Ref, RefCell},
    collections::HashMap,
    rc::Rc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    /// Successful DiskManager::read calls, even if later write-back fails.
    pub reads: u64,
    /// Successful writes of dirty pages. Allocations are counted separately.
    pub writes: u64,
    pub allocations: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameId(usize);

struct Frame {
    page: RefCell<SlottedPage>,
    dirty: Cell<bool>,
}

/// A guard holds one pin. Dropping it releases exactly that pin.
#[must_use = "keep the guard alive while the page must stay resident"]
pub struct PageGuard<'pool> {
    pool: &'pool BufferPoolManager,
    frame: Rc<Frame>,
}

impl PageGuard<'_> {
    pub fn id(&self) -> PageId {
        self.read().id()
    }
    pub fn pin_count(&self) -> usize {
        // One strong reference belongs to the frame table.
        Rc::strong_count(&self.frame) - 1
    }
    pub fn read(&self) -> Ref<'_, SlottedPage> {
        self.frame.page.borrow()
    }

    // Never expose &mut SlottedPage. A caller could swap in a different page ID.
    fn edit<T>(&self, op: impl FnOnce(&mut SlottedPage) -> Result<(T, bool)>) -> Result<T> {
        let mut page = self
            .frame
            .page
            .try_borrow_mut()
            .map_err(|_| Error::PageBorrowed)?;
        let (result, changed) = op(&mut page)?;
        if changed {
            self.frame.dirty.set(true);
        }
        Ok(result)
    }
    pub fn insert(&self, bytes: &[u8]) -> Result<RecordId> {
        self.edit(|page| Ok((page.insert(bytes)?, true)))
    }
    pub fn delete(&self, id: RecordId) -> Result<bool> {
        self.edit(|page| {
            let deleted = page.delete(id)?;
            Ok((deleted, deleted))
        })
    }
    pub fn compact(&self) -> Result<()> {
        self.edit(|page| {
            page.compact();
            Ok(((), true))
        })
    }
    pub fn flush(&self) -> Result<()> {
        self.pool.flush_page(self.id())
    }
    pub(crate) fn replace(&self, id: RecordId, data: &[u8]) -> Result<()> {
        self.edit(|page| {
            page.replace(id, data)?;
            Ok(((), true))
        })
    }
}

/// Call sync before closing to observe write and synchronization errors.
pub struct BufferPoolManager {
    state: RefCell<State>,
}

struct State {
    disk: DiskManager,
    capacity: usize,
    frames: Vec<Rc<Frame>>,
    table: HashMap<PageId, FrameId>,
    // One entry per resident frame, oldest fetch first.
    lru: Vec<FrameId>,
    stats: CacheStats,
}

impl State {
    fn validate(&self, id: PageId) -> Result<()> {
        if id.0 == 0 || id.0 > self.disk.page_count() {
            return Err(Error::InvalidPage(id));
        }
        Ok(())
    }

    fn target(&mut self) -> Result<FrameId> {
        if self.frames.len() < self.capacity {
            self.frames
                .try_reserve(1)
                .map_err(|_| Error::InvalidCapacity)?;
            self.table
                .try_reserve(1)
                .map_err(|_| Error::InvalidCapacity)?;
            self.lru
                .try_reserve(1)
                .map_err(|_| Error::InvalidCapacity)?;
            return Ok(FrameId(self.frames.len()));
        }
        self.lru
            .iter()
            .copied()
            .find(|f| Rc::strong_count(&self.frames[f.0]) == 1)
            .ok_or(Error::AllPinned)
    }

    fn write_back(&mut self, f: FrameId) -> Result<()> {
        let frame = &self.frames[f.0];
        if frame.dirty.get() {
            self.disk.write(&frame.page.borrow())?;
            self.stats.writes = self.stats.writes.saturating_add(1);
            frame.dirty.set(false);
        }
        Ok(())
    }

    // No fallible storage calls after we start replacing the old mapping.
    fn install(&mut self, f: FrameId, page: SlottedPage) {
        let id = page.id();
        if f.0 == self.frames.len() {
            self.frames.push(Rc::new(Frame {
                page: RefCell::new(page),
                dirty: Cell::new(false),
            }));
            self.lru.push(f);
        } else {
            let frame = Rc::get_mut(&mut self.frames[f.0]).expect("victim is unpinned");
            debug_assert!(!frame.dirty.get());
            self.table.remove(&frame.page.get_mut().id());
            frame.page = RefCell::new(page);
            self.stats.evictions = self.stats.evictions.saturating_add(1);
        }
        self.table.insert(id, f);
    }

    fn pin(&mut self, f: FrameId) -> Rc<Frame> {
        let pos = self
            .lru
            .iter()
            .position(|&x| x == f)
            .expect("resident frame has one LRU entry");
        timed!("lru_rotate", self.lru[pos..].rotate_left(1));
        Rc::clone(&self.frames[f.0])
    }
}

impl BufferPoolManager {
    pub(crate) fn disk<T>(&self, op: impl FnOnce(&mut DiskManager) -> T) -> T {
        op(&mut self.state.borrow_mut().disk)
    }
    pub(crate) fn invalidate(&mut self) {
        let state = self.state.get_mut();
        state.frames.clear();
        state.table.clear();
        state.lru.clear();
    }
    #[cfg(test)]
    pub(crate) fn replace_test_disk(&self, disk: DiskManager) {
        self.state.borrow_mut().disk = disk;
    }

    /// Grow metadata and page storage on demand up to the frame limit.
    pub fn new(disk: DiskManager, capacity: usize) -> Result<Self> {
        Self::check_capacity(capacity)?;
        Ok(Self {
            state: RefCell::new(State {
                disk,
                capacity,
                frames: Vec::new(),
                table: HashMap::new(),
                lru: Vec::new(),
                stats: CacheStats::default(),
            }),
        })
    }
    pub fn capacity(&self) -> usize {
        self.state.borrow().capacity
    }
    pub(crate) fn check_capacity(capacity: usize) -> Result<()> {
        if capacity == 0 || capacity > u32::MAX as usize {
            return Err(Error::InvalidCapacity);
        }
        Ok(())
    }
    pub fn resident_count(&self) -> usize {
        self.state.borrow().frames.len()
    }
    pub fn page_count(&self) -> u32 {
        self.state.borrow().disk.page_count()
    }
    pub fn contains(&self, id: PageId) -> bool {
        self.state.borrow().table.contains_key(&id)
    }
    pub fn stats(&self) -> CacheStats {
        self.state.borrow().stats
    }

    pub fn fetch(&self, id: PageId) -> Result<PageGuard<'_>> {
        let mut s = self.state.borrow_mut();
        s.validate(id)?;
        let f = if let Some(&f) = s.table.get(&id) {
            s.stats.hits = s.stats.hits.saturating_add(1);
            f
        } else {
            s.stats.misses = s.stats.misses.saturating_add(1);
            let f = s.target()?;
            // Stage a validated image before touching the victim.
            let page = timed!("read_page", s.disk.read(id))?;
            s.stats.reads = s.stats.reads.saturating_add(1);
            if f.0 < s.frames.len() {
                s.write_back(f)?;
            }
            s.install(f, page);
            f
        };
        Ok(PageGuard {
            pool: self,
            frame: s.pin(f),
        })
    }

    /// Check room and finish required write-back before extending the file.
    pub fn allocate(&self) -> Result<PageGuard<'_>> {
        self.allocate_records(&[])
    }
    pub(crate) fn allocate_records(&self, records: &[&[u8]]) -> Result<PageGuard<'_>> {
        let mut s = self.state.borrow_mut();
        let f = s.target()?;
        if f.0 < s.frames.len() {
            s.write_back(f)?;
        }
        let page = s.disk.allocate_records(records)?;
        s.stats.allocations = s.stats.allocations.saturating_add(1);
        s.install(f, page);
        Ok(PageGuard {
            pool: self,
            frame: s.pin(f),
        })
    }

    /// An allocated but nonresident page has nothing pending in this pool.
    pub fn flush_page(&self, id: PageId) -> Result<()> {
        let mut s = self.state.borrow_mut();
        s.validate(id)?;
        if let Some(&f) = s.table.get(&id) {
            s.write_back(f)?;
        }
        Ok(())
    }

    pub fn flush_all(&self) -> Result<()> {
        let mut s = self.state.borrow_mut();
        for i in 0..s.frames.len() {
            s.write_back(FrameId(i))?;
        }
        Ok(())
    }

    /// Flush cached changes, then ask the operating system to sync the file.
    pub fn sync(&self) -> Result<()> {
        self.flush_all()?;
        self.state.borrow().disk.sync()
    }
}

impl Drop for BufferPoolManager {
    fn drop(&mut self) {
        // Drop cannot return an error. Explicit sync is the observable close path.
        if let Err(error) = self.flush_all() {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "StrataDB: dirty pages remain at drop: {error}"
            );
        }
    }
}

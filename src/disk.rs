use crate::{Error, PAGE_SIZE, PageId, Result, SlottedPage, format::*};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    rc::Rc,
};

#[cfg(test)]
mod crash;
#[cfg(test)]
mod measure;
mod wal;
/// Retain the OS ownership handle until the last session and owner disappear.
pub(crate) struct Owner {
    file: File,
    path: std::path::PathBuf,
    log: wal::Log,
}
impl Owner {
    pub(crate) fn new(disk: &DiskManager, path: &Path) -> Result<Self> {
        Ok(Self {
            file: disk.file.try_clone()?,
            path: path.canonicalize()?,
            log: disk.log.clone().ok_or(Error::WrongFormat)?,
        })
    }
    pub(crate) fn replacement(
        &self,
        disk: &mut DiskManager,
        generation: u64,
    ) -> Result<Option<(DiskManager, u64)>> {
        span!("recheck");
        let (current, count) = self.log.attach(&mut disk.file)?;
        if current.generation < generation
            || (current.generation == generation && count != disk.count)
        {
            return Err(Error::RecoveryRequired(
                "committed generation or page count regressed",
            ));
        }
        if current.generation == generation {
            return Ok(None);
        }
        // Transfer this reader's cursor to a completely fresh pool. The stale worker
        // is destroyed before the new cursor is used, and cannot publish or flush.
        Ok(Some(Self::attached(
            disk.file.try_clone()?,
            current,
            count,
            false,
        )))
    }
    pub(crate) fn worker(&self, writer: bool) -> Result<(DiskManager, u64)> {
        span!("attach");
        // try_clone shares the seek position. Only the exclusive writer can use it.
        let mut file = if writer {
            self.file.try_clone()?
        } else {
            File::open(&self.path)?
        };
        let (log, count) = self.log.attach(&mut file)?;
        Ok(Self::attached(file, log, count, writer))
    }
    fn attached(file: File, log: wal::Log, count: u32, writer: bool) -> (DiskManager, u64) {
        let generation = log.generation;
        (
            DiskManager {
                file,
                count,
                kind: FileKind::Relational,
                log: writer.then_some(log),
                wal_bytes: 0,
                stage: Stage {
                    count,
                    ..Default::default()
                },
                limit: MAX_PAGES,
            },
            generation,
        )
    }
}
/// One caller owns the database and coordinates all page copies.
pub struct DiskManager {
    pub(crate) stage: Stage,
    pub(crate) limit: usize,
    file: File,
    log: Option<wal::Log>,
    pub(crate) wal_bytes: u64,
    count: u32,
    kind: FileKind,
}
#[derive(Default, Clone)]
pub(crate) struct Stage {
    pub(crate) images: BTreeMap<PageId, Rc<Block>>,
    pub(crate) count: u32,
}
pub(crate) const MAX_PAGES: usize = 4096;

// Widen before multiplication. Even u32::MAX + 1 pages fit in u64.
fn offset(id: PageId) -> u64 {
    u64::from(id.0) * PAGE_SIZE as u64
}

impl DiskManager {
    #[cfg(test)]
    pub(crate) fn use_read_only_handle(&mut self, path: &Path) -> Result<()> {
        self.file = File::open(path)?;
        Ok(())
    }

    /// Exclusively create a new file. Existing paths are never truncated.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        Self::create_kind(path, FileKind::Raw)
    }
    pub(crate) fn create_kind(path: impl AsRef<Path>, kind: FileKind) -> Result<Self> {
        let path = path.as_ref();
        let mut file = wal::handle(path, kind, true)?;
        let log = if matches!(kind, FileKind::Relational) {
            Some(wal::Log::create(path, &mut file)?)
        } else {
            file.write_all(&metadata(0, kind))?;
            None
        };
        Ok(Self {
            log,
            wal_bytes: 0,
            stage: Stage::default(),
            limit: MAX_PAGES,
            file,
            count: 0,
            kind,
        })
    }

    /// Verify metadata and exact file length. Each data page is validated on read.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_kind(path, FileKind::Raw)
    }
    pub(crate) fn open_kind(path: impl AsRef<Path>, kind: FileKind) -> Result<Self> {
        let path = path.as_ref();
        let mut file = wal::handle(path, kind, false)?;
        let (log, count) = if matches!(kind, FileKind::Relational) {
            let (log, count) = wal::Log::recover(path, &mut file)?;
            (Some(log), count)
        } else {
            let mut b = [0; PAGE_SIZE];
            file.read_exact(&mut b)?;
            (None, parse_metadata(&b, kind)?)
        };
        if file.metadata()?.len() != offset(PageId(count)) + PAGE_SIZE as u64 {
            return Err(Error::Corrupt("file length disagrees with page count"));
        }
        Ok(Self {
            log,
            wal_bytes: 0,
            file,
            count,
            kind,
            stage: Stage {
                count,
                ..Default::default()
            },
            limit: MAX_PAGES,
        })
    }
    pub fn page_count(&self) -> u32 {
        self.stage.count
    }

    fn seek_page(&mut self, id: PageId) -> Result<()> {
        if id.0 == 0 || id.0 > self.page_count() {
            return Err(Error::InvalidPage(id));
        }
        self.file.seek(SeekFrom::Start(offset(id)))?;
        Ok(())
    }

    /// Append first, then publish the count. On an I/O error close and inspect the file.
    pub fn allocate(&mut self) -> Result<SlottedPage> {
        self.allocate_records(&[])
    }
    pub(crate) fn allocate_records(&mut self, records: &[&[u8]]) -> Result<SlottedPage> {
        let next = self.page_count().checked_add(1).ok_or(Error::PageLimit)?;
        let id = PageId(next);
        let mut page = SlottedPage::empty(id);
        for record in records {
            page.insert(record)?;
        }
        if matches!(self.kind, FileKind::Relational) {
            self.stage_page(&page)?;
            self.stage.count = next;
            return Ok(page);
        }
        if self.file.seek(SeekFrom::End(0))? != offset(id) {
            return Err(Error::Corrupt("unexpected file length before allocation"));
        }
        self.file.write_all(&page.encoded())?;
        self.file.rewind()?;
        self.file.write_all(&metadata(next, self.kind))?;
        self.count = next;
        self.stage.count = next;
        Ok(page)
    }

    pub fn read(&mut self, id: PageId) -> Result<SlottedPage> {
        #[cfg(test)]
        crate::shared::tests::read_probe();
        if let Some(bytes) = self.stage.images.get(&id) {
            return SlottedPage::decode(id, **bytes);
        }
        self.seek_page(id)?;
        let mut b = [0; PAGE_SIZE];
        self.file.read_exact(&mut b)?;
        timed!("page_decode", SlottedPage::decode(id, b))
    }
    pub fn write(&mut self, page: &SlottedPage) -> Result<()> {
        self.seek_page(page.id())?;
        if matches!(self.kind, FileKind::Relational) {
            return self.stage_page(page);
        }
        self.file.write_all(&page.encoded())?;
        Ok(())
    }
    /// Request synchronization of file data and metadata through the OS.
    pub fn sync(&self) -> Result<()> {
        Ok(self.file.sync_all()?)
    }
    fn stage_page(&mut self, page: &SlottedPage) -> Result<()> {
        if self.log.is_none() {
            return Err(Error::Transaction("read-only worker"));
        }
        if self.stage.images.len() >= self.limit && !self.stage.images.contains_key(&page.id()) {
            return Err(Error::Transaction("page staging limit exceeded"));
        }
        timed!(
            "stage_image",
            self.stage.images.insert(page.id(), Rc::new(page.encoded()))
        );
        Ok(())
    }
    pub(crate) fn publish(&mut self, id: u64) -> Result<()> {
        self.wal_bytes = 0;
        if self.stage.images.is_empty() {
            return Ok(());
        }
        let log = self.log.as_mut().ok_or(Error::WrongFormat)?;
        self.wal_bytes = log.commit(&mut self.file, self.count, &self.stage, id)?;
        self.count = self.stage.count;
        self.stage.images.clear();
        Ok(())
    }
    pub(crate) fn generation(&self) -> u64 {
        self.log.as_ref().map_or(0, |log| log.generation)
    }
    pub(crate) fn upgrade(source: &Path, target: &Path) -> Result<()> {
        wal::upgrade(source, target)
    }
}

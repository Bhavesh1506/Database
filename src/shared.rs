//! Database-wide FIFO leases. The thread-local Database never crosses a thread boundary.
use crate::{
    Database, DiskManager, Error, Result, TransactionState,
    disk::Owner,
    format::FileKind,
    sql::{self, Output, SqlResult, Statement},
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};
#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    ReadOnly,
    Write,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct LockStatus {
    pub readers: usize,
    pub writer: Option<u64>,
    pub waiting_readers: usize,
    pub waiting_writers: usize,
    pub blocked: bool,
}

#[derive(Default)]
struct State {
    next: u64,
    readers: usize,
    writer: Option<u64>,
    queue: VecDeque<(u64, Mode)>,
    blocked: bool,
}
struct Inner {
    idle: AtomicUsize,
    owner: Owner,
    frames: usize,
    state: Mutex<State>,
    changed: Condvar,
}
const FENCED: Error = Error::RecoveryRequired("shared owner blocked, drop all sessions and reopen");

impl Inner {
    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| FENCED)
    }
    fn acquire(self: &Arc<Self>, id: u64, mode: Mode, timeout: Duration) -> Result<Lease> {
        span!("acquire");
        let start = Instant::now();
        let mut state = self.lock()?;
        state.queue.push_back((id, mode));
        let mut waited = false;
        loop {
            let expired = waited && start.elapsed() >= timeout;
            if expired || state.blocked {
                state.queue.retain(|(who, _)| *who != id);
                self.changed.notify_all();
                return Err(if state.blocked {
                    FENCED
                } else {
                    Error::LockTimeout
                });
            }
            // Only the head enters. A granted reader immediately wakes the next compatible reader.
            if state.queue.front() == Some(&(id, mode))
                && state.writer.is_none()
                && (mode == Mode::ReadOnly || state.readers == 0)
            {
                state.queue.pop_front();
                match mode {
                    Mode::ReadOnly => state.readers += 1,
                    Mode::Write => state.writer = Some(id),
                }
                self.changed.notify_all();
                return Ok(Lease {
                    inner: self.clone(),
                    contended: waited,
                    mode,
                    fence: false,
                });
            }
            let remaining = timeout.saturating_sub(start.elapsed());
            waited = true;
            state = self
                .changed
                .wait_timeout(state, remaining)
                .map_err(|_| FENCED)?
                .0;
        }
    }
}

struct Lease {
    contended: bool,
    inner: Arc<Inner>,
    mode: Mode,
    fence: bool,
}
impl Drop for Lease {
    fn drop(&mut self) {
        span!("release");
        // Poisoned coordination stays inaccessible. Drop must still wake waiters.
        let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        state.blocked |= self.fence;
        match self.mode {
            Mode::ReadOnly => state.readers -= 1,
            Mode::Write => state.writer = None,
        }
        self.inner.changed.notify_all();
    }
}
// The counter only limits retention. A slot conveys no authority to read pages.
struct IdleSlot(Arc<Inner>);
impl Drop for IdleSlot {
    fn drop(&mut self) {
        self.0.idle.fetch_sub(1, Ordering::Relaxed);
    }
}
struct CachedReader {
    db: Database,
    generation: u64,
    _slot: IdleSlot,
}
// Non-cacheable workers drop their frames before unlocking.
struct Work {
    db: Database,
    generation: u64,
    reusable: bool,
    lease: Lease,
}
impl Work {
    fn publishing<T>(&mut self, op: impl FnOnce(&mut Database) -> T) -> T {
        // If publication unwinds, leave the fence armed for Lease::drop.
        self.lease.fence = true;
        let result = op(&mut self.db);
        self.lease.fence = self.db.transaction_state() == TransactionState::RecoveryRequired;
        result
    }
}

/// Clone this owner into threads. Create each session on the thread that executes it.
#[derive(Clone)]
pub struct SharedDatabase(Arc<Inner>);
impl SharedDatabase {
    pub fn open(path: impl AsRef<Path>, frames: usize) -> Result<Self> {
        Self::initialize(path.as_ref(), frames, false)
    }
    pub fn create(path: impl AsRef<Path>, frames: usize) -> Result<Self> {
        Self::initialize(path.as_ref(), frames, true)
    }
    fn initialize(path: &Path, frames: usize, create: bool) -> Result<Self> {
        crate::BufferPoolManager::check_capacity(frames)?;
        let disk = if create {
            DiskManager::create_kind(path, FileKind::Relational)?
        } else {
            DiskManager::open_kind(path, FileKind::Relational)?
        };
        let owner = Owner::new(&disk, path)?;
        // Recover and validate once before any worker can be created.
        drop(Database::load(disk, frames)?);
        Ok(Self(Arc::new(Inner {
            idle: AtomicUsize::new(0),
            owner,
            frames,
            state: Mutex::default(),
            changed: Condvar::new(),
        })))
    }
    pub fn session(&self) -> Result<SharedSession> {
        let mut state = self.0.lock()?;
        if state.blocked {
            return Err(FENCED);
        }
        state.next = state
            .next
            .checked_add(1)
            .ok_or(Error::Transaction("session IDs exhausted"))?;
        Ok(SharedSession {
            inner: self.0.clone(),
            id: state.next,
            timeout: Duration::from_secs(5),
            last_wait: Duration::ZERO,
            contended: false,
            active: None,
            cached: None,
            reuses: 0,
        })
    }
    pub fn locks(&self) -> Result<LockStatus> {
        let s = self.0.lock()?;
        let waiting_writers = s
            .queue
            .iter()
            .filter(|(_, mode)| *mode == Mode::Write)
            .count();
        Ok(LockStatus {
            readers: s.readers,
            writer: s.writer,
            waiting_readers: s.queue.len() - waiting_writers,
            waiting_writers,
            blocked: s.blocked,
        })
    }
}

/// One independent SQL session. Dropping an active session discards its private overlay.
pub struct SharedSession {
    inner: Arc<Inner>,
    id: u64,
    timeout: Duration,
    last_wait: Duration,
    contended: bool,
    active: Option<Work>,
    cached: Option<CachedReader>,
    reuses: u64,
}
impl SharedSession {
    pub fn reader_reuses(&self) -> u64 {
        self.reuses
    }
    fn retain(&mut self, work: Work) {
        if work.reusable
            && work.lease.mode == Mode::ReadOnly
            && work.db.transaction_state() == TransactionState::Idle
            && self
                .inner
                .idle
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < 8).then_some(n + 1)
                })
                .is_ok()
        {
            self.cached = Some(CachedReader {
                db: work.db,
                generation: work.generation,
                _slot: IdleSlot(self.inner.clone()),
            });
        }
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn mode(&self) -> Option<Mode> {
        self.active.as_ref().map(|w| w.lease.mode)
    }
    /// Applies to queue admission, not execution or I/O. Zero tries once.
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }
    pub fn last_lock_wait(&self) -> Duration {
        self.last_wait
    }
    /// Whether the last successful acquisition had to wait for another request.
    pub fn last_contended(&self) -> bool {
        self.contended
    }
    /// Resident page payload only, excluding maps, snapshots, and query memory.
    pub fn resident_page_bytes(&self) -> usize {
        self.active
            .as_ref()
            .map(|work| work.db.resident_page_bytes())
            .or_else(|| self.cached.as_ref().map(|c| c.db.resident_page_bytes()))
            .unwrap_or(0)
    }
    fn worker(&mut self, mode: Mode) -> Result<Work> {
        let start = Instant::now();
        let grant = self.inner.acquire(self.id, mode, self.timeout);
        self.last_wait = start.elapsed();
        let mut lease = grant?;
        self.contended = lease.contended;
        let (disk, generation) = if let Some(cached) = self.cached.take()
            && mode == Mode::ReadOnly
        {
            if let Some(replacement) = cached
                .db
                .reader_replacement(&self.inner.owner, cached.generation)
                .inspect_err(|_| lease.fence = true)?
            {
                replacement
            } else {
                self.reuses = self.reuses.saturating_add(1);
                return Ok(Work {
                    db: cached.db,
                    generation: cached.generation,
                    reusable: true,
                    lease,
                });
            }
        } else {
            self.inner
                .owner
                .worker(mode == Mode::Write)
                .inspect_err(|_| lease.fence = true)?
        };
        let db = Database::load(disk, self.inner.frames).inspect_err(|_| lease.fence = true)?;
        Ok(Work {
            db,
            lease,
            generation,
            reusable: mode == Mode::ReadOnly,
        })
    }
    fn start(&mut self, mode: Mode) -> Result<()> {
        if self.active.is_some() {
            return Err(Error::Transaction("already active"));
        }
        let mut work = self.worker(mode)?;
        match mode {
            Mode::ReadOnly => work.db.begin_read_only()?,
            Mode::Write => work.db.begin()?,
        }
        self.active = Some(work);
        Ok(())
    }
    pub fn begin(&mut self) -> Result<()> {
        self.start(Mode::Write)
    }
    pub fn begin_read_only(&mut self) -> Result<()> {
        self.start(Mode::ReadOnly)
    }
    fn take(&mut self) -> Result<Work> {
        self.active
            .take()
            .ok_or(Error::Transaction("no active transaction"))
    }
    pub fn commit(&mut self) -> Result<()> {
        let mut work = self.take()?;
        if work.lease.mode == Mode::Write {
            work.publishing(Database::commit)
        } else {
            work.db.commit()?;
            self.retain(work);
            Ok(())
        }
    }
    pub fn rollback(&mut self) -> Result<()> {
        self.take()?.db.rollback()
    }
    pub fn close(mut self) -> Result<()> {
        if self.active.is_some() {
            self.rollback()?;
        }
        Ok(())
    }
    pub fn execute(&mut self, sql: &str) -> SqlResult<Output> {
        let statement = timed!("parse", sql::parse(sql))?;
        let mode = match statement {
            Statement::Begin => {
                self.begin()?;
                return Ok(Output::changed(0));
            }
            Statement::BeginReadOnly => {
                self.begin_read_only()?;
                return Ok(Output::changed(0));
            }
            Statement::Commit => {
                self.commit()?;
                return Ok(Output::changed(0));
            }
            Statement::Rollback => {
                self.rollback()?;
                return Ok(Output::changed(0));
            }
            Statement::Select(..) => Mode::ReadOnly,
            _ => Mode::Write,
        };
        let run = |db: &mut Database| sql::Session::new(db).execute_statement(statement);
        if let Some(mut work) = self.active.take() {
            // An unwinding statement drops its entire private worker, even if the caller catches the panic.
            let result = if mode == Mode::Write && work.lease.mode == Mode::ReadOnly {
                Err(Error::Transaction("cannot upgrade a read-only transaction").into())
            } else {
                run(&mut work.db)
            };
            work.reusable &= result.is_ok();
            self.active = Some(work);
            result
        } else {
            let mut work = self.worker(mode)?;
            if mode == Mode::Write {
                work.publishing(run)
            } else {
                let output = run(&mut work.db)?;
                self.retain(work);
                Ok(output)
            }
        }
    }
}

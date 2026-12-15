use super::*;
use crate::disk::{MAX_PAGES, Stage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransactionState {
    #[default]
    Idle,
    Active(u64),
    RecoveryRequired,
}

#[derive(Default)]
pub(super) struct Manager {
    pub(super) start: Option<Snapshot>,
    nested: bool,
    read_only: bool,
    blocked: bool,
    pub(super) id: u64,
    peak: usize,
}
pub(super) struct Snapshot {
    heaps: Vec<HeapTable>,
    indexes: Vec<Tree>,
    free: Vec<PageId>,
    stage: Stage,
}
impl Database {
    pub fn transaction_state(&self) -> TransactionState {
        if self.tx.blocked {
            TransactionState::RecoveryRequired
        } else if self.tx.start.is_some() {
            TransactionState::Active(self.tx.id)
        } else {
            TransactionState::Idle
        }
    }
    pub(crate) fn access(&self) -> Result<()> {
        if self.tx.blocked {
            return Err(Error::RecoveryRequired("database handle blocked"));
        }
        Ok(())
    }
    pub fn set_staging_limit(&mut self, pages: usize) -> Result<()> {
        self.access()?;
        if self.tx.start.is_some() || !(1..=MAX_PAGES).contains(&pages) {
            return Err(Error::Transaction("set 1..4096 pages while idle"));
        }
        self.pool.disk(|d| d.limit = pages);
        Ok(())
    }
    pub fn peak_staged_bytes(&self) -> usize {
        self.tx.peak * crate::PAGE_SIZE
    }
    fn snapshot(&self) -> Snapshot {
        span!("savepoint_copy");
        Snapshot {
            heaps: self.heaps.clone(),
            indexes: self.indexes.clone(),
            free: self.free.clone(),
            stage: self.pool.disk(|d| d.stage.clone()),
        }
    }
    fn restore(&mut self, s: Snapshot) {
        self.pool.invalidate();
        self.pool.disk(|d| d.stage = s.stage);
        self.heaps = s.heaps;
        self.indexes = s.indexes;
        self.free = s.free;
        self.poisoned = false;
    }
    pub fn begin(&mut self) -> Result<()> {
        self.ready()?;
        if self.tx.start.is_some() {
            return Err(Error::Transaction("already active"));
        }
        self.tx.id = self
            .tx
            .id
            .checked_add(1)
            .ok_or(Error::Transaction("id exhausted"))?;
        self.tx.start = Some(self.snapshot());
        self.tx.read_only = false;
        self.tx.peak = 0;
        Ok(())
    }
    pub fn begin_read_only(&mut self) -> Result<()> {
        self.begin()?;
        self.tx.read_only = true;
        Ok(())
    }
    pub fn rollback(&mut self) -> Result<()> {
        self.access()?;
        let start = self
            .tx
            .start
            .take()
            .ok_or(Error::Transaction("no active transaction"))?;
        self.restore(start);
        Ok(())
    }
    pub fn commit(&mut self) -> Result<()> {
        self.ready()?;
        let start = self
            .tx
            .start
            .take()
            .ok_or(Error::Transaction("no active transaction"))?;
        // Each completed statement has flushed all dirty frames into the overlay.
        if let Err(e) = self.pool.disk(|d| d.publish(self.tx.id)) {
            self.restore(start);
            self.tx.blocked = true;
            return Err(e);
        }
        Ok(())
    }
    // Row calls inside one SQL mutation share its single savepoint.
    pub(crate) fn statement<T, E: From<Error>>(
        &mut self,
        work: impl FnOnce(&mut Self) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.ready()?;
        if self.tx.start.is_some() && self.tx.read_only {
            return Err(Error::Transaction("read-only transaction").into());
        }
        if self.tx.nested {
            return work(self);
        }
        let auto = self.tx.start.is_none();
        if auto {
            self.begin()?;
        }
        let save = (!auto).then(|| self.snapshot());
        self.tx.nested = true;
        let result = work(self).and_then(|out| {
            self.flush()?;
            Ok(out)
        });
        self.tx.nested = false;
        match result {
            Err(e) => {
                if let Some(s) = save {
                    self.restore(s);
                } else {
                    self.rollback()?;
                }
                Err(e)
            }
            Ok(out) => {
                // Count shared images only once while the statement savepoint is live.
                let pages = self.pool.disk(|d| {
                    let retained = save.as_ref().map_or(0, |s| {
                        s.stage
                            .images
                            .iter()
                            .filter(|(id, old)| {
                                d.stage
                                    .images
                                    .get(id)
                                    .is_none_or(|new| !std::rc::Rc::ptr_eq(old, new))
                            })
                            .count()
                    });
                    d.stage.images.len() + retained
                });
                self.tx.peak = self.tx.peak.max(pages);
                if auto {
                    self.commit()?;
                }
                Ok(out)
            }
        }
    }
}

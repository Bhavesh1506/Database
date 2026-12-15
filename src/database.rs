use crate::index::Tree;
use crate::{
    BufferPoolManager, CacheStats, DiskManager, Error, PageId, Result, Row, RowId, Schema, Table,
    TableId, Value,
    format::FileKind,
    heap::{self, HeapTable},
};
use std::path::Path;
mod indexes;
mod transactions;
pub use transactions::TransactionState;

#[cfg(test)]
#[path = "database_tests.rs"]
mod tests;

/// Single-owner relational database. All heap and catalog access uses the pool.
pub struct Database {
    tx: transactions::Manager,
    pool: BufferPoolManager,
    heaps: Vec<HeapTable>,
    indexes: Vec<Tree>,
    free: Vec<PageId>,
    poisoned: bool,
}

impl Database {
    pub(crate) fn reader_replacement(
        &self,
        owner: &crate::disk::Owner,
        generation: u64,
    ) -> Result<Option<(DiskManager, u64)>> {
        self.pool.disk(|disk| owner.replacement(disk, generation))
    }
    pub fn upgrade_v1(
        source: impl AsRef<Path>,
        target: impl AsRef<Path>,
        frames: usize,
    ) -> Result<Self> {
        BufferPoolManager::check_capacity(frames)?;
        DiskManager::upgrade(source.as_ref(), target.as_ref())?;
        Self::open(target, frames)
    }
    pub fn last_wal_bytes(&self) -> u64 {
        self.pool.disk(|d| d.wal_bytes)
    }
    pub fn create(path: impl AsRef<Path>, frames: usize) -> Result<Self> {
        BufferPoolManager::check_capacity(frames)?;
        let disk = DiskManager::create_kind(path, FileKind::Relational)?;
        Self::load(disk, frames)
    }
    pub fn open(path: impl AsRef<Path>, frames: usize) -> Result<Self> {
        Self::load(DiskManager::open_kind(path, FileKind::Relational)?, frames)
    }

    pub(crate) fn load(disk: DiskManager, frames: usize) -> Result<Self> {
        let pool = timed!("pool_init", BufferPoolManager::new(disk, frames))?;
        span!("bootstrap");
        let mut heaps: Vec<HeapTable> = Vec::new();
        let mut catalog = indexes::Bootstrap::default();
        // Only earlier descriptor pages can own a heap page. No links to follow.
        {
            span!("catalog");
            for n in 1..=pool.page_count() {
                let guard = pool.fetch(PageId(n))?;
                let page = guard.read();
                let meta = heap::metadata(&page)?;
                if catalog.accept(&page, meta)? {
                    continue;
                }
                if meta.starts_with(b"TAB1") {
                    let table = Table::decode(meta)?;
                    if page.slots() != 1
                        || table.id.0 != n
                        || heaps.iter().any(|h| h.table.name == table.name)
                    {
                        return Err(Error::Corrupt("invalid or duplicate table descriptor"));
                    }
                    heaps.push(HeapTable::new(table));
                } else {
                    let (id, _) = heap::owner(&page)?;
                    let i = heaps
                        .binary_search_by_key(&id.0, |h| h.table.id.0)
                        .map_err(|_| Error::Corrupt("missing table descriptor"))?;
                    heaps[i].attach(&page)?;
                }
            }
        }
        let mut db = Self {
            tx: Default::default(),
            pool,
            heaps,
            indexes: Vec::new(),
            free: Vec::new(),
            poisoned: false,
        };
        catalog.load(&mut db)?;
        db.tx.id = db.pool.disk(|d| d.generation());
        Ok(db)
    }

    pub fn create_table(&mut self, name: &str, schema: Schema) -> Result<TableId> {
        self.statement(|db| db.add_table(name, schema))
    }
    fn add_table(&mut self, name: &str, schema: Schema) -> Result<TableId> {
        self.ready()?;
        crate::row::valid_name(name)?;
        if self.table_named(name).is_some() {
            return Err(Error::DuplicateTable);
        }
        let id = TableId(
            self.pool
                .page_count()
                .checked_add(1)
                .ok_or(Error::PageLimit)?,
        );
        let table = Table {
            id,
            name: name.to_owned(),
            schema,
        };
        let bytes = table.encode()?;
        drop(self.pool.allocate_records(&[&bytes])?);
        self.heaps.push(HeapTable::new(table));
        Ok(id)
    }

    fn heap_index(&self, id: TableId) -> Result<usize> {
        self.access()?;
        self.heaps
            .binary_search_by_key(&id.0, |h| h.table.id.0)
            .map_err(|_| Error::UnknownTable)
    }
    pub fn tables(&self) -> impl Iterator<Item = &Table> {
        self.heaps.iter().map(|h| &h.table)
    }
    pub fn table_named(&self, name: &str) -> Option<&Table> {
        self.tables().find(|t| t.name == name)
    }
    pub fn table(&self, id: TableId) -> Result<&Table> {
        Ok(&self.heaps[self.heap_index(id)?].table)
    }
    pub fn insert(&mut self, table: TableId, row: &[Value]) -> Result<RowId> {
        self.statement(|db| db.add_row(table, row))
    }
    fn add_row(&mut self, table: TableId, row: &[Value]) -> Result<RowId> {
        let i = self.heap_index(table)?;
        self.ready()?;
        let changes = self.prepare(table, None, Some(row))?;
        let id = self.heaps[i].insert(&self.pool, row)?;
        self.maintain(id, changes)?;
        Ok(id)
    }
    pub fn get(&self, table: TableId, id: RowId) -> Result<Option<Row>> {
        self.heaps[self.heap_index(table)?].get(&self.pool, id)
    }
    /// Keeps the original ID. Full means growth would require relocation.
    pub fn update(&mut self, table: TableId, id: RowId, row: &[Value]) -> Result<bool> {
        self.statement(|db| db.modify(table, id, Some(row)))
    }
    pub fn delete(&mut self, table: TableId, id: RowId) -> Result<bool> {
        self.statement(|db| db.modify(table, id, None))
    }
    fn modify(&mut self, table: TableId, id: RowId, row: Option<&[Value]>) -> Result<bool> {
        self.ready()?;
        let i = self.heap_index(table)?;
        if !self.indexes.iter().any(|t| t.info.table == table) {
            return self.heaps[i].change(&self.pool, id, row);
        }
        let Some(old) = self.get(table, id)? else {
            return Ok(false);
        };
        let changes = self.prepare(table, Some(&old), row)?;
        if !self.heaps[i].change(&self.pool, id, row)? {
            return Ok(false);
        }
        self.maintain(id, changes)?;
        Ok(true)
    }
    pub fn scan(&self, table: TableId) -> Result<impl Iterator<Item = Result<(RowId, Row)>> + '_> {
        Ok(self.heaps[self.heap_index(table)?].scan(&self.pool))
    }
    pub fn page_count(&self) -> u32 {
        self.pool.page_count()
    }
    pub fn stats(&self) -> CacheStats {
        self.pool.stats()
    }
    pub fn resident_page_bytes(&self) -> usize {
        self.pool.resident_count() * crate::PAGE_SIZE
    }
    pub fn flush(&self) -> Result<()> {
        self.access()?;
        self.pool.flush_all()
    }
    pub fn sync(&self) -> Result<()> {
        self.access()?;
        self.pool.sync()
    }
    /// Synchronize and consume this handle. Use sync first to retain it on error.
    pub fn close(mut self) -> Result<()> {
        if self.tx.start.is_some() {
            self.rollback()?;
        }
        self.sync()
    }
}

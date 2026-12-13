use crate::{
    BufferPoolManager, CacheStats, DiskManager, Error, PageId, Result, Row, RowId, Schema, Table,
    TableId, Value,
    format::FileKind,
    heap::{self, HeapTable},
};
use std::path::Path;

#[cfg(test)]
#[path = "database_tests.rs"]
mod tests;

/// Single-owner relational database. All heap and catalog access uses the pool.
pub struct Database {
    pool: BufferPoolManager,
    heaps: Vec<HeapTable>,
}

impl Database {
    pub fn create(path: impl AsRef<Path>, frames: usize) -> Result<Self> {
        BufferPoolManager::check_capacity(frames)?;
        let disk = DiskManager::create_kind(path, FileKind::Relational)?;
        Self::load(disk, frames)
    }
    pub fn open(path: impl AsRef<Path>, frames: usize) -> Result<Self> {
        Self::load(DiskManager::open_kind(path, FileKind::Relational)?, frames)
    }

    fn load(disk: DiskManager, frames: usize) -> Result<Self> {
        let pool = BufferPoolManager::new(disk, frames)?;
        let mut heaps: Vec<HeapTable> = Vec::new();
        // Only earlier descriptor pages can own a heap page. No links to follow.
        for n in 1..=pool.page_count() {
            let guard = pool.fetch(PageId(n))?;
            let page = guard.read();
            let meta = heap::metadata(&page)?;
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
        Ok(Self { pool, heaps })
    }

    pub fn create_table(&mut self, name: &str, schema: Schema) -> Result<TableId> {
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

    fn index(&self, id: TableId) -> Result<usize> {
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
        Ok(&self.heaps[self.index(id)?].table)
    }
    pub fn insert(&mut self, table: TableId, row: &[Value]) -> Result<RowId> {
        let i = self.index(table)?;
        self.heaps[i].insert(&self.pool, row)
    }
    pub fn get(&self, table: TableId, id: RowId) -> Result<Option<Row>> {
        self.heaps[self.index(table)?].get(&self.pool, id)
    }
    /// Keeps the original ID. Full means growth would require relocation.
    pub fn update(&mut self, table: TableId, id: RowId, row: &[Value]) -> Result<bool> {
        let i = self.index(table)?;
        self.heaps[i].change(&self.pool, id, Some(row))
    }
    pub fn delete(&mut self, table: TableId, id: RowId) -> Result<bool> {
        let i = self.index(table)?;
        self.heaps[i].change(&self.pool, id, None)
    }
    pub fn scan(&self, table: TableId) -> Result<impl Iterator<Item = Result<(RowId, Row)>> + '_> {
        Ok(self.heaps[self.index(table)?].scan(&self.pool))
    }
    pub fn page_count(&self) -> u32 {
        self.pool.page_count()
    }
    pub fn stats(&self) -> CacheStats {
        self.pool.stats()
    }
    pub fn flush(&self) -> Result<()> {
        self.pool.flush_all()
    }
    pub fn sync(&self) -> Result<()> {
        self.pool.sync()
    }
    /// Synchronize and consume this handle. Use sync first to retain it on error.
    pub fn close(self) -> Result<()> {
        self.sync()
    }
}

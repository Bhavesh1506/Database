//! A table's page directory is rebuilt in ascending physical order at open.
use crate::{
    BufferPoolManager, Error, PageId, RecordId, Result, Row, SlottedPage, Table, TableId, Value,
    row::Reader,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId {
    pub table: TableId,
    pub record: RecordId,
    pub generation: u64,
}

#[derive(Clone)]
struct Space {
    page: PageId,
    available: usize,
}

#[derive(Clone)]
pub(crate) struct HeapTable {
    pub table: Table,
    pages: Vec<Space>,
}

pub(crate) fn metadata(page: &SlottedPage) -> Result<&[u8]> {
    page.get(RecordId {
        page: page.id(),
        slot: 0,
    })?
    .ok_or(Error::Corrupt("missing page descriptor"))
}

fn header(table: TableId, high: u64) -> [u8; 16] {
    let mut h = [0; 16];
    h[..4].copy_from_slice(b"HEP1");
    h[4..8].copy_from_slice(&table.0.to_le_bytes());
    h[8..].copy_from_slice(&high.to_le_bytes());
    h
}
pub(crate) fn owner(page: &SlottedPage) -> Result<(TableId, u64)> {
    let mut r = Reader(metadata(page)?);
    if &r.fixed::<4>()? != b"HEP1" {
        return Err(Error::Corrupt("heap magic"));
    }
    let id = TableId(r.word()?);
    let high = u64::from_le_bytes(r.fixed()?);
    r.finish()?;
    if high == 0 || page.slots() < 2 {
        return Err(Error::Corrupt("invalid heap header"));
    }
    Ok((id, high))
}

fn record_bytes(table: TableId, generation: u64, row: &[u8]) -> Vec<u8> {
    let mut record = Vec::with_capacity(12 + row.len());
    record.extend_from_slice(&table.0.to_le_bytes());
    record.extend_from_slice(&generation.to_le_bytes());
    record.extend_from_slice(row);
    record
}

impl HeapTable {
    pub fn new(table: Table) -> Self {
        Self {
            table,
            pages: Vec::new(),
        }
    }

    fn check(&self, page: &SlottedPage) -> Result<u64> {
        let (id, high) = owner(page)?;
        if id != self.table.id {
            return Err(Error::Corrupt("wrong heap owner"));
        }
        Ok(high)
    }

    fn decode<'a>(&self, bytes: &'a [u8], high: u64) -> Result<(u64, &'a [u8])> {
        let mut r = Reader(bytes);
        if TableId(r.word()?) != self.table.id {
            return Err(Error::Corrupt("wrong row owner"));
        }
        let generation = u64::from_le_bytes(r.fixed()?);
        if generation == 0 || generation > high {
            return Err(Error::Corrupt("row generation"));
        }
        Ok((generation, r.0))
    }

    fn rows(&self, page: &SlottedPage) -> Result<Vec<(RowId, Row)>> {
        let high = self.check(page)?;
        let mut rows = Vec::new();
        for slot in 1..page.slots() {
            let record = RecordId {
                page: page.id(),
                slot,
            };
            if let Some(bytes) = page.get(record)? {
                let (generation, data) = self.decode(bytes, high)?;
                let id = RowId {
                    table: self.table.id,
                    record,
                    generation,
                };
                rows.push((id, self.table.schema.decode(data)?));
            }
        }
        Ok(rows)
    }

    pub fn attach(&mut self, page: &SlottedPage) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for (id, _) in self.rows(page)? {
            if !seen.insert(id.generation) {
                return Err(Error::Corrupt("duplicate row generation"));
            }
        }
        self.pages.push(Space {
            page: page.id(),
            available: page.insert_capacity(),
        });
        Ok(())
    }

    pub fn insert(&mut self, pool: &BufferPoolManager, row: &[Value]) -> Result<RowId> {
        let data = self.table.schema.encode(row)?;
        let table = self.table.id;
        // Prefer the newest page with enough total space, including fragmented holes.
        if let Some(i) = self
            .pages
            .iter()
            .rposition(|s| s.available >= data.len() + 12)
        {
            let guard = pool.fetch(self.pages[i].page)?;
            let generation = self
                .check(&guard.read())?
                .checked_add(1)
                .ok_or(Error::GenerationLimit)?;
            // Reserve the generation first. A gap is safe, recycling a number is not.
            guard.replace(
                RecordId {
                    page: guard.id(),
                    slot: 0,
                },
                &header(table, generation),
            )?;
            let record = guard.insert(&record_bytes(table, generation, &data))?;
            self.pages[i].available = guard.read().insert_capacity();
            return Ok(RowId {
                table,
                record,
                generation,
            });
        }
        let guard = pool.allocate_records(&[&header(table, 1), &record_bytes(table, 1, &data)])?;
        let page = guard.id();
        self.pages.push(Space {
            page,
            available: guard.read().insert_capacity(),
        });
        Ok(RowId {
            table,
            record: RecordId { page, slot: 1 },
            generation: 1,
        })
    }

    fn locate(&self, id: RowId) -> Result<usize> {
        if id.table != self.table.id || id.record.slot == 0 || id.generation == 0 {
            return Err(Error::InvalidRowId);
        }
        self.pages
            .binary_search_by_key(&id.record.page.0, |s| s.page.0)
            .map_err(|_| Error::InvalidRowId)
    }

    fn live<'a>(&self, page: &'a SlottedPage, id: RowId) -> Result<Option<&'a [u8]>> {
        let high = self.check(page)?;
        let Some(bytes) = page.get(id.record)? else {
            return Ok(None);
        };
        let (generation, data) = self.decode(bytes, high)?;
        Ok((id.generation == generation).then_some(data))
    }

    pub fn get(&self, pool: &BufferPoolManager, id: RowId) -> Result<Option<Row>> {
        self.locate(id)?;
        let guard = pool.fetch(id.record.page)?;
        self.live(&guard.read(), id)?
            .map(|data| self.table.schema.decode(data))
            .transpose()
    }

    pub fn change(
        &mut self,
        pool: &BufferPoolManager,
        id: RowId,
        row: Option<&[Value]>,
    ) -> Result<bool> {
        let i = self.locate(id)?;
        let guard = pool.fetch(id.record.page)?;
        if self.live(&guard.read(), id)?.is_none() {
            return Ok(false);
        }
        if let Some(row) = row {
            let data = self.table.schema.encode(row)?;
            guard.replace(id.record, &record_bytes(id.table, id.generation, &data))?;
        } else {
            guard.delete(id.record)?;
        }
        self.pages[i].available = guard.read().insert_capacity();
        Ok(true)
    }

    /// Decode a single page at a time. No pin escapes a call to next.
    pub fn scan<'a>(
        &'a self,
        pool: &'a BufferPoolManager,
    ) -> impl Iterator<Item = Result<(RowId, Row)>> + 'a {
        let mut pages = self.pages.iter();
        let mut pending = Vec::new().into_iter();
        let mut failed = false;
        std::iter::from_fn(move || {
            while !failed {
                if let Some(row) = pending.next() {
                    return Some(Ok(row));
                }
                let page = pages.next()?.page;
                match pool.fetch(page).and_then(|guard| self.rows(&guard.read())) {
                    Ok(rows) => pending = rows.into_iter(),
                    Err(e) => {
                        failed = true;
                        return Some(Err(e));
                    }
                }
            }
            None
        })
    }
}

//! One slot per B+ tree page. Each branch entry is the minimum of one child.
use crate::{
    BufferPoolManager as Pool, ColumnId, DataType, Error, PageId, RecordId, Result, RowId, TableId,
    Value,
    heap::metadata,
    row::{Reader, valid_name},
};
use std::{collections::HashSet, ops::Bound};
mod check;
mod edit;
mod scan;
pub(crate) use scan::Cursor;

const LIMIT: usize = 4072 - 14;
const MIN: usize = LIMIT / 3;
const DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IndexId(pub u32);
#[derive(Clone, Debug)]
pub struct IndexInfo {
    pub id: IndexId,
    pub name: String,
    pub table: TableId,
    pub column: ColumnId,
    pub unique: bool,
    pub root: PageId,
    pub key_version: u8,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct IndexStats {
    pub height: usize,
    pub leaves: usize,
    pub internal: usize,
    pub entries: usize,
    pub used_bytes: usize,
    pub capacity_bytes: usize,
    pub splits: u64,
    pub merges: u64,
    pub redistributions: u64,
}

#[derive(Clone)]
pub(crate) struct Tree {
    pub info: IndexInfo,
    ty: DataType,
    nullable: bool,
    pub pages: HashSet<PageId>,
    events: IndexStats,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pair {
    key: Vec<u8>,
    id: RowId,
}
#[derive(Clone)]
struct Entry {
    pair: Pair,
    child: PageId,
}
struct Node {
    leaf: bool,
    next: PageId,
    items: Vec<Entry>,
}

pub(crate) fn write(pool: &Pool, page: PageId, data: &[u8]) -> Result<()> {
    pool.fetch(page)?.replace(RecordId { page, slot: 0 }, data)
}
pub(crate) fn free_page(pool: &Pool, free: &mut Vec<PageId>, page: PageId) -> Result<()> {
    write(pool, page, b"IXF1")?;
    free.push(page);
    Ok(())
}
impl IndexInfo {
    pub fn column_index(&self) -> usize {
        usize::from(self.column.0).saturating_sub(1)
    }
    pub(crate) fn decode(page: PageId, bytes: &[u8]) -> Result<Self> {
        let mut r = Reader(bytes);
        if &r.fixed::<4>()? != b"IDX1" || r.word()? != page.0 {
            return Err(Error::Corrupt("index descriptor ID"));
        }
        let table = TableId(r.word()?);
        let column = ColumnId(r.short()?);
        let unique = r.boolean()?;
        let key_version = r.byte()?;
        let root = PageId(r.word()?);
        let len = r.byte()?;
        let name = r.text(len.into())?.to_owned();
        valid_name(&name)?;
        r.finish()?;
        if key_version != 1 || column.0 == 0 || table.0 >= page.0 || root.0 == 0 {
            return Err(Error::Corrupt("index metadata"));
        }
        Ok(Self {
            id: IndexId(page.0),
            table,
            column,
            unique,
            key_version,
            root,
            name,
        })
    }
    pub(crate) fn save(&self, pool: &Pool) -> Result<()> {
        let mut out = b"IDX1".to_vec();
        out.extend(self.id.0.to_le_bytes());
        out.extend(self.table.0.to_le_bytes());
        out.extend(self.column.0.to_le_bytes());
        out.extend([u8::from(self.unique), self.key_version]);
        out.extend(self.root.0.to_le_bytes());
        out.push(self.name.len() as u8);
        out.extend(self.name.as_bytes());
        write(pool, PageId(self.id.0), &out)
    }
}

impl Tree {
    pub fn new(info: IndexInfo, ty: DataType, nullable: bool) -> Self {
        Self {
            info,
            ty,
            nullable,
            pages: HashSet::new(),
            events: IndexStats::default(),
        }
    }
    pub fn key(&self, v: &Value) -> Result<Vec<u8>> {
        let mut b = Vec::new();
        match (self.ty, v) {
            (_, Value::Null) => b.push(0),
            (DataType::Integer, Value::Int(n)) => {
                b.push(1);
                b.extend((n ^ i64::MIN).to_be_bytes());
            }
            (DataType::Text, Value::String(s)) => {
                if s.len() > 384 {
                    return Err(Error::KeyTooLarge);
                }
                b.push(2);
                b.extend(s.as_bytes());
            }
            (DataType::Boolean, Value::Bool(x)) => b.extend([3, u8::from(*x)]),
            _ => return Err(Error::SchemaMismatch("index key type")),
        }
        Ok(b)
    }
    fn check_key(&self, b: &[u8]) -> Result<()> {
        match (self.ty, b) {
            (_, [0]) if self.nullable => Ok(()),
            (DataType::Integer, [1, ..]) if b.len() == 9 => Ok(()),
            (DataType::Boolean, [3, 0 | 1]) => Ok(()),
            (DataType::Text, [2, text @ ..]) if text.len() <= 384 => std::str::from_utf8(text)
                .map(|_| ())
                .map_err(|_| Error::InvalidUtf8),
            _ => Err(Error::Corrupt("index key encoding")),
        }
    }
    fn read(&self, pool: &Pool, page: PageId) -> Result<Node> {
        if !self.pages.contains(&page) {
            return Err(Error::Corrupt("index page ownership or pointer"));
        }
        let guard = pool.fetch(page)?;
        let block = guard.read();
        if block.slots() != 1 {
            return Err(Error::Corrupt("index page slot count"));
        }
        let mut r = Reader(metadata(&block)?);
        let leaf = match &r.fixed::<4>()? {
            b"IXL1" => true,
            b"IXB1" => false,
            _ => return Err(Error::Corrupt("index page kind")),
        };
        if r.word()? != self.info.id.0 {
            return Err(Error::Corrupt("index owner"));
        }
        let next = PageId(r.word()?);
        if next.0 != 0 && (!leaf || !self.pages.contains(&next)) {
            return Err(Error::Corrupt("index leaf link"));
        }
        let count = r.short()? as usize;
        if count > LIMIT / 17 || (!leaf && count < 2) {
            return Err(Error::Corrupt("index node count"));
        }
        let mut items: Vec<Entry> = Vec::with_capacity(count);
        for _ in 0..count {
            let len = r.short()? as usize;
            let (key, rest) =
                r.0.split_at_checked(len)
                    .ok_or(Error::Corrupt("short index key"))?;
            self.check_key(key)?;
            r.0 = rest;
            let record = RecordId {
                page: PageId(r.word()?),
                slot: r.short()?,
            };
            let generation = u64::from_le_bytes(r.fixed()?);
            if record.page.0 == 0
                || record.page.0 > pool.page_count()
                || record.slot == 0
                || generation == 0
            {
                return Err(Error::Corrupt("index row ID"));
            }
            let pair = Pair {
                key: key.to_vec(),
                id: RowId {
                    record,
                    generation,
                    table: self.info.table,
                },
            };
            let child = if leaf { PageId(0) } else { PageId(r.word()?) };
            if !leaf && !self.pages.contains(&child) {
                return Err(Error::Corrupt("index child"));
            }
            if items.last().is_some_and(|e| e.pair >= pair) {
                return Err(Error::Corrupt("index key order"));
            }
            items.push(Entry { pair, child });
        }
        r.finish()?;
        Ok(Node { leaf, next, items })
    }
}
impl Node {
    fn size(&self) -> usize {
        self.items
            .iter()
            .map(|x| x.pair.key.len() + if self.leaf { 16 } else { 20 })
            .sum()
    }
    fn encode(&self, owner: IndexId) -> Result<Vec<u8>> {
        let size = self.size();
        if size > LIMIT {
            return Err(Error::Full);
        }
        let mut b = Vec::with_capacity(size + 14);
        b.extend_from_slice(if self.leaf { b"IXL1" } else { b"IXB1" });
        b.extend(owner.0.to_le_bytes());
        b.extend(self.next.0.to_le_bytes());
        b.extend((self.items.len() as u16).to_le_bytes());
        for e in &self.items {
            let id = e.pair.id;
            b.extend((e.pair.key.len() as u16).to_le_bytes());
            b.extend(&e.pair.key);
            b.extend(id.record.page.0.to_le_bytes());
            b.extend(id.record.slot.to_le_bytes());
            b.extend(id.generation.to_le_bytes());
            if !self.leaf {
                b.extend(e.child.0.to_le_bytes());
            }
        }
        Ok(b)
    }
    fn branch(&self, page: PageId) -> Result<Entry> {
        let first = self.items.first().ok_or(Error::Corrupt("empty subtree"))?;
        Ok(Entry {
            pair: first.pair.clone(),
            child: page,
        })
    }
}

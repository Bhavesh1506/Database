use super::*;
use crate::{
    IndexId, IndexInfo, IndexStats, SlottedPage,
    index::{Cursor, free_page, write},
    row::{Reader, valid_name},
};
use std::{
    collections::{HashMap, HashSet},
    ops::Bound,
};

#[derive(Default)]
pub(super) struct Bootstrap {
    definitions: Vec<IndexInfo>,
    pages: HashMap<IndexId, HashSet<PageId>>,
    free: Vec<PageId>,
}
impl Bootstrap {
    pub(super) fn accept(&mut self, page: &SlottedPage, meta: &[u8]) -> Result<bool> {
        if !meta.starts_with(b"IX") && !meta.starts_with(b"IDX") {
            return Ok(false);
        }
        if page.slots() != 1 {
            return Err(Error::Corrupt("index page slots"));
        }
        let id = page.id();
        let mut r = Reader(meta);
        match &r.fixed::<4>()? {
            b"IDX1" => self.definitions.push(IndexInfo::decode(id, meta)?),
            b"IXF1" => {
                r.finish()?;
                self.free.push(id);
            }
            b"IXD1" => r.finish()?,
            b"IXL1" | b"IXB1" => {
                self.pages.entry(IndexId(r.word()?)).or_default().insert(id);
            }
            _ => return Err(Error::Corrupt("index record type")),
        }
        Ok(true)
    }
    pub(super) fn load(mut self, db: &mut Database) -> Result<()> {
        db.free = self.free;
        for info in self.definitions {
            if db.index_named(&info.name).is_some() {
                return Err(Error::Corrupt("duplicate index name"));
            }
            let id = info.id;
            let mut tree = db.empty_tree(info)?;
            tree.pages = self
                .pages
                .remove(&id)
                .ok_or(Error::Corrupt("missing index pages"))?;
            db.indexes.push(tree);
            timed!("verify_index", db.verify_index(id))?;
        }
        if !self.pages.is_empty() {
            return Err(Error::Corrupt("unowned index pages"));
        }
        Ok(())
    }
}

pub(super) struct Change {
    pos: usize,
    old: Option<Vec<u8>>,
    new: Option<Vec<u8>>,
}

impl Database {
    pub(super) fn ready(&self) -> Result<()> {
        self.access()?;
        if self.poisoned {
            Err(Error::IndexUnavailable)
        } else {
            Ok(())
        }
    }
    pub fn list_indexes(&self) -> impl Iterator<Item = &IndexInfo> {
        self.indexes.iter().map(|t| &t.info)
    }
    pub fn index_named(&self, name: &str) -> Option<&IndexInfo> {
        self.list_indexes().find(|i| i.name == name)
    }
    fn position(&self, id: IndexId) -> Result<usize> {
        self.ready()?;
        self.indexes
            .iter()
            .position(|t| t.info.id == id)
            .ok_or(Error::UnknownIndex)
    }
    pub fn index(&self, id: IndexId) -> Result<&IndexInfo> {
        Ok(&self.indexes[self.position(id)?].info)
    }
    fn empty_tree(&self, info: IndexInfo) -> Result<Tree> {
        let col = self
            .table(info.table)?
            .schema
            .columns()
            .get(info.column_index())
            .ok_or(Error::Corrupt("index column"))?;
        Ok(Tree::new(info, col.data_type, col.nullable))
    }
    pub fn create_index(
        &mut self,
        table: TableId,
        name: &str,
        column: &str,
        unique: bool,
    ) -> Result<IndexId> {
        self.statement(|db| db.add_index(table, name, column, unique))
    }
    fn add_index(
        &mut self,
        table: TableId,
        name: &str,
        column: &str,
        unique: bool,
    ) -> Result<IndexId> {
        self.ready()?;
        valid_name(name)?;
        if self.index_named(name).is_some() {
            return Err(Error::DuplicateIndex);
        }
        let column = self
            .table(table)?
            .schema
            .columns()
            .iter()
            .find(|c| c.name == column)
            .ok_or(Error::InvalidSchema("unknown index column"))?
            .id();
        // Reserve a non-reusable catalog ID. It stays a tombstone until publication.
        let id = IndexId(self.pool.allocate_records(&[b"IXD1"])?.id().0);
        let info = IndexInfo {
            id,
            name: name.to_owned(),
            table,
            column,
            unique,
            root: PageId(0),
            key_version: 1,
        };
        let tree = self.build(info)?;
        self.indexes.push(tree);
        Ok(id)
    }

    fn retire(&mut self, tree: Tree) -> Result<()> {
        for page in tree.pages {
            free_page(&self.pool, &mut self.free, page)?;
        }
        Ok(())
    }

    fn build(&mut self, info: IndexInfo) -> Result<Tree> {
        let heap = self.heap_index(info.table)?;
        let mut tree = self.empty_tree(info)?;
        let build = (|| {
            tree.initialize(&self.pool, &mut self.free)?;
            for record in self.heaps[heap].scan(&self.pool) {
                let (id, row) = record?;
                let key = tree.key(&row[tree.info.column_index()])?;
                tree.check_unique(&self.pool, &key)?;
                tree.change(&self.pool, &mut self.free, key, id, true)?;
            }
            tree.validate(&self.pool)?;
            tree.info.save(&self.pool)
        })();
        if let Err(e) = build {
            self.poisoned = true;
            self.retire(tree)?;
            self.poisoned = !matches!(e, Error::UniqueViolation | Error::KeyTooLarge);
            return Err(e);
        }
        Ok(tree)
    }

    pub fn rebuild_index(&mut self, id: IndexId) -> Result<()> {
        self.statement(|db| db.rebuild(id))
    }
    fn rebuild(&mut self, id: IndexId) -> Result<()> {
        let pos = self.position(id)?;
        let tree = self.build(self.indexes[pos].info.clone())?;
        let old = std::mem::replace(&mut self.indexes[pos], tree);
        self.poisoned = true;
        self.retire(old)?;
        self.poisoned = false;
        Ok(())
    }
    pub fn drop_index(&mut self, id: IndexId) -> Result<()> {
        self.statement(|db| db.retire_index(id))
    }
    fn retire_index(&mut self, id: IndexId) -> Result<()> {
        let pos = self.position(id)?;
        self.poisoned = true;
        write(&self.pool, PageId(id.0), b"IXD1")?;
        let tree = self.indexes.remove(pos);
        self.retire(tree)?;
        self.poisoned = false;
        Ok(())
    }

    pub(super) fn prepare(
        &self,
        table: TableId,
        old: Option<&[Value]>,
        new: Option<&[Value]>,
    ) -> Result<Vec<Change>> {
        let mut changes = Vec::new();
        for (pos, t) in self
            .indexes
            .iter()
            .enumerate()
            .filter(|(_, t)| t.info.table == table)
        {
            let key = |r: &[Value]| {
                t.key(
                    r.get(t.info.column_index())
                        .ok_or(Error::SchemaMismatch("column count"))?,
                )
            };
            let old = old.map(key).transpose()?;
            let new = new.map(key).transpose()?;
            if old != new {
                if let Some(k) = &new {
                    t.check_unique(&self.pool, k)?;
                }
                changes.push(Change { pos, old, new });
            }
        }
        Ok(changes)
    }

    // The heap has changed. Any error from here disables indexed operations.
    pub(super) fn maintain(&mut self, id: RowId, changes: Vec<Change>) -> Result<()> {
        self.poisoned = true;
        for c in changes {
            let tree = &mut self.indexes[c.pos];
            let root = tree.info.root;
            if let Some(key) = c.old {
                tree.change(&self.pool, &mut self.free, key, id, false)?;
            }
            if let Some(key) = c.new {
                tree.change(&self.pool, &mut self.free, key, id, true)?;
            }
            if tree.info.root != root {
                tree.info.save(&self.pool)?;
            }
        }
        self.poisoned = false;
        Ok(())
    }

    pub fn validate_index(&self, id: IndexId) -> Result<IndexStats> {
        self.indexes[self.position(id)?].validate(&self.pool)
    }
    pub fn describe_index(&self, id: IndexId, out: &mut impl std::io::Write) -> Result<()> {
        self.indexes[self.position(id)?].describe(&self.pool, out)
    }
    pub fn verify_index(&self, id: IndexId) -> Result<()> {
        let stats = self.validate_index(id)?;
        let table = self.index(id)?.table;
        let count = self
            .scan(table)?
            .try_fold(0usize, |n, r| r.map(|_| n + 1))?;
        if count != stats.entries {
            return Err(Error::Corrupt("index row count"));
        }
        for result in self.index_range_scan(id, Bound::Unbounded, Bound::Unbounded)? {
            result?;
        }
        Ok(())
    }
    pub fn index_lookup<'a>(
        &'a self,
        id: IndexId,
        value: &Value,
    ) -> Result<impl Iterator<Item = Result<(RowId, Row)>> + use<'a>> {
        self.index_range_scan(id, Bound::Included(value), Bound::Included(value))
    }
    pub fn index_range_scan<'a>(
        &'a self,
        id: IndexId,
        lower: Bound<&Value>,
        upper: Bound<&Value>,
    ) -> Result<impl Iterator<Item = Result<(RowId, Row)>> + use<'a>> {
        let tree = &self.indexes[self.position(id)?];
        let encode = |b| {
            Ok::<_, Error>(match b {
                Bound::Included(v) => Bound::Included(tree.key(v)?),
                Bound::Excluded(v) => Bound::Excluded(tree.key(v)?),
                Bound::Unbounded => Bound::Unbounded,
            })
        };
        let cursor = tree.cursor(&self.pool, encode(lower)?, encode(upper)?)?;
        Ok(self.resolve(tree, cursor))
    }
    fn resolve<'a>(
        &'a self,
        tree: &'a Tree,
        mut cursor: Cursor<'a>,
    ) -> impl Iterator<Item = Result<(RowId, Row)>> + 'a {
        let mut failed = false;
        std::iter::from_fn(move || {
            if failed {
                return None;
            }
            let result = cursor.next()?.and_then(|(key, id)| {
                let row = self
                    .get(tree.info.table, id)?
                    .ok_or(Error::Corrupt("stale index reference"))?;
                if tree.key(&row[tree.info.column_index()])? != key {
                    return Err(Error::Corrupt("index key mismatch"));
                }
                Ok((id, row))
            });
            failed = result.is_err();
            Some(result)
        })
    }
}

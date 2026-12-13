use super::*;

pub(crate) struct Cursor<'a> {
    tree: &'a Tree,
    pool: &'a Pool,
    pending: std::vec::IntoIter<Entry>,
    next: PageId,
    remaining: usize,
    upper: Bound<Vec<u8>>,
    done: bool,
}

fn before(key: &[u8], low: &Bound<Vec<u8>>) -> bool {
    match low {
        Bound::Unbounded => false,
        Bound::Included(x) => key < x.as_slice(),
        Bound::Excluded(x) => key <= x.as_slice(),
    }
}

impl Tree {
    pub fn cursor<'a>(
        &'a self,
        pool: &'a Pool,
        low: Bound<Vec<u8>>,
        upper: Bound<Vec<u8>>,
    ) -> Result<Cursor<'a>> {
        let mut page = self.info.root;
        for _ in 0..DEPTH {
            let node = self.read(pool, page)?;
            let pos = node.items.partition_point(|e| before(&e.pair.key, &low));
            if node.leaf {
                let mut pending = node.items.into_iter();
                if pos > 0 {
                    pending.nth(pos - 1);
                }
                return Ok(Cursor {
                    tree: self,
                    pool,
                    pending,
                    next: node.next,
                    remaining: self.pages.len() - 1,
                    upper,
                    done: false,
                });
            }
            page = node.items[pos.saturating_sub(1)].child;
        }
        Err(Error::Corrupt("cyclic or deep index path"))
    }

    pub fn check_unique(&self, pool: &Pool, key: &[u8]) -> Result<()> {
        if self.info.unique && key != [0] {
            let bound = Bound::Included(key.to_vec());
            if self
                .cursor(pool, bound.clone(), bound)?
                .next()
                .transpose()?
                .is_some()
            {
                return Err(Error::UniqueViolation);
            }
        }
        Ok(())
    }
}

impl Cursor<'_> {
    fn advance(&mut self) -> Result<Option<(Vec<u8>, RowId)>> {
        loop {
            if let Some(e) = self.pending.next() {
                let past = match &self.upper {
                    Bound::Unbounded => false,
                    Bound::Included(x) => e.pair.key > *x,
                    Bound::Excluded(x) => e.pair.key >= *x,
                };
                if past {
                    return Ok(None);
                }
                return Ok(Some((e.pair.key, e.pair.id)));
            }
            if self.next.0 == 0 {
                return Ok(None);
            }
            self.remaining = self
                .remaining
                .checked_sub(1)
                .ok_or(Error::Corrupt("cyclic leaf links"))?;
            let leaf = self.tree.read(self.pool, self.next)?;
            if !leaf.leaf {
                return Err(Error::Corrupt("leaf points to branch"));
            }
            self.next = leaf.next;
            self.pending = leaf.items.into_iter();
        }
    }
}
impl Iterator for Cursor<'_> {
    type Item = Result<(Vec<u8>, RowId)>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let result = self.advance();
        self.done = !matches!(result, Ok(Some(_)));
        result.transpose()
    }
}

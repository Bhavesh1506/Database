use super::*;

struct Audit {
    seen: HashSet<PageId>,
    previous: Option<Pair>,
    expected_leaf: Option<PageId>,
    stats: IndexStats,
}
impl Tree {
    pub fn describe(&self, pool: &Pool, out: &mut impl std::io::Write) -> Result<()> {
        self.validate(pool)?;
        let mut stack = vec![(self.info.root, 0)];
        while let Some((page, depth)) = stack.pop() {
            let node = self.read(pool, page)?;
            let indent = "  ".repeat(depth);
            if node.leaf {
                writeln!(
                    out,
                    "{indent}leaf {} ({} entries) -> {}",
                    page.0,
                    node.items.len(),
                    node.next.0
                )?;
            } else {
                writeln!(
                    out,
                    "{indent}branch {} (minimum key @ heap page.slot.generation -> child)",
                    page.0
                )?;
                for e in &node.items {
                    let label = match e.pair.key.as_slice() {
                        [0] => "NULL".to_owned(),
                        [1, bytes @ ..] => (i64::from_be_bytes(
                            bytes
                                .try_into()
                                .map_err(|_| Error::Corrupt("integer key"))?,
                        ) ^ i64::MIN)
                            .to_string(),
                        [2, bytes @ ..] => format!(
                            "{:?}",
                            std::str::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?
                        ),
                        [3, b] => (*b != 0).to_string(),
                        _ => return Err(Error::Corrupt("tree label")),
                    };
                    let id = e.pair.id;
                    writeln!(
                        out,
                        "{indent}  {label} @ {}.{}.{} -> {}",
                        id.record.page.0, id.record.slot, id.generation, e.child.0
                    )?;
                }
                stack.extend(node.items.iter().rev().map(|e| (e.child, depth + 1)));
            }
        }
        Ok(())
    }
    pub fn validate(&self, pool: &Pool) -> Result<IndexStats> {
        let mut audit = Audit {
            seen: HashSet::new(),
            previous: None,
            expected_leaf: None,
            stats: self.events,
        };
        self.visit(pool, self.info.root, 1, None, &mut audit)?;
        if audit.expected_leaf != Some(PageId(0)) || audit.seen != self.pages {
            return Err(Error::Corrupt(
                "orphan index page or unterminated leaf chain",
            ));
        }
        Ok(audit.stats)
    }
    fn visit(
        &self,
        pool: &Pool,
        page: PageId,
        depth: usize,
        min: Option<&Pair>,
        audit: &mut Audit,
    ) -> Result<()> {
        if depth > DEPTH || !audit.seen.insert(page) {
            return Err(Error::Corrupt("deep, cyclic or repeated index child"));
        }
        let node = self.read(pool, page)?;
        let used = node.size();
        if depth > 1 && used < MIN {
            return Err(Error::Corrupt("underfull node"));
        }
        if min.is_some() && node.items.first().map(|e| &e.pair) != min {
            return Err(Error::Corrupt("wrong separator"));
        }
        audit.stats.used_bytes += used;
        audit.stats.capacity_bytes += LIMIT;
        if !node.leaf {
            audit.stats.internal += 1;
            for e in node.items {
                self.visit(pool, e.child, depth + 1, Some(&e.pair), audit)?;
            }
            return Ok(());
        }
        if audit.expected_leaf.is_some_and(|id| id != page)
            || (audit.stats.height != 0 && audit.stats.height != depth)
        {
            return Err(Error::Corrupt("leaf depth or link mismatch"));
        }
        audit.expected_leaf = Some(node.next);
        audit.stats.height = depth;
        audit.stats.leaves += 1;
        audit.stats.entries += node.items.len();
        for e in node.items {
            if audit.previous.as_ref().is_some_and(|prev| {
                prev >= &e.pair || (self.info.unique && prev.key != [0] && prev.key == e.pair.key)
            }) {
                return Err(Error::Corrupt("invalid global ordering or uniqueness"));
            }
            audit.previous = Some(e.pair);
        }
        Ok(())
    }
}

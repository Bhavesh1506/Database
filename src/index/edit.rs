use super::*;

impl Node {
    // The largest branch entry is 405 bytes. Crossing half by one entry
    // still leaves both sides above one third of the 4058-byte budget.
    fn split(&mut self) -> Self {
        let half = self.size() / 2;
        let mut bytes = 0;
        let mut cut = 0;
        for e in &self.items {
            bytes += e.pair.key.len() + if self.leaf { 16 } else { 20 };
            cut += 1;
            if bytes >= half {
                break;
            }
        }
        Self {
            leaf: self.leaf,
            next: self.next,
            items: self.items.split_off(cut),
        }
    }
}

impl Tree {
    fn allocate(&mut self, pool: &Pool, free: &mut Vec<PageId>, node: &Node) -> Result<PageId> {
        let bytes = node.encode(self.info.id)?;
        let page = if let Some(&page) = free.last() {
            write(pool, page, &bytes)?;
            free.pop();
            page
        } else {
            pool.allocate_records(&[&bytes])?.id()
        };
        self.pages.insert(page);
        Ok(page)
    }
    fn release(&mut self, pool: &Pool, free: &mut Vec<PageId>, page: PageId) -> Result<()> {
        free_page(pool, free, page)?;
        self.pages.remove(&page);
        Ok(())
    }
    fn save(&self, pool: &Pool, page: PageId, node: &Node) -> Result<()> {
        write(pool, page, &node.encode(self.info.id)?)
    }
    pub fn initialize(&mut self, pool: &Pool, free: &mut Vec<PageId>) -> Result<()> {
        self.info.root = self.allocate(
            pool,
            free,
            &Node {
                leaf: true,
                next: PageId(0),
                items: Vec::new(),
            },
        )?;
        Ok(())
    }
    pub fn change(
        &mut self,
        pool: &Pool,
        free: &mut Vec<PageId>,
        key: Vec<u8>,
        id: RowId,
        insert: bool,
    ) -> Result<()> {
        let pair = Pair { key, id };
        let mut page = self.info.root;
        let mut path = Vec::new();
        let mut node = loop {
            if path.len() >= DEPTH {
                return Err(Error::Corrupt("index depth"));
            }
            let node = self.read(pool, page)?;
            if node.leaf {
                break node;
            }
            let pos = node
                .items
                .partition_point(|e| e.pair <= pair)
                .saturating_sub(1);
            let next = node.items[pos].child;
            path.push((page, node, pos));
            page = next;
        };
        match (insert, node.items.binary_search_by(|e| e.pair.cmp(&pair))) {
            (true, Err(i)) => node.items.insert(
                i,
                Entry {
                    pair,
                    child: PageId(0),
                },
            ),
            (false, Ok(i)) => {
                node.items.remove(i);
            }
            _ => return Err(Error::Corrupt("index membership mismatch")),
        }

        // Propagate a changed minimum or fanout up the saved path. Even deletion
        // can overflow a parent when a short separator is replaced by a long one.
        loop {
            let size = node.size();
            if size > LIMIT {
                let right = node.split();
                let sibling = self.allocate(pool, free, &right)?;
                if node.leaf {
                    node.next = sibling;
                }
                self.save(pool, page, &node)?;
                let left_entry = node.branch(page)?;
                let right_entry = right.branch(sibling)?;
                self.events.splits += 1;
                if let Some((parent, mut branch, i)) = path.pop() {
                    branch.items[i] = left_entry;
                    branch.items.insert(i + 1, right_entry);
                    page = parent;
                    node = branch;
                    continue;
                }
                let root = Node {
                    leaf: false,
                    next: PageId(0),
                    items: vec![left_entry, right_entry],
                };
                self.info.root = self.allocate(pool, free, &root)?;
                return Ok(());
            }

            let Some((parent, mut branch, i)) = path.pop() else {
                if !node.leaf && node.items.len() == 1 {
                    self.info.root = node.items[0].child;
                    self.release(pool, free, page)?;
                } else {
                    self.save(pool, page, &node)?;
                }
                return Ok(());
            };

            if size < MIN {
                let left_pos = i.saturating_sub(1);
                let a = branch.items[left_pos].child;
                let b = branch.items[left_pos + 1].child;
                let (mut left, right) = if i == 0 {
                    (node, self.read(pool, b)?)
                } else {
                    (self.read(pool, a)?, node)
                };
                if left.leaf != right.leaf || (left.leaf && left.next != b) {
                    return Err(Error::Corrupt("index sibling mismatch"));
                }
                left.items.extend(right.items);
                left.next = right.next;
                if left.size() <= LIMIT {
                    branch.items.remove(left_pos + 1);
                    self.release(pool, free, b)?;
                    self.events.merges += 1;
                } else {
                    let right = left.split();
                    if left.leaf {
                        left.next = b;
                    }
                    self.save(pool, b, &right)?;
                    branch.items[left_pos + 1] = right.branch(b)?;
                    self.events.redistributions += 1;
                }
                self.save(pool, a, &left)?;
                branch.items[left_pos] = left.branch(a)?;
            } else {
                self.save(pool, page, &node)?;
                let new = node.branch(page)?;
                if branch.items[i].pair == new.pair {
                    return Ok(());
                }
                branch.items[i] = new;
            }
            page = parent;
            node = branch;
        }
    }
}

use crate::{Error, PAGE_SIZE, PageId, RecordId, Result, format::*};

const SLOT: usize = 4;
const COUNT: usize = 12;
const FRONT: usize = 14;

/// Owned page image. Changes reach the file only through DiskManager::write.
pub struct SlottedPage {
    bytes: Block,
}

impl SlottedPage {
    pub(crate) fn empty(id: PageId) -> Self {
        let mut b = [0; PAGE_SIZE];
        b[..4].copy_from_slice(b"SLOT");
        put_short(&mut b, 4, VERSION);
        put_short(&mut b, 6, 1);
        put_word(&mut b, 8, id.0);
        put_short(&mut b, FRONT, PAGE_SIZE as u16);
        Self { bytes: b }
    }

    pub(crate) fn encoded(&self) -> Block {
        let mut b = self.bytes;
        seal(&mut b);
        b
    }

    pub(crate) fn decode(id: PageId, b: Block) -> Result<Self> {
        verify(&b, 4)?;
        if &b[..4] != b"SLOT" || short(&b, 6) != 1 || word(&b, 8) != id.0 {
            return Err(Error::Corrupt("page kind or ID"));
        }
        let page = Self { bytes: b };
        let front = page.front();
        if front > PAGE_SIZE || HEADER + SLOT * page.count() > front {
            return Err(Error::Corrupt("directory bounds"));
        }
        let mut occupied = [false; PAGE_SIZE];
        for i in 0..page.count() {
            let (start, len) = page.entry(i);
            if (start, len) == (0, 0) {
                continue;
            }
            if start < front || start + len > PAGE_SIZE {
                return Err(Error::Corrupt("record bounds"));
            }
            let region = &mut occupied[start..start + len];
            if region.contains(&true) {
                return Err(Error::Corrupt("overlapping records"));
            }
            region.fill(true);
        }
        Ok(page)
    }

    pub fn id(&self) -> PageId {
        PageId(word(&self.bytes, 8))
    }
    fn count(&self) -> usize {
        short(&self.bytes, COUNT) as usize
    }
    pub(crate) fn slots(&self) -> u16 {
        short(&self.bytes, COUNT)
    }
    pub(crate) fn insert_capacity(&self) -> usize {
        let mut free = PAGE_SIZE - HEADER - SLOT * self.count();
        let mut reuse = false;
        for i in 0..self.count() {
            let (start, len) = self.entry(i);
            reuse |= start == 0;
            free -= len;
        }
        if reuse {
            free
        } else {
            free.saturating_sub(SLOT)
        }
    }

    /// Keep every slot number. Publish the packed image only once it fits.
    pub(crate) fn replace(&mut self, id: RecordId, data: &[u8]) -> Result<()> {
        let old = self.get(id)?.ok_or(Error::InvalidRowId)?;
        if old.len() == data.len() {
            let (start, len) = self.entry(id.slot as usize);
            self.bytes[start..start + len].copy_from_slice(data);
            return Ok(());
        }
        let mut packed = Self::empty(self.id());
        put_short(&mut packed.bytes, COUNT, self.slots());
        let mut end = PAGE_SIZE;
        let directory_end = HEADER + SLOT * self.count();
        for i in 0..self.count() {
            let (start, len) = self.entry(i);
            if start == 0 {
                continue;
            }
            let bytes = if i == id.slot as usize {
                data
            } else {
                &self.bytes[start..start + len]
            };
            if bytes.len() > end - directory_end {
                return Err(Error::Full);
            }
            end -= bytes.len();
            packed.bytes[end..end + bytes.len()].copy_from_slice(bytes);
            packed.set_entry(i, end, bytes.len());
        }
        put_short(&mut packed.bytes, FRONT, end as u16);
        *self = packed;
        Ok(())
    }
    fn front(&self) -> usize {
        short(&self.bytes, FRONT) as usize
    }
    fn entry(&self, i: usize) -> (usize, usize) {
        let pos = HEADER + SLOT * i;
        (
            short(&self.bytes, pos) as usize,
            short(&self.bytes, pos + 2) as usize,
        )
    }
    fn set_entry(&mut self, i: usize, start: usize, len: usize) {
        let pos = HEADER + SLOT * i;
        put_short(&mut self.bytes, pos, start as u16);
        put_short(&mut self.bytes, pos + 2, len as u16);
    }

    /// A missing or deleted slot returns None. A different page is an error.
    pub fn get(&self, id: RecordId) -> Result<Option<&[u8]>> {
        if id.page != self.id() {
            return Err(Error::InvalidPage(id.page));
        }
        let i = id.slot as usize;
        if i >= self.count() {
            return Ok(None);
        }
        let (start, len) = self.entry(i);
        if start == 0 {
            return Ok(None);
        }
        Ok(Some(&self.bytes[start..start + len]))
    }

    /// Deleted IDs are invalid immediately and may be reused on the next insert.
    pub fn delete(&mut self, id: RecordId) -> Result<bool> {
        if self.get(id)?.is_none() {
            return Ok(false);
        }
        let i = id.slot as usize;
        let (start, len) = self.entry(i);
        self.bytes[start..start + len].fill(0);
        self.set_entry(i, 0, 0);
        Ok(true)
    }

    /// Pack live bytes from the end without renumbering slots.
    pub fn compact(&mut self) {
        let mut packed = Self::empty(self.id());
        put_short(&mut packed.bytes, COUNT, self.count() as u16);
        let mut end = PAGE_SIZE;
        for i in 0..self.count() {
            let (start, len) = self.entry(i);
            if start != 0 {
                end -= len;
                packed.bytes[end..end + len].copy_from_slice(&self.bytes[start..start + len]);
                packed.set_entry(i, end, len);
            }
        }
        put_short(&mut packed.bytes, FRONT, end as u16);
        *self = packed;
    }

    pub fn insert(&mut self, data: &[u8]) -> Result<RecordId> {
        let count = self.count();
        let i = (0..count).find(|&i| self.entry(i).0 == 0).unwrap_or(count);
        let new_count = count + usize::from(i == count);
        let directory_end = HEADER + SLOT * new_count;
        if data.len() > self.front().saturating_sub(directory_end) || directory_end > self.front() {
            // Check total space before moving anything, including for empty records.
            let used: usize = (0..count).map(|s| self.entry(s).1).sum();
            if directory_end + used > PAGE_SIZE || data.len() > PAGE_SIZE - directory_end - used {
                return Err(Error::Full);
            }
            self.compact();
        }
        let start = self.front() - data.len();
        self.bytes[start..start + data.len()].copy_from_slice(data);
        self.set_entry(i, start, data.len());
        put_short(&mut self.bytes, COUNT, new_count as u16);
        put_short(&mut self.bytes, FRONT, start as u16);
        Ok(RecordId {
            page: self.id(),
            slot: i as u16,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksummed_invalid_fields_are_rejected() {
        let id = PageId(1);
        let mut p = SlottedPage::empty(id);
        p.insert(b"ab").unwrap();
        p.insert(b"cd").unwrap();
        for (offset, value) in [
            (0, 0),
            (4, 2),
            (6, 2),
            (8, 3),
            (12, u16::MAX),
            (14, 21),
            (14, 4097),
            (20, 1),
            (22, 65535),
            (24, 4094),
            (24, 0),
        ] {
            let mut b = p.encoded();
            put_short(&mut b, offset, value);
            seal(&mut b);
            assert!(SlottedPage::decode(id, b).is_err(), "offset {offset}");
        }
    }
    #[test]
    fn empty_records_still_need_slots() {
        let mut p = SlottedPage::empty(PageId(1));
        for _ in 0..1019 {
            p.insert(&[]).unwrap();
        }
        let before = p.encoded();
        assert!(matches!(p.insert(&[]), Err(Error::Full)));
        assert_eq!(before, p.encoded());
        SlottedPage::decode(p.id(), before).unwrap();
    }
}

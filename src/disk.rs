use crate::{Error, PAGE_SIZE, PageId, Result, SlottedPage, format::*};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

/// One caller owns the database and coordinates all page copies.
pub struct DiskManager {
    file: File,
    count: u32,
    kind: FileKind,
}

// Widen before multiplication. Even u32::MAX + 1 pages fit in u64.
fn offset(id: PageId) -> u64 {
    u64::from(id.0) * PAGE_SIZE as u64
}

impl DiskManager {
    #[cfg(test)]
    pub(crate) fn use_read_only_handle(&mut self, path: &Path) -> Result<()> {
        self.file = File::open(path)?;
        Ok(())
    }

    /// Exclusively create a new file. Existing paths are never truncated.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        Self::create_kind(path, FileKind::Raw)
    }
    pub(crate) fn create_kind(path: impl AsRef<Path>, kind: FileKind) -> Result<Self> {
        let mut file = File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(path)?;
        file.write_all(&metadata(0, kind))?;
        Ok(Self {
            file,
            count: 0,
            kind,
        })
    }

    /// Verify metadata and exact file length. Each data page is validated on read.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_kind(path, FileKind::Raw)
    }
    pub(crate) fn open_kind(path: impl AsRef<Path>, kind: FileKind) -> Result<Self> {
        let mut file = File::options().read(true).write(true).open(path)?;
        let mut b = [0; PAGE_SIZE];
        file.read_exact(&mut b)?;
        let count = parse_metadata(&b, kind)?;
        if file.metadata()?.len() != offset(PageId(count)) + PAGE_SIZE as u64 {
            return Err(Error::Corrupt("file length disagrees with page count"));
        }
        Ok(Self { file, count, kind })
    }
    pub fn page_count(&self) -> u32 {
        self.count
    }

    fn seek_page(&mut self, id: PageId) -> Result<()> {
        if id.0 == 0 || id.0 > self.count {
            return Err(Error::InvalidPage(id));
        }
        self.file.seek(SeekFrom::Start(offset(id)))?;
        Ok(())
    }

    /// Append first, then publish the count. On an I/O error close and inspect the file.
    pub fn allocate(&mut self) -> Result<SlottedPage> {
        self.allocate_records(&[])
    }
    pub(crate) fn allocate_records(&mut self, records: &[&[u8]]) -> Result<SlottedPage> {
        let next = self.count.checked_add(1).ok_or(Error::PageLimit)?;
        let id = PageId(next);
        let mut page = SlottedPage::empty(id);
        for record in records {
            page.insert(record)?;
        }
        if self.file.seek(SeekFrom::End(0))? != offset(id) {
            return Err(Error::Corrupt("unexpected file length before allocation"));
        }
        self.file.write_all(&page.encoded())?;
        self.file.rewind()?;
        self.file.write_all(&metadata(next, self.kind))?;
        self.count = next;
        Ok(page)
    }

    pub fn read(&mut self, id: PageId) -> Result<SlottedPage> {
        self.seek_page(id)?;
        let mut b = [0; PAGE_SIZE];
        self.file.read_exact(&mut b)?;
        SlottedPage::decode(id, b)
    }
    pub fn write(&mut self, page: &SlottedPage) -> Result<()> {
        self.seek_page(page.id())?;
        self.file.write_all(&page.encoded())?;
        Ok(())
    }
    /// Request synchronization of file data and metadata through the OS.
    pub fn sync(&self) -> Result<()> {
        Ok(self.file.sync_all()?)
    }
}

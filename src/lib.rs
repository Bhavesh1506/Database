#![forbid(unsafe_code)]
//! StrataDB version 1 disk storage and bounded buffer pool.
mod buffer;
pub use buffer::{BufferPoolManager, CacheStats, PageGuard};
mod disk;
mod format;
mod page;
pub use disk::DiskManager;
pub use page::SlottedPage;

pub const PAGE_SIZE: usize = 4096;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RecordId {
    pub page: PageId,
    pub slot: u16,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Corrupt(&'static str),
    UnsupportedVersion(u16),
    InvalidPage(PageId),
    Full,
    PageLimit,
    InvalidCapacity,
    AllPinned,
    PageBorrowed,
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "storage I/O: {e}"),
            Self::Corrupt(reason) => write!(f, "invalid database: {reason}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported database version {v}"),
            Self::InvalidPage(id) => write!(f, "invalid page {}", id.0),
            Self::Full => f.write_str("insufficient page space"),
            Self::PageLimit => f.write_str("page ID limit reached"),
            Self::InvalidCapacity => f.write_str("invalid or unavailable buffer capacity"),
            Self::AllPinned => f.write_str("all buffer frames are pinned"),
            Self::PageBorrowed => f.write_str("a read borrow is still active on this page"),
        }
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

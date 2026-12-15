#![forbid(unsafe_code)]
//! StrataDB relational storage, bounded buffer pool and disk pages.
#[cfg(feature = "profile")]
pub mod profile;
macro_rules! span {
    ($label:literal) => {
        #[cfg(feature = "profile")]
        let _timer = $crate::profile::Span($label, std::time::Instant::now());
    };
}
macro_rules! timed {
    ($label:literal,$body:expr) => {{
        span!($label);
        $body
    }};
}
mod catalog;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;
mod database;
mod shared;
pub use shared::{LockStatus, Mode, SharedDatabase, SharedSession};
mod heap;
mod index;
pub use index::{IndexId, IndexInfo, IndexStats};
mod row;
pub mod sql;
pub use catalog::{Table, TableId};
pub use database::Database;
pub use database::TransactionState;
pub use heap::RowId;
pub use row::{Column, ColumnId, DataType, Row, Schema, Value};
mod buffer;
pub use buffer::{BufferPoolManager, CacheStats, PageGuard};
mod disk;
mod format;
mod page;
pub use disk::DiskManager;
pub use page::SlottedPage;

pub const PAGE_SIZE: usize = 4096;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecordId {
    pub page: PageId,
    pub slot: u16,
}

#[derive(Debug)]
pub enum Error {
    LockTimeout,
    Transaction(&'static str),
    CommitFailed {
        outcome: &'static str,
        cause: Box<Error>,
    },
    RecoveryRequired(&'static str),
    Io(std::io::Error),
    Corrupt(&'static str),
    UnsupportedVersion(u16),
    InvalidPage(PageId),
    Full,
    PageLimit,
    InvalidCapacity,
    AllPinned,
    PageBorrowed,
    WrongFormat,
    InvalidSchema(&'static str),
    SchemaMismatch(&'static str),
    InvalidUtf8,
    RowTooLarge,
    DuplicateTable,
    UnknownTable,
    InvalidRowId,
    GenerationLimit,
    KeyTooLarge,
    UnknownIndex,
    DuplicateIndex,
    UniqueViolation,
    IndexUnavailable,
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LockTimeout => f.write_str("database lock timeout"),
            Self::Transaction(s) => write!(f, "transaction: {s}"),
            Self::CommitFailed { outcome, cause } => {
                write!(f, "{outcome}, reopen required: {cause}")
            }
            Self::RecoveryRequired(s) => write!(f, "reopen for recovery: {s}"),
            Self::KeyTooLarge => f.write_str("indexed text exceeds 384 UTF-8 bytes"),
            Self::UnknownIndex => f.write_str("unknown index"),
            Self::DuplicateIndex => f.write_str("duplicate index name"),
            Self::UniqueViolation => f.write_str("duplicate key in unique index"),
            Self::IndexUnavailable => {
                f.write_str("index maintenance failed, close and verify database")
            }
            Self::WrongFormat => f.write_str("wrong file kind for this storage API"),
            Self::InvalidSchema(s) => write!(f, "invalid schema: {s}"),
            Self::SchemaMismatch(s) => write!(f, "row does not match schema: {s}"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8"),
            Self::RowTooLarge => f.write_str("row exceeds one heap page"),
            Self::DuplicateTable => f.write_str("table name already exists"),
            Self::UnknownTable => f.write_str("unknown table"),
            Self::InvalidRowId => f.write_str("invalid row reference or wrong table"),
            Self::GenerationLimit => f.write_str("heap page generation exhausted"),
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

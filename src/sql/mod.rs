//! SQL frontend. Byte offsets are zero based.
mod ast;
mod eval;
mod execute;
mod physical;
mod session;
pub use session::{Output, Session};
mod binder;
mod lexer;
mod logical;
mod parser;
pub use ast::*;
pub use binder::bind;
pub use lexer::complete;
pub use lexer::statements;
pub use logical::*;
pub use parser::parse;
use std::fmt;
#[derive(Debug)]
pub enum SqlError {
    Syntax { offset: usize, message: String },
    Bind(String),
    Execution(String),
    Storage(crate::Error),
}
impl From<crate::Error> for SqlError {
    fn from(e: crate::Error) -> Self {
        Self::Storage(e)
    }
}
impl fmt::Display for SqlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { offset, message } => {
                write!(f, "syntax error at byte {offset}: {message}")
            }
            Self::Bind(s) => write!(f, "binding error: {s}"),
            Self::Execution(s) => write!(f, "execution error: {s}"),
            Self::Storage(e) => write!(f, "storage error: {e}"),
        }
    }
}
impl std::error::Error for SqlError {}
pub type SqlResult<T> = Result<T, SqlError>;
fn syntax(offset: usize, message: impl Into<String>) -> SqlError {
    SqlError::Syntax {
        offset,
        message: message.into(),
    }
}

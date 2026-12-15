use crate::{Column, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    IsNull,
    NotNull,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    Pos,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    Count,
    Sum,
    Min,
    Max,
    Avg,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr<C> {
    Literal(Value),
    Column(C),
    Unary(Op, Box<Self>),
    Binary(Op, Box<Self>, Box<Self>),
    Aggregate(Func, Option<Box<Self>>),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name(pub Option<String>, pub String);
pub type Raw = Expr<Name>;

#[derive(Debug)]
pub struct Source {
    pub name: String,
    pub alias: Option<String>,
}
#[derive(Debug, Default)]
pub struct Select {
    pub projections: Vec<(Option<Raw>, Option<String>)>,
    pub from: Option<Source>,
    pub joins: Vec<(Source, Raw)>,
    pub filter: Option<Raw>,
    pub group: Vec<Raw>,
    pub having: Option<Raw>,
    pub order: Vec<(Raw, bool)>,
    pub limit: Option<usize>,
    pub offset: usize,
}
#[derive(Debug)]
pub enum Statement {
    Begin,
    BeginReadOnly,
    Commit,
    Rollback,
    Create(String, Vec<Column>),
    Index(String, String, String, bool),
    Drop(String),
    Insert(String, Option<Vec<String>>, Vec<Vec<Raw>>),
    Update(String, Vec<(String, Raw)>, Option<Raw>),
    Delete(String, Option<Raw>),
    Select(Box<Select>, bool),
}

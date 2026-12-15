use super::*;
use crate::{IndexId, Schema, TableId};
pub type Scalar = Expr<usize>;
#[derive(Debug)]
pub enum Plan {
    Begin,
    BeginReadOnly,
    Commit,
    Rollback,
    Create(String, Schema),
    Index(String, TableId, String, bool),
    Drop(IndexId),
    Insert(TableId, Vec<usize>, Vec<Vec<Scalar>>),
    Update(TableId, Vec<(usize, Scalar)>, Option<Scalar>),
    Delete(TableId, Option<Scalar>),
    Select(Box<Query>, bool),
}
/// Logical operators in SQL evaluation order. Column slots address concatenated rows.
#[derive(Debug)]
pub struct Query {
    pub source: Option<TableId>,
    pub joins: Vec<(TableId, Scalar)>,
    pub filter: Option<Scalar>,
    pub aggregate: bool,
    pub groups: Vec<Scalar>,
    pub having: Option<Scalar>,
    pub project: Vec<(String, Scalar)>,
    pub sort: Vec<(Scalar, bool)>,
    pub offset: usize,
    pub limit: Option<usize>,
}
impl Query {
    pub fn logical(&self) -> String {
        let mut steps = vec![
            self.source
                .map_or("SingleRow".into(), |id| format!("Scan {id:?}")),
        ];
        for (id, on) in &self.joins {
            steps.push(format!("Join {id:?} ON {on:?}"));
        }
        if let Some(p) = &self.filter {
            steps.push(format!("Filter {p:?}"));
        }
        if self.aggregate {
            steps.push(format!("Aggregate GROUP BY {:?}", self.groups));
        }
        if let Some(p) = &self.having {
            steps.push(format!("Having {p:?}"));
        }
        steps.push(format!("Project {:?}", self.project));
        if !self.sort.is_empty() {
            steps.push(format!("Sort {:?}", self.sort));
        }
        if self.offset != 0 {
            steps.push(format!("Offset {}", self.offset));
        }
        if let Some(n) = self.limit {
            steps.push(format!("Limit {n}"));
        }
        steps.join(" -> ")
    }
}

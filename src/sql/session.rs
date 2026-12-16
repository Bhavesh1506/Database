use super::*;
use crate::{Database, Row};
#[derive(Debug)]
pub struct Output {
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    pub affected: Option<usize>,
}
impl Output {
    pub(crate) fn changed(n: usize) -> Self {
        Self {
            columns: vec![],
            rows: vec![],
            affected: Some(n),
        }
    }
    pub(super) fn result(columns: Vec<String>, rows: Vec<Row>) -> Self {
        Self {
            columns,
            rows,
            affected: None,
        }
    }
}
pub struct Session<'a> {
    db: &'a mut Database,
    options: physical::Options,
}
impl<'a> Session<'a> {
    pub fn new(db: &'a mut Database) -> Self {
        Self {
            db,
            options: Default::default(),
        }
    }
    pub fn force_heap(mut self, force: bool) -> Self {
        self.options.heap = force;
        self
    }
    pub fn force_nested(mut self, force: bool) -> Self {
        self.options.nested = force;
        self
    }
    pub fn force_full_sort(mut self, force: bool) -> Self {
        self.options.full_sort = force;
        self
    }
    pub fn execute(&mut self, sql: &str) -> SqlResult<Output> {
        self.db.access()?;
        self.execute_statement(parse(sql)?)
    }
    pub(crate) fn execute_statement(&mut self, statement: Statement) -> SqlResult<Output> {
        let plan = timed!("bind", bind(self.db, statement))?;
        match plan {
            Plan::Select(..)
            | Plan::Begin
            | Plan::BeginReadOnly
            | Plan::Commit
            | Plan::Rollback => execute::run(self.db, plan, self.options),
            _ => self.db.statement(|db| execute::run(db, plan, self.options)),
        }
    }
}
impl Database {
    pub fn execute_sql(&mut self, sql: &str) -> SqlResult<Output> {
        Session::new(self).execute(sql)
    }
}

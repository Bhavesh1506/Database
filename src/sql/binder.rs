use super::*;
use crate::{Column, DataType, Database, Schema, Table, TableId, Value};
use DataType::{Boolean, Integer, Text};
use SqlError::Bind;
type Ty = Option<DataType>;
fn require(ty: Ty, want: DataType) -> SqlResult<()> {
    if let Some(t) = ty
        && t != want
    {
        return Err(Bind(format!("expected {want:?}, got {t:?}")));
    }
    Ok(())
}
fn table<'a>(db: &'a Database, n: &str) -> SqlResult<&'a Table> {
    db.table_named(n)
        .ok_or_else(|| Bind(format!("unknown table {n}")))
}
#[derive(Default)]
struct Scope<'a> {
    columns: Vec<(String, &'a Column)>,
}
impl<'a> Scope<'a> {
    fn add(&mut self, db: &'a Database, s: Source) -> SqlResult<TableId> {
        let t = table(db, &s.name)?;
        let alias = s.alias.unwrap_or(s.name);
        crate::row::valid_name(&alias).map_err(|e| Bind(e.to_string()))?;
        if self.columns.iter().any(|(a, _)| a == &alias) {
            return Err(Bind(format!("duplicate source {alias}")));
        }
        self.columns
            .extend(t.schema.columns().iter().map(|c| (alias.clone(), c)));
        Ok(t.id)
    }
    fn resolve(&self, name: &Name) -> SqlResult<usize> {
        let mut indices = self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, (a, c))| name.0.as_ref().is_none_or(|q| q == a) && c.name == name.1);
        let i = indices
            .next()
            .ok_or_else(|| Bind(format!("unknown column {}", name.1)))?
            .0;
        if indices.next().is_some() {
            return Err(Bind(format!("ambiguous column {}", name.1)));
        }
        Ok(i)
    }
    fn expr(&self, e: Raw, agg: bool) -> SqlResult<(Scalar, Ty)> {
        use Expr::*;
        use Op::*;
        Ok(match e {
            Literal(v) => {
                let t = match v {
                    Value::Int(_) => Some(Integer),
                    Value::Bool(_) => Some(Boolean),
                    Value::String(_) => Some(Text),
                    Value::Null => None,
                };
                (Literal(v), t)
            }
            Column(n) => {
                let i = self.resolve(&n)?;
                (Column(i), Some(self.columns[i].1.data_type))
            }
            Unary(op, a) => {
                let (x, t) = self.expr(*a, agg)?;
                let ty = match op {
                    Not => {
                        require(t, Boolean)?;
                        Boolean
                    }
                    IsNull | NotNull => Boolean,
                    Pos | Neg => {
                        require(t, Integer)?;
                        Integer
                    }
                    _ => return Err(Bind("invalid unary operator".into())),
                };
                (Unary(op, Box::new(x)), Some(ty))
            }
            Binary(op, a, b) => {
                let (x, t) = self.expr(*a, agg)?;
                let (y, u) = self.expr(*b, agg)?;
                let ty = match op {
                    And | Or => {
                        require(t, Boolean)?;
                        require(u, Boolean)?;
                        Boolean
                    }
                    Eq | Ne | Lt | Le | Gt | Ge => {
                        if let Some(w) = t {
                            require(u, w)?;
                        }
                        Boolean
                    }
                    Add | Sub | Mul | Div | Rem => {
                        require(t, Integer)?;
                        require(u, Integer)?;
                        Integer
                    }
                    _ => return Err(Bind("invalid binary operator".into())),
                };
                (Binary(op, Box::new(x), Box::new(y)), Some(ty))
            }
            Aggregate(f, arg) => {
                if !agg {
                    return Err(Bind("aggregate not allowed here".into()));
                }
                let (arg, t) = if let Some(a) = arg {
                    let (x, t) = self.expr(*a, false)?;
                    (Some(Box::new(x)), t)
                } else if f == Func::Count {
                    (None, None)
                } else {
                    return Err(Bind("only COUNT accepts *".into()));
                };
                let ty = match f {
                    Func::Count => Some(Integer),
                    Func::Sum | Func::Avg => {
                        require(t, Integer)?;
                        Some(if f == Func::Avg { Text } else { Integer })
                    }
                    _ => t,
                };
                (Aggregate(f, arg), ty)
            }
        })
    }
    fn predicate(&self, e: Raw, aggregate: bool) -> SqlResult<Scalar> {
        let (x, t) = self.expr(e, aggregate)?;
        require(t, Boolean)?;
        Ok(x)
    }
    fn value(&self, e: Raw, col: &Column) -> SqlResult<Scalar> {
        let (x, t) = self.expr(e, false)?;
        require(t, col.data_type)?;
        if t.is_none() && !col.nullable {
            return Err(Bind(format!("{} is required", col.name)));
        }
        Ok(x)
    }
}
fn has_aggregate(e: &Scalar) -> bool {
    match e {
        Expr::Aggregate(..) => true,
        Expr::Unary(_, a) => has_aggregate(a),
        Expr::Binary(_, a, b) => has_aggregate(a) || has_aggregate(b),
        _ => false,
    }
}
fn grouped(e: &Scalar, keys: &[Scalar]) -> bool {
    keys.contains(e)
        || match e {
            Expr::Column(_) => false,
            Expr::Unary(_, a) => grouped(a, keys),
            Expr::Binary(_, a, b) => grouped(a, keys) && grouped(b, keys),
            _ => true,
        }
}
fn select(db: &Database, q: Select) -> SqlResult<Query> {
    if q.order.len() > 32 || q.group.len() > 32 {
        return Err(Bind("at most 32 ORDER BY or GROUP BY expressions".into()));
    }
    let mut scope = Scope::default();
    let source = q.from.map(|s| scope.add(db, s)).transpose()?;
    let mut joins = Vec::new();
    for (s, on) in q.joins {
        let id = scope.add(db, s)?;
        joins.push((id, scope.predicate(on, false)?));
    }
    let filter = q.filter.map(|e| scope.predicate(e, false)).transpose()?;
    let groups = q
        .group
        .into_iter()
        .map(|e| scope.expr(e, false).map(|x| x.0))
        .collect::<SqlResult<Vec<_>>>()?;
    let having = q.having.map(|e| scope.predicate(e, true)).transpose()?;
    let mut project = Vec::new();
    for (raw, alias) in q.projections {
        if let Some(e) = raw {
            let name = alias.unwrap_or_else(|| match &e {
                Expr::Column(n) => n.1.clone(),
                Expr::Aggregate(f, _) => format!("{f:?}").to_uppercase(),
                _ => format!("expr{}", project.len() + 1),
            });
            project.push((name, scope.expr(e, true)?.0));
        } else {
            if scope.columns.is_empty() {
                return Err(Bind("* requires FROM".into()));
            }
            project.extend(
                scope
                    .columns
                    .iter()
                    .enumerate()
                    .map(|(i, (_, c))| (c.name.clone(), Expr::Column(i))),
            );
        }
        if project.len() > 1024 {
            return Err(Bind("too many projected columns".into()));
        }
    }
    let mut sort = Vec::new();
    for (raw, desc) in q.order {
        if let Expr::Column(Name(None, n)) = &raw {
            let mut matches = project.iter().filter(|(name, _)| name == n);
            if let Some((_, x)) = matches.next() {
                if matches.next().is_some() {
                    return Err(Bind("ambiguous ORDER BY alias".into()));
                }
                sort.push((x.clone(), desc));
                continue;
            }
        }
        sort.push((scope.expr(raw, true)?.0, desc));
    }
    let outputs = project
        .iter()
        .map(|x| &x.1)
        .chain(sort.iter().map(|x| &x.0))
        .chain(having.iter());
    let aggregate = !groups.is_empty() || outputs.clone().any(has_aggregate);
    if having.is_some() && !aggregate {
        return Err(Bind("HAVING requires grouping or aggregates".into()));
    }
    if aggregate && !outputs.clone().all(|e| grouped(e, &groups)) {
        return Err(Bind("ungrouped column".into()));
    }
    Ok(Query {
        source,
        joins,
        filter,
        aggregate,
        groups,
        having,
        project,
        sort,
        offset: q.offset,
        limit: q.limit,
    })
}

pub fn bind(db: &Database, stmt: Statement) -> SqlResult<Plan> {
    let mut scope = Scope::default();
    Ok(match stmt {
        Statement::Begin => Plan::Begin,
        Statement::BeginReadOnly => Plan::BeginReadOnly,
        Statement::Commit => Plan::Commit,
        Statement::Rollback => Plan::Rollback,
        Statement::Create(n, c) => {
            crate::row::valid_name(&n).map_err(|e| Bind(e.to_string()))?;
            if db.table_named(&n).is_some() {
                return Err(Bind("duplicate table".into()));
            }
            Plan::Create(n, Schema::new(c).map_err(|e| Bind(e.to_string()))?)
        }
        Statement::Index(n, t, c, u) => {
            crate::row::valid_name(&n).map_err(|e| Bind(e.to_string()))?;
            if db.index_named(&n).is_some() {
                return Err(Bind("duplicate index".into()));
            }
            let id = scope.add(
                db,
                Source {
                    name: t,
                    alias: None,
                },
            )?;
            scope.resolve(&Name(None, c.clone()))?;
            Plan::Index(n, id, c, u)
        }
        Statement::Drop(n) => Plan::Drop(
            db.index_named(&n)
                .ok_or_else(|| Bind("unknown index".into()))?
                .id,
        ),
        Statement::Insert(n, names, rows) => {
            let t = table(db, &n)?;
            let cols = t.schema.columns();
            let mut slots = Vec::new();
            if let Some(names) = names {
                for n in names {
                    let i = cols
                        .iter()
                        .position(|c| c.name == n)
                        .ok_or_else(|| Bind(format!("unknown column {n}")))?;
                    if slots.contains(&i) {
                        return Err(Bind("duplicate INSERT column".into()));
                    }
                    slots.push(i);
                }
            } else {
                slots.extend(0..cols.len());
            }
            if cols
                .iter()
                .enumerate()
                .any(|(i, c)| !c.nullable && !slots.contains(&i))
            {
                return Err(Bind("missing required column".into()));
            }
            let mut values = Vec::new();
            for row in rows {
                if row.len() != slots.len() {
                    return Err(Bind("INSERT column count".into()));
                }
                values.push(
                    row.into_iter()
                        .zip(&slots)
                        .map(|(e, &i)| scope.value(e, &cols[i]))
                        .collect::<SqlResult<_>>()?,
                );
            }
            Plan::Insert(t.id, slots, values)
        }
        Statement::Update(n, assignments, p) => {
            let id = scope.add(
                db,
                Source {
                    name: n,
                    alias: None,
                },
            )?;
            let mut values = Vec::new();
            for (n, e) in assignments {
                let i = scope.resolve(&Name(None, n))?;
                if values.iter().any(|(j, _)| *j == i) {
                    return Err(Bind("duplicate assignment".into()));
                }
                values.push((i, scope.value(e, scope.columns[i].1)?));
            }
            Plan::Update(
                id,
                values,
                p.map(|e| scope.predicate(e, false)).transpose()?,
            )
        }
        Statement::Delete(n, p) => {
            let id = scope.add(
                db,
                Source {
                    name: n,
                    alias: None,
                },
            )?;
            Plan::Delete(id, p.map(|e| scope.predicate(e, false)).transpose()?)
        }
        Statement::Select(q, explain) => Plan::Select(Box::new(select(db, *q)?), explain),
    })
}

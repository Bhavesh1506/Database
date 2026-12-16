use super::*;
use crate::{Database, IndexId, TableId, Value};
use std::ops::Bound::{self, *};
#[derive(Debug)]
pub enum Access {
    SingleRow,
    HeapScan(TableId),
    IndexLookup(IndexId, Value),
    IndexRange(IndexId, Bound<Value>, Bound<Value>),
}
fn literal(e: &Scalar) -> Option<Value> {
    match e {
        Expr::Literal(Value::Null) => None,
        Expr::Literal(Value::String(s)) if s.len() > 384 => None,
        Expr::Literal(v) => Some(v.clone()),
        Expr::Unary(Op::Neg | Op::Pos, x) if matches!(x.as_ref(), Expr::Literal(Value::Int(_))) => {
            eval::eval(e, &[], &[]).ok()
        }
        _ => None,
    }
}
// A conjunct on this column is necessary for every qualifying row.
// Always keep the entire predicate as a residual, even for exact probes.
fn bounds(e: &Scalar, col: usize, lower: &mut Bound<Value>, upper: &mut Bound<Value>) {
    use Op::*;
    match e {
        Expr::Binary(And, a, b) => {
            bounds(a, col, lower, upper);
            bounds(b, col, lower, upper);
        }
        Expr::Unary(IsNull, a) if **a == Expr::Column(col) => {
            *lower = Included(Value::Null);
            *upper = lower.clone();
        }
        Expr::Unary(NotNull, a) if **a == Expr::Column(col) => *lower = Excluded(Value::Null),
        Expr::Binary(op, a, b) if **a == Expr::Column(col) => {
            let Some(v) = literal(b) else { return };
            match op {
                Eq => {
                    *lower = Included(v);
                    *upper = lower.clone();
                }
                Gt => *lower = Excluded(v),
                Ge => *lower = Included(v),
                Lt => *upper = Excluded(v),
                Le => *upper = Included(v),
                _ => {}
            }
        }
        _ => {}
    }
}
fn fallible(e: &Scalar) -> bool {
    match e {
        Expr::Binary(Op::Add | Op::Sub | Op::Div | Op::Mul | Op::Rem, ..) => true,
        Expr::Unary(Op::Neg, _) if literal(e).is_none() => true,
        Expr::Binary(_, a, b) => fallible(a) || fallible(b),
        Expr::Unary(_, a) => fallible(a),
        _ => false,
    }
}
pub fn choose(
    db: &Database,
    table: Option<TableId>,
    predicate: Option<&Scalar>,
    force: bool,
) -> Access {
    let Some(t) = table else {
        return Access::SingleRow;
    };
    let mut path = Access::HeapScan(t);
    if let Some(p) = predicate
        && !force
        && !fallible(p)
    {
        for ix in db.list_indexes().filter(|ix| ix.table == t) {
            let (mut lo, mut hi) = (Unbounded, Unbounded);
            bounds(p, ix.column_index(), &mut lo, &mut hi);
            if let (Included(x), Included(y)) = (&lo, &hi)
                && x == y
            {
                return Access::IndexLookup(ix.id, x.clone());
            }
            if (lo != Unbounded || hi != Unbounded) && matches!(path, Access::HeapScan(_)) {
                path = Access::IndexRange(ix.id, lo, hi);
            }
        }
    }
    path
}
#[derive(Default, Clone, Copy)]
pub(super) struct Options {
    pub heap: bool,
    pub nested: bool,
    pub full_sort: bool,
}
pub(super) type JoinKey = Option<(usize, usize)>;
fn join_key(e: &Scalar, width: usize) -> JoinKey {
    match e {
        Expr::Binary(Op::And, a, b) => join_key(a, width).or_else(|| join_key(b, width)),
        Expr::Binary(Op::Eq, a, b) => {
            let (Expr::Column(x), Expr::Column(y)) = (a.as_ref(), b.as_ref()) else {
                return None;
            };
            let (left, right) = (*x.min(y), *x.max(y));
            if left < width && right >= width {
                Some((left, right - width))
            } else {
                None
            }
        }
        _ => None,
    }
}
pub(super) fn joins(db: &Database, q: &Query, force: bool) -> SqlResult<Vec<JoinKey>> {
    if q.joins.is_empty() {
        return Ok(vec![]);
    }
    let mut width = db
        .table(
            q.source
                .ok_or_else(|| SqlError::Execution("missing join source".into()))?,
        )?
        .schema
        .columns()
        .len();
    q.joins
        .iter()
        .map(|(t, on)| {
            // Eager arithmetic must still see errors on rejected pairs.
            let key = if force || fallible(on) {
                None
            } else {
                join_key(on, width)
            };
            width += db.table(*t)?.schema.columns().len();
            Ok(key)
        })
        .collect()
}
pub fn explain(q: &Query, access: &Access, joins: &[JoinKey], top: Option<usize>) -> String {
    let mut steps = vec![format!("{access:?}")];
    for ((t, _), key) in q.joins.iter().zip(joins) {
        let method = if key.is_some() {
            "HashJoin (bounded)"
        } else {
            "NestedLoop"
        };
        steps.push(format!("{method} HeapScan({t:?})"));
    }
    if q.filter.is_some() {
        steps.push("ResidualFilter".into());
    }
    if q.aggregate {
        steps.push("HashAggregate".into());
    }
    if q.having.is_some() {
        steps.push("Having".into());
    }
    steps.push("Project".into());
    if !q.sort.is_empty() {
        steps.push(top.map_or_else(|| "Sort".into(), |k| format!("TopK({k})")));
    }
    if q.offset != 0 {
        steps.push(format!("Offset {}", q.offset));
    }
    if let Some(n) = q.limit {
        steps.push(format!("Limit {n}"));
    }
    steps.join(" -> ")
}

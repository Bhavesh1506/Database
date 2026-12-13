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
pub fn explain(q: &Query, access: &Access) -> String {
    let mut steps = vec![format!("{access:?}")];
    for (t, _) in &q.joins {
        steps.push(format!("NestedLoop HeapScan({t:?})"));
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
        steps.push("Sort".into());
    }
    if q.offset != 0 {
        steps.push(format!("Offset {}", q.offset));
    }
    if let Some(n) = q.limit {
        steps.push(format!("Limit {n}"));
    }
    steps.join(" -> ")
}

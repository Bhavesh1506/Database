use super::{
    eval::{compare, eval, passes},
    physical::Access,
    *,
};
use crate::{Database, Row, RowId, TableId, Value};
use std::collections::HashMap;

type Stream<'a> = Box<dyn Iterator<Item = SqlResult<Row>> + 'a>;
fn scan<'a>(db: &'a Database, path: &Access) -> SqlResult<Stream<'a>> {
    let it: Box<dyn Iterator<Item = crate::Result<(RowId, Row)>> + '_> = match path {
        Access::SingleRow => return Ok(Box::new(std::iter::once(Ok(Vec::new())))),
        Access::HeapScan(t) => Box::new(db.scan(*t)?),
        Access::IndexLookup(id, key) => Box::new(db.index_lookup(*id, key)?),
        Access::IndexRange(id, lo, hi) => {
            Box::new(db.index_range_scan(*id, lo.as_ref(), hi.as_ref())?)
        }
    };
    Ok(Box::new(it.map(|entry| Ok(entry?.1))))
}

// Account for owned values at each blocking operator and the public result.
#[derive(Default)]
struct Budget(usize);
impl Budget {
    fn charge(&mut self, row: &Row) -> SqlResult<()> {
        self.0 += 64
            + row.len() * std::mem::size_of::<Value>()
            + row
                .iter()
                .map(|v| if let Value::String(s) = v { s.len() } else { 0 })
                .sum::<usize>();
        if self.0 > 64 * 1024 * 1024 {
            return Err(SqlError::Execution(
                "materialized data exceeds 64 MiB budget".into(),
            ));
        }
        Ok(())
    }
}
fn join<'a>(mut outer: Stream<'a>, inner: Vec<Row>, on: &'a Scalar) -> Stream<'a> {
    let mut current = Vec::new();
    let mut pos = inner.len();
    Box::new(std::iter::from_fn(move || {
        loop {
            if inner.is_empty() {
                return None;
            }
            if pos == inner.len() {
                match outer.next()? {
                    Err(e) => return Some(Err(e)),
                    Ok(row) => current = row,
                }
                pos = 0;
            }
            let row = timed!("join_copy", {
                let mut row = current.clone();
                row.extend_from_slice(&inner[pos]);
                row
            });
            pos += 1;
            match passes(Some(on), &row, &[]) {
                Ok(true) => return Some(Ok(row)),
                Ok(false) => {}
                Err(e) => return Some(Err(e)),
            }
        }
    }))
}

fn select(db: &Database, q: &Query, heap: bool, explain: bool) -> SqlResult<Output> {
    let path = timed!(
        "plan",
        physical::choose(db, q.source, q.filter.as_ref(), heap || !q.joins.is_empty())
    );
    span!("select");
    if explain {
        return Ok(Output::result(
            vec!["logical".into(), "physical".into()],
            vec![vec![
                Value::String(q.logical()),
                Value::String(physical::explain(q, &path)),
            ]],
        ));
    }
    let columns = q.project.iter().map(|x| x.0.clone()).collect();
    let limit = q.limit.unwrap_or(usize::MAX);
    if limit == 0 {
        return Ok(Output::result(columns, vec![]));
    }
    let mut budget = Budget::default();
    let mut stream = scan(db, &path)?;
    for (id, on) in &q.joins {
        let mut inner = Vec::new();
        for entry in db.scan(*id)? {
            let row = entry?.1;
            budget.charge(&row)?;
            inner.push(row);
        }
        stream = join(stream, inner, on);
    }
    let mut results = Vec::new();
    let mut skip = q.offset;
    let mut emit = |row: &Row, group: &[Row]| -> SqlResult<bool> {
        if !passes(q.having.as_ref(), row, group)? {
            return Ok(false);
        }
        if q.sort.is_empty() && skip > 0 {
            skip -= 1;
            return Ok(false);
        }
        let output = q
            .project
            .iter()
            .map(|(_, x)| eval(x, row, group))
            .collect::<SqlResult<Row>>()?;
        let keys = q
            .sort
            .iter()
            .map(|(x, _)| eval(x, row, group))
            .collect::<SqlResult<Row>>()?;
        budget.charge(&output)?;
        budget.charge(&keys)?;
        results.push((keys, output));
        Ok(q.sort.is_empty() && results.len() == limit)
    };
    if q.aggregate {
        let mut groups: HashMap<Row, Vec<Row>> = HashMap::new();
        let mut memory = Budget::default();
        if q.groups.is_empty() {
            groups.insert(vec![], vec![]);
        }
        for item in stream {
            let row = item?;
            if passes(q.filter.as_ref(), &row, &[])? {
                let key = q
                    .groups
                    .iter()
                    .map(|x| eval(x, &row, &[]))
                    .collect::<SqlResult<Row>>()?;
                memory.charge(&row)?;
                memory.charge(&key)?;
                groups.entry(key).or_default().push(row);
            }
        }
        let empty = Vec::new();
        for group in groups.into_values() {
            if emit(group.first().unwrap_or(&empty), &group)? {
                break;
            }
        }
    } else {
        for item in stream {
            let row = item?;
            if passes(q.filter.as_ref(), &row, &[])? && emit(&row, &[])? {
                break;
            }
        }
    }
    if !q.sort.is_empty() {
        span!("sort");
        results.sort_by(|(a, _), (b, _)| {
            for ((x, y), (_, desc)) in a.iter().zip(b).zip(&q.sort) {
                let ord = compare(x, y);
                if !ord.is_eq() {
                    return if *desc { ord.reverse() } else { ord };
                }
            }
            std::cmp::Ordering::Equal
        });
    }
    Ok(Output::result(
        columns,
        results
            .into_iter()
            .skip(skip)
            .take(limit)
            .map(|(_, r)| r)
            .collect(),
    ))
}

// Read targets under an immutable borrow. Release the scan before the first write.
fn modify(
    db: &mut Database,
    t: TableId,
    filter: Option<Scalar>,
    updates: Option<Vec<(usize, Scalar)>>,
) -> SqlResult<usize> {
    let mut targets = Vec::new();
    let mut budget = Budget::default();
    for item in db.scan(t)? {
        let (id, row) = item?;
        if !passes(filter.as_ref(), &row, &[])? {
            continue;
        }
        let replacement = if let Some(assignments) = &updates {
            let mut new = row.clone();
            for (i, e) in assignments {
                new[*i] = eval(e, &row, &[])?;
            }
            db.table(t)?.schema.encode(&new)?;
            Some(new)
        } else {
            None
        };
        budget.charge(replacement.as_ref().unwrap_or(&row))?;
        targets.push((id, replacement));
    }
    let mut n = 0;
    for (id, new) in targets {
        let changed = if let Some(row) = new {
            match db.update(t, id, &row) {
                // A growing tuple can move because SQL has no exposed physical row ID.
                // Both operations share the outer statement savepoint.
                Err(crate::Error::Full) if db.delete(t, id)? => {
                    db.insert(t, &row)?;
                    true
                }
                result => result?,
            }
        } else {
            db.delete(t, id)?
        };
        if changed {
            n += 1;
        }
    }
    Ok(n)
}

pub fn run(db: &mut Database, plan: Plan, heap: bool) -> SqlResult<Output> {
    let n = match plan {
        Plan::Begin => {
            db.begin()?;
            0
        }
        Plan::BeginReadOnly => {
            db.begin_read_only()?;
            0
        }
        Plan::Commit => {
            db.commit()?;
            0
        }
        Plan::Rollback => {
            db.rollback()?;
            0
        }
        Plan::Create(n, s) => {
            db.create_table(&n, s)?;
            0
        }
        Plan::Index(n, t, c, u) => {
            db.create_index(t, &n, &c, u)?;
            0
        }
        Plan::Drop(id) => {
            db.drop_index(id)?;
            0
        }
        Plan::Select(q, explain) => return select(db, &q, heap, explain),
        Plan::Insert(t, slots, values) => {
            let width = db.table(t)?.schema.columns().len();
            let n = values.len();
            for tuple in values {
                let mut row = vec![Value::Null; width];
                for (&i, x) in slots.iter().zip(tuple) {
                    row[i] = eval(&x, &[], &[])?;
                }
                db.insert(t, &row)?;
            }
            n
        }
        Plan::Delete(t, p) => modify(db, t, p, None)?,
        Plan::Update(t, a, p) => modify(db, t, p, Some(a))?,
    };
    Ok(Output::changed(n))
}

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
    fn cost(row: &Row) -> usize {
        64 + row.len() * std::mem::size_of::<Value>()
            + row
                .iter()
                .map(|v| if let Value::String(s) = v { s.len() } else { 0 })
                .sum::<usize>()
    }
    fn charge(&mut self, row: &Row) -> SqlResult<()> {
        self.0 += Self::cost(row);
        if self.0 > 64 * 1024 * 1024 {
            return Err(SqlError::Execution(
                "materialized data exceeds 64 MiB budget".into(),
            ));
        }
        Ok(())
    }
}
struct Buckets {
    probe: usize,
    heads: HashMap<Value, usize>,
    next: Vec<usize>,
}
#[cfg(test)]
#[test]
fn oversized_hash_table_uses_nested_fallback() {
    let rows = vec![vec![Value::Int(4)], vec![Value::Int(4)]];
    let mut remaining = 1;
    assert!(build(&rows, Some((0, 0)), &mut remaining).is_none());
    assert_eq!(remaining, 1);
}
fn build(inner: &[Row], key: physical::JoinKey, remaining: &mut usize) -> Option<Buckets> {
    let (probe, col) = key?;
    let mut bytes = inner.len().checked_mul(128)?;
    for row in inner {
        if let Value::String(s) = &row[col] {
            bytes = bytes.checked_add(s.len())?;
        }
    }
    if bytes > *remaining {
        return None;
    }
    let mut heads = HashMap::new();
    heads.try_reserve(inner.len()).ok()?;
    let mut next = vec![inner.len(); inner.len()];
    // Reverse linking preserves original inner scan order, including duplicates.
    for (i, row) in inner.iter().enumerate().rev() {
        if row[col] != Value::Null {
            next[i] = heads.insert(row[col].clone(), i).unwrap_or(inner.len());
        }
    }
    *remaining -= bytes;
    Some(Buckets { probe, heads, next })
}
fn join<'a>(
    mut outer: Stream<'a>,
    inner: Vec<Row>,
    on: &'a Scalar,
    buckets: Option<Buckets>,
) -> Stream<'a> {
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
                pos = if let Some(b) = &buckets {
                    let Some(&first) = b.heads.get(&current[b.probe]) else {
                        continue;
                    };
                    first
                } else {
                    0
                };
            }
            let row = timed!("join_copy", {
                let mut row = current.clone();
                row.extend_from_slice(&inner[pos]);
                row
            });
            pos = buckets.as_ref().map_or(pos + 1, |b| b.next[pos]);
            match passes(Some(on), &row, &[]) {
                Ok(true) => return Some(Ok(row)),
                Ok(false) => {}
                Err(e) => return Some(Err(e)),
            }
        }
    }))
}

fn select(
    db: &Database,
    q: &Query,
    options: physical::Options,
    explain: bool,
) -> SqlResult<Output> {
    let joins = physical::joins(db, q, options.nested)?;
    let path = timed!(
        "plan",
        physical::choose(
            db,
            q.source,
            q.filter.as_ref(),
            options.heap || !q.joins.is_empty()
        )
    );
    span!("select");
    let top = q
        .limit
        .and_then(|n| n.checked_add(q.offset))
        .filter(|k| !options.full_sort && !q.sort.is_empty() && (1..=4096).contains(k));
    if explain {
        return Ok(Output::result(
            vec!["logical".into(), "physical".into()],
            vec![vec![
                Value::String(q.logical()),
                Value::String(physical::explain(q, &path, &joins, top)),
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
    let mut remaining = 8 * 1024 * 1024;
    for ((id, on), key) in q.joins.iter().zip(joins) {
        let mut inner = Vec::new();
        for entry in db.scan(*id)? {
            let row = entry?.1;
            budget.charge(&row)?;
            inner.push(row);
        }
        let buckets = build(&inner, key, &mut remaining);
        stream = join(stream, inner, on, buckets);
    }
    let mut results = Vec::new();
    // Include the scan ordinal to preserve ties across unstable partitions.
    type Candidate = (Row, Row, usize);
    let order = |(a, _, i): &Candidate, (b, _, j): &Candidate| {
        for ((x, y), (_, desc)) in a.iter().zip(b).zip(&q.sort) {
            let ord = compare(x, y);
            if !ord.is_eq() {
                return if *desc { ord.reverse() } else { ord };
            }
        }
        i.cmp(j)
    };
    let mut ordinal = 0usize;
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
        results.push((keys, output, ordinal));
        ordinal = ordinal
            .checked_add(1)
            .ok_or_else(|| SqlError::Execution("too many candidates".into()))?;
        if let Some(k) = top
            && results.len() == 2 * k
        {
            span!("partition");
            results.select_nth_unstable_by(k, order);
            for (keys, row, _) in results.drain(k..) {
                budget.0 -= Budget::cost(&keys) + Budget::cost(&row);
            }
        }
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
        results.sort_unstable_by(order);
    }
    Ok(Output::result(
        columns,
        results
            .into_iter()
            .skip(skip)
            .take(limit)
            .map(|(_, r, _)| r)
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

pub fn run(db: &mut Database, plan: Plan, options: physical::Options) -> SqlResult<Output> {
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
        Plan::Select(q, explain) => return select(db, &q, options, explain),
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

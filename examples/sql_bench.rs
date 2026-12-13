//! Bounded read-only SQL experiment. Run with cargo run --release --example sql_bench.
#[path = "../tests/common/mod.rs"]
mod common;
use std::{hint::black_box, time::Instant};
use stratadb::{
    Database, IndexId, TableId,
    Value::Int,
    sql::{self, Session, SqlResult},
};

fn timed(reps: usize, mut task: impl FnMut() -> SqlResult<usize>) -> SqlResult<(u128, usize)> {
    let start = Instant::now();
    let mut rows = 0;
    for _ in 0..reps {
        rows += black_box(task()?);
    }
    Ok((start.elapsed().as_nanos(), rows))
}
fn sample(
    db: &mut Database,
    n: usize,
    round: usize,
    (case, query, force, reps): (&str, &str, bool, usize),
    ix: IndexId,
) -> SqlResult<()> {
    let before = db.stats();
    let (ns, count) = match case {
        "parse" => timed(reps, || {
            black_box(sql::parse(black_box(query))?);
            Ok(0)
        })?,
        "bind" => {
            let plans = (0..reps)
                .map(|_| sql::parse(query))
                .collect::<SqlResult<Vec<_>>>()?;
            let mut plans = plans.into_iter();
            timed(reps, || {
                black_box(sql::bind(db, plans.next().unwrap())?);
                Ok(0)
            })?
        }
        "rust" => timed(reps, || {
            let r = db
                .index_lookup(ix, &Int((n / 2) as i64))?
                .collect::<stratadb::Result<Vec<_>>>()?;
            Ok(black_box(r).len())
        })?,
        _ => timed(reps, || {
            let output = Session::new(db).force_heap(force).execute(query)?;
            Ok(black_box(output).rows.len())
        })?,
    };
    let after = db.stats();
    let expected = match case {
        "parse" | "bind" => 0,
        "index_range" | "heap_range" => n / 100,
        "filter" => n / 10,
        "sort" => 25,
        "group" => 10,
        "join" => n,
        _ => 1,
    };
    assert_eq!(count, reps * expected);
    println!(
        "{n},{round},{case},{reps},{ns},{count},{},{},{}",
        after.hits - before.hits,
        after.misses - before.misses,
        after.reads - before.reads
    );
    Ok(())
}
fn populate(db: &mut Database, n: usize) -> SqlResult<(TableId, IndexId)> {
    db.execute_sql("create table items(id integer not null, bucket integer not null)")?;
    db.execute_sql("create table labels(k integer not null)")?;
    let t = db.table_named("items").unwrap().id;
    let labels = db.table_named("labels").unwrap().id;
    for i in 0..10 {
        db.insert(labels, &[Int(i)])?;
    }
    for i in 0..n as i64 {
        db.insert(t, &[Int(i), Int(i % 10)])?;
    }
    let ix = db.create_index(t, "by_id", "id", true)?;
    db.sync()?;
    Ok((t, ix))
}
fn main() -> SqlResult<()> {
    println!("rows,round,case,repetitions,ns,returned,hits,misses,reads");
    for n in [1000, 10000, 100000] {
        let tmp = common::Temp::new();
        let mut db = Database::create(&tmp.0, 32)?;
        let (_, ix) = populate(&mut db, n)?;
        let eq = format!("select * from items where id={}", n / 2);
        let range = format!(
            "select * from items where id>={} and id<{}",
            n / 2,
            n / 2 + n / 100
        );
        let filter = "select id+1 from items where bucket=4";
        let sort = "select id from items order by bucket desc,id limit 25";
        let group = "select bucket,count(*),sum(id) from items group by bucket";
        let join = "select items.id from items join labels on items.bucket=labels.k";
        for (query, expected) in [
            (&*eq, "IndexLookup"),
            (&*range, "IndexRange"),
            (filter, "HeapScan"),
            (join, "NestedLoop"),
        ] {
            let plan = db.execute_sql(&format!("explain {query}"))?;
            assert!(format!("{:?}", plan.rows).contains(expected));
        }
        for round in 0..=3 {
            for (case, q, force, reps) in [
                ("parse", &*eq, false, 1000),
                ("bind", &*eq, false, 1000),
                ("rust", &*eq, false, 100),
                ("index_eq", &*eq, false, 100),
                ("heap_eq", &*eq, true, 3),
                ("index_range", &*range, false, 3),
                ("heap_range", &*range, true, 3),
                ("filter", filter, false, 2),
                ("sort", sort, false, 1),
                ("group", group, false, 2),
                ("join", join, false, 1),
            ] {
                sample(&mut db, n, round, (case, q, force, reps), ix)?;
            }
        }
        db.close()?;
    }
    Ok(())
}

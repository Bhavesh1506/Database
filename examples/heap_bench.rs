//! Bounded, reproducible relational workload. Run in release mode.
#[path = "../tests/common/mod.rs"]
mod common;
use std::time::Instant;
use stratadb::{CacheStats, Column, DataType, Database, Error, PAGE_SIZE, Result, Schema, Value};

fn report(start: Instant, before: CacheStats, db: &Database) -> [u64; 4] {
    let elapsed = start.elapsed().as_nanos() as u64;
    let after = db.stats();
    [
        elapsed,
        after.reads - before.reads,
        after.writes - before.writes,
        after.allocations - before.allocations,
    ]
}

fn sample(n: usize, width: usize, frames: usize, round: usize) -> Result<()> {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, frames)?;
    let schema = Schema::new(vec![
        Column::new("num", DataType::Integer, false),
        Column::new("text", DataType::Text, false),
        Column::new("flag", DataType::Boolean, false),
    ])?;
    let mut row = vec![
        Value::Int(0),
        Value::String("a".repeat(width)),
        Value::Bool(true),
    ];
    let encoded = schema.encode(&row)?.len();
    let table = db.create_table("test", schema)?;
    db.sync()?;
    let mut ids = Vec::with_capacity(n);
    let before = db.stats();
    let start = Instant::now();
    for i in 0..n {
        row[0] = Value::Int(i as i64);
        ids.push(db.insert(table, &row)?);
    }
    db.sync()?;
    let insert = report(start, before, &db);
    let heap_pages = db.page_count() - 1;
    let bytes = std::fs::metadata(&t.0)?.len();
    assert_eq!(bytes, (u64::from(heap_pages) + 2) * PAGE_SIZE as u64);
    db.close()?;

    // Open validates rows and primes the pool. Report the following scan separately.
    let mut db = Database::open(&t.0, frames)?;
    let before = db.stats();
    let start = Instant::now();
    let mut seen = 0;
    for result in db.scan(table)? {
        let (rid, actual) = result?;
        row[0] = Value::Int(seen as i64);
        if ids.get(seen) != Some(&rid) || actual != row {
            return Err(Error::Corrupt("scan mismatch"));
        }
        seen += 1;
    }
    let scan = report(start, before, &db);
    assert_eq!(seen, n);
    let mut seed = 12345u32;
    let probes: Vec<_> = (0..n.min(10000))
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 4) as usize % n
        })
        .collect();
    let before = db.stats();
    let start = Instant::now();
    for &i in &probes {
        row[0] = Value::Int(i as i64);
        if db.get(table, ids[i])?.as_ref() != Some(&row) {
            return Err(Error::Corrupt("point mismatch"));
        }
    }
    let point = report(start, before, &db);

    let before = db.stats();
    let start = Instant::now();
    for id in ids.iter().step_by(10) {
        assert!(db.delete(table, *id)?);
    }
    let mut recycled = 0;
    for i in (0..n).step_by(10) {
        row[0] = Value::Int(i as i64);
        let new = db.insert(table, &row)?;
        if new.record.page.0 <= heap_pages + 1 {
            recycled += 1;
        }
    }
    db.sync()?;
    let reuse = report(start, before, &db);
    assert_eq!(db.page_count(), heap_pages + 1);
    assert_eq!(db.scan(table)?.try_fold(0, |n, x| x.map(|_| n + 1))?, n);
    db.close()?;
    print!("{round},{n},{width},{frames},{encoded},{heap_pages},{bytes},{recycled}");
    for metrics in [insert, scan, point, reuse] {
        for m in metrics {
            print!(",{m}");
        }
    }
    println!();
    Ok(())
}

fn main() -> Result<()> {
    print!("round,rows,text_bytes,frames,encoded_bytes,heap_pages,file_bytes,reused");
    for name in ["insert", "scan", "point", "reuse"] {
        print!(",{name}_ns,{name}_reads,{name}_writes,{name}_alloc");
    }
    println!();
    for n in [1000, 10000, 100000] {
        for width in [16, 192] {
            for round in 0..=3 {
                let modes = if round % 2 == 0 { [1, 32] } else { [32, 1] };
                for frames in modes {
                    sample(n, width, frames, round)?;
                }
            }
        }
    }
    Ok(())
}

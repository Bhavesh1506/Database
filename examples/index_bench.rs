//! Run with cargo run --release --example index_bench
#[path = "../tests/common/mod.rs"]
mod common;
use std::{io::Write, ops::Bound::*, time::Instant};
use stratadb::{Column, DataType, Database, IndexId, Result, RowId, Schema, TableId, Value::Int};

fn query(
    db: &Database,
    t: TableId,
    ix: Option<IndexId>,
    keys: &[i64],
    width: i64,
) -> Result<Vec<(usize, u64)>> {
    let mut result = Vec::new();
    for &lo in keys {
        let hi = lo + width;
        let mut count = 0;
        let mut sum = 0;
        if let Some(id) = ix {
            if width == 1 {
                for r in db.index_lookup(id, &Int(lo))? {
                    let (rid, _) = r?;
                    count += 1;
                    sum += rid.generation;
                }
            } else {
                for r in db.index_range_scan(id, Included(&Int(lo)), Excluded(&Int(hi)))? {
                    let (rid, _) = r?;
                    count += 1;
                    sum += rid.generation;
                }
            }
        } else {
            for r in db.scan(t)? {
                let (rid, row) = r?;
                if matches!(row[0],Int(k) if k>=lo && k<hi) {
                    count += 1;
                    sum += rid.generation;
                }
            }
        }
        result.push((count, sum));
    }
    Ok(result)
}

fn edits(db: &mut Database, t: TableId, ids: &[RowId]) -> Result<[u128; 3]> {
    let start = Instant::now();
    for i in 0..256 {
        db.insert(t, &[Int(-1 - i)])?;
    }
    db.sync()?;
    let insert = start.elapsed().as_nanos();
    let start = Instant::now();
    for (i, &id) in ids[256..512].iter().enumerate() {
        assert!(db.update(t, id, &[Int(-1000 - i as i64)])?);
    }
    db.sync()?;
    let update = start.elapsed().as_nanos();
    let start = Instant::now();
    for &id in &ids[..256] {
        assert!(db.delete(t, id)?);
    }
    db.sync()?;
    Ok([insert, update, start.elapsed().as_nanos()])
}

fn run(n: usize, kind: &str, frames: usize, round: usize) -> Result<()> {
    let t = common::Temp::new();
    let copy = common::Temp::new();
    let mut keys: Vec<_> = (0..n as i64).collect();
    let mut seed = 0x5eedu32;
    if kind == "random" {
        for i in (1..n).rev() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            keys.swap(i, seed as usize % (i + 1));
        }
    }
    if kind == "duplicates" {
        for k in &mut keys {
            *k %= 100;
        }
    }
    let domain = if kind == "duplicates" { 100 } else { n as i64 };
    let probes = [0, domain / 5, domain / 2, domain * 3 / 4, domain - 1];
    let mut db = Database::create(&t.0, frames)?;
    let table = db.create_table(
        "t",
        Schema::new(vec![Column::new("k", DataType::Integer, false)])?,
    )?;
    let mut ids = Vec::with_capacity(n);
    for k in keys {
        ids.push(db.insert(table, &[Int(k)])?);
    }
    db.close()?;
    let base = std::fs::copy(&t.0, &copy.0)?;
    let start = Instant::now();
    let mut plain = Database::open(&copy.0, frames)?;
    let heap_open = start.elapsed().as_nanos();
    query(&plain, table, None, &probes[..1], 1)?;
    let start = Instant::now();
    let expected = query(&plain, table, None, &probes, 1)?;
    let heap_lookup = start.elapsed().as_nanos();
    let heap_edits = edits(&mut plain, table, &ids)?;
    let mut db = Database::open(&t.0, frames)?;
    let start = Instant::now();
    let ix = db.create_index(table, "key", "k", false)?;
    db.sync()?;
    let build = start.elapsed().as_nanos();
    let before = db.validate_index(ix)?;
    let extra = std::fs::metadata(&t.0)?.len() - base;
    db.close()?;
    let start = Instant::now();
    let mut db = Database::open(&t.0, frames)?;
    let reopen = start.elapsed().as_nanos();
    query(&db, table, Some(ix), &probes[..1], 1)?;
    let stats = db.stats();
    let start = Instant::now();
    let actual = query(&db, table, Some(ix), &probes, 1)?;
    let lookup = start.elapsed().as_nanos();
    let after = db.stats();
    assert_eq!(actual, expected);
    let mut ranges = [0; 2];
    for (i, pct) in [1, 10].into_iter().enumerate() {
        let start = Instant::now();
        let found = query(&db, table, Some(ix), &[domain / 2], domain * pct / 100)?;
        ranges[i] = start.elapsed().as_nanos();
        assert_eq!(found[0].0, n * pct as usize / 100);
    }
    let indexed = edits(&mut db, table, &ids)?;
    let end = db.validate_index(ix)?;
    db.close()?;
    print!(
        "{n},{kind},{frames},{round},{heap_open},{build},{reopen},{heap_lookup},{lookup},{},{},{},{},{}",
        ranges[0],
        ranges[1],
        after.hits - stats.hits,
        after.misses - stats.misses,
        after.reads - stats.reads
    );
    for m in heap_edits.into_iter().chain(indexed) {
        print!(",{m}");
    }
    println!(
        ",{},{},{},{},{},{extra},{},{},{},{}",
        before.height,
        before.internal,
        before.leaves,
        before.used_bytes,
        before.capacity_bytes,
        before.splits,
        end.splits,
        end.merges,
        end.redistributions
    );
    std::io::stdout().flush()?;
    Ok(())
}
fn main() -> Result<()> {
    println!(
        "rows,distribution,frames,round,heap_open_ns,build_ns,index_open_ns,heap_point_ns,index_point_ns,range1_ns,range10_ns,hits,misses,reads,heap_insert_ns,heap_update_ns,heap_delete_ns,index_insert_ns,index_update_ns,index_delete_ns,height,internal,leaves,used,capacity,extra_bytes,build_splits,edit_splits,merges,redistributions"
    );
    run(1000, "sequential", 8, 0)?;
    if std::env::args_os().any(|arg| arg == "--million") {
        for round in 1..=3 {
            run(1_000_000, "sequential", 8, round)?;
        }
        return Ok(());
    }
    for n in [1000, 10000, 100000] {
        for kind in ["sequential", "random", "duplicates"] {
            for round in 1..=3 {
                let mut modes = [1, 8, 32, 128];
                modes.rotate_left(round - 1);
                for frames in modes {
                    run(n, kind, frames, round)?;
                }
            }
        }
    }
    Ok(())
}

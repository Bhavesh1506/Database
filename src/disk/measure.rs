//! Opt in with STRATA_MEASURE=1 and cargo test --release --lib transaction_measurements -- --nocapture
use super::*;
use crate::{Database, common::Temp};
use std::time::Instant;

#[test]
fn transaction_measurements() {
    let full = std::env::var("STRATA_MEASURE").as_deref() == Ok("1");
    println!(
        "frames,indexed,mode,n,round,total_ns,commit_ns,wal_bytes,peak_images_bytes,hits,misses,reads,writes"
    );
    for frames in [1, 32] {
        for indexed in [false, true] {
            for n in [0usize, 1, 10, 100, 1000] {
                if !full && n > 1 {
                    continue;
                }
                let sql = (0..n.max(1))
                    .map(|i| format!("insert into t values({i})"))
                    .collect::<Vec<_>>();
                for round in 0..=if full { 5 } else { 0 } {
                    let t = Temp::new();
                    let mut db = Database::create(&t.0, frames).unwrap();
                    db.execute_sql("create table t(k int)").unwrap();
                    if indexed {
                        db.execute_sql("create unique index ix on t(k)").unwrap();
                    }
                    let before = db.stats();
                    let start = Instant::now();
                    if n > 0 {
                        db.begin().unwrap();
                    }
                    for q in &sql {
                        db.execute_sql(q).unwrap();
                    }
                    let commit = Instant::now();
                    if n > 0 {
                        db.commit().unwrap();
                    }
                    let done = Instant::now();
                    let elapsed = (done - start).as_nanos();
                    let latency = if n == 0 {
                        0
                    } else {
                        (done - commit).as_nanos()
                    };
                    let after = db.stats();
                    let bytes = db.last_wal_bytes();
                    let peak = db.peak_staged_bytes();
                    let mode = if n == 0 { "auto" } else { "batch" };
                    println!(
                        "{frames},{indexed},{mode},{},{round},{elapsed},{latency},{bytes},{peak},{},{},{},{}",
                        sql.len(),
                        after.hits - before.hits,
                        after.misses - before.misses,
                        after.reads - before.reads,
                        after.writes - before.writes
                    );
                    assert_eq!(
                        db.scan(db.table_named("t").unwrap().id)
                            .unwrap()
                            .collect::<Result<Vec<_>>>()
                            .unwrap()
                            .len(),
                        sql.len()
                    );
                    if indexed {
                        db.verify_index(db.index_named("ix").unwrap().id).unwrap();
                    }
                    // Leave a committed WAL for a second batch of the same size. Time open including validation.
                    db.begin().unwrap();
                    for i in sql.len()..2 * sql.len() {
                        db.execute_sql(&format!("insert into t values({i})"))
                            .unwrap();
                    }
                    wal::arm("durable", false);
                    assert!(matches!(
                        db.commit(),
                        Err(Error::CommitFailed {
                            outcome: "committed, checkpoint incomplete",
                            ..
                        })
                    ));
                    drop(db);
                    let size = std::fs::metadata(t.0.with_added_extension("wal"))
                        .unwrap()
                        .len();
                    let start = Instant::now();
                    let db = Database::open(&t.0, frames).unwrap();
                    let duration = start.elapsed().as_nanos();
                    let s = db.stats();
                    println!(
                        "{frames},{indexed},recover_{mode},{},{round},{duration},0,{size},0,{},{},{},{}",
                        sql.len(),
                        s.hits,
                        s.misses,
                        s.reads,
                        s.writes
                    );
                    assert_eq!(
                        db.scan(db.table_named("t").unwrap().id)
                            .unwrap()
                            .collect::<Result<Vec<_>>>()
                            .unwrap()
                            .len(),
                        2 * sql.len()
                    );
                }
            }
        }
    }
}

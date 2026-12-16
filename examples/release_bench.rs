//! Reproducible end-to-end statement and file-size measurements.
#[path = "../tests/common/mod.rs"]
mod common;
use std::time::Instant;
use stratadb::{
    CacheStats, Database,
    Value::Int,
    sql::{Session, SqlResult},
};
fn report(
    db: &Database,
    n: usize,
    case: &str,
    round: usize,
    start: Instant,
    before: CacheStats,
    rows: usize,
) {
    let ns = start.elapsed().as_nanos();
    let s = db.stats();
    let write = matches!(
        case,
        "insert" | "update" | "delete" | "build_id" | "build_r" | "build_key"
    );
    println!(
        "{n},{case},{round},{ns},{rows},{},{},{},{},{},{},{},{}",
        s.hits - before.hits,
        s.misses - before.misses,
        s.reads - before.reads,
        s.writes - before.writes,
        (u64::from(db.page_count()) + 1) * 4096,
        if write { db.last_wal_bytes() } else { 0 },
        db.resident_page_bytes(),
        if write { db.peak_staged_bytes() } else { 0 }
    );
}
fn run(n: usize) -> SqlResult<()> {
    let tmp = common::Temp::new();
    let mut db = Database::create(&tmp.0, 128)?;
    db.execute_sql("create table a(id int,r int,k int)")?;
    db.execute_sql("create table b(k int)")?;
    let keys = (0..32)
        .map(|i| format!("({i})"))
        .collect::<Vec<_>>()
        .join(",");
    db.execute_sql(&format!("insert into b values{keys}"))?;
    // One 500-row SQL statement at a time, 10k rows per synchronized commit.
    for (round, base) in (0..n).step_by(10000).enumerate() {
        let end = (base + 10000).min(n);
        let mut statements = vec![];
        for first in (base..end).step_by(500) {
            let values = (first..first + 500)
                .map(|i| format!("({i},{},{})", (i * 7919) % n, i % 32))
                .collect::<Vec<_>>()
                .join(",");
            statements.push(format!("insert into a values{values}"));
        }
        let before = db.stats();
        let start = Instant::now();
        db.begin()?;
        for q in statements {
            assert_eq!(db.execute_sql(&q)?.affected, Some(500));
        }
        db.commit()?;
        report(&db, n, "insert", round, start, before, end - base);
    }
    if n <= 100000 {
        for (name, col) in [("build_id", "id"), ("build_r", "r"), ("build_key", "k")] {
            let before = db.stats();
            let start = Instant::now();
            db.execute_sql(&format!("create index {name} on a({col})"))?;
            report(&db, n, name, 0, start, before, n);
        }
    }
    db.close()?;
    let mut db = Database::open(&tmp.0, 128)?;
    assert_eq!(
        std::fs::metadata(&tmp.0)
            .map_err(stratadb::Error::from)?
            .len(),
        (db.page_count() as u64 + 1) * 4096
    );
    let mut cases = vec![
        (
            "heap_point",
            format!("select id from a where id={}", n / 2),
            true,
            1,
        ),
        (
            "heap_range",
            format!("select id from a where id<{}", n / 100),
            true,
            n / 100,
        ),
    ];
    if n <= 100000 {
        cases.extend([
            (
                "point",
                format!("select id from a where id={}", n / 2),
                false,
                1,
            ),
            (
                "ordered_range",
                format!("select id from a where id<{}", n / 100),
                false,
                n / 100,
            ),
            (
                "scattered_range",
                format!("select id from a where r<{}", n / 100),
                false,
                n / 100,
            ),
            (
                "wide",
                format!("select id from a where id<{}", n * 9 / 10),
                false,
                n * 9 / 10,
            ),
            (
                "wide_heap",
                format!("select id from a where id<{}", n * 9 / 10),
                true,
                n * 9 / 10,
            ),
            (
                "duplicate",
                "select id from a where k=0".into(),
                false,
                n.div_ceil(32),
            ),
            (
                "group",
                "select k,sum(id),count(*) from a group by k".into(),
                false,
                32,
            ),
            (
                "sort",
                "select id from a order by r,id limit 25 offset 10".into(),
                false,
                25,
            ),
            (
                "full_sort",
                "select id from a order by r,id limit 25 offset 10".into(),
                false,
                25,
            ),
            (
                "join",
                "select a.id from a join b on a.k=b.k".into(),
                false,
                n,
            ),
            (
                "nested",
                "select a.id from a join b on a.k=b.k".into(),
                false,
                n,
            ),
        ]);
    }
    for round in 0..=3 {
        for (name, q, heap, expected) in &cases {
            let stats = db.stats();
            let start = Instant::now();
            let out = Session::new(&mut db)
                .force_heap(*heap)
                .force_nested(*name == "nested")
                .force_full_sort(*name == "full_sort")
                .execute(q)?;
            report(&db, n, name, round, start, stats, out.rows.len());
            assert_eq!(out.rows.len(), *expected);
            if name == &"point" {
                assert_eq!(out.rows[0][0], Int((n / 2) as i64));
            }
        }
    }
    if n <= 100000 {
        for round in 0..=3 {
            for (name, q) in [
                ("update", format!("update a set k=100 where id={round}")),
                ("delete", format!("delete from a where id={round}")),
            ] {
                let stats = db.stats();
                let start = Instant::now();
                assert_eq!(db.execute_sql(&q)?.affected, Some(1));
                report(&db, n, name, round, start, stats, 1);
            }
        }
    }
    db.close()?;
    for round in 0..=3 {
        let start = Instant::now();
        let db = Database::open(&tmp.0, 128)?;
        report(&db, n, "open", round, start, CacheStats::default(), n);
    }
    Ok(())
}
fn main() -> SqlResult<()> {
    println!(
        "n,case,round,ns,rows,hits,misses,reads,writes,file_bytes,wal_bytes,frame_bytes,staged_bytes"
    );
    for n in [1000usize, 10000, 100000, 1000000] {
        if std::env::args()
            .nth(1)
            .is_none_or(|arg| arg == n.to_string())
        {
            run(n)?;
        }
    }
    Ok(())
}

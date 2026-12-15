//! Fixed work per client. Print CSV after each timed run.
#[path = "../tests/common/mod.rs"]
mod common;
use std::{
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};
use stratadb::{Database, SharedDatabase, Value::Int, sql::SqlResult};
const N: usize = 10;
const POINT: &str = "select v from a where id=128";
const SCAN: &str = "select sum(v) from a";
const WRITE: &str = "update a set v=v+1 where id=1";
const FRAMES: usize = 16;

fn prepare() -> SqlResult<common::Temp> {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, FRAMES)?;
    db.begin()?;
    db.execute_sql("create table a(id int,v int)")?;
    let values = (0..256)
        .map(|i| format!("({i},1)"))
        .collect::<Vec<_>>()
        .join(",");
    db.execute_sql(&format!("insert into a values{values}"))?;
    db.execute_sql("create unique index ix on a(id)")?;
    db.commit()?;
    for (query, path) in [(POINT, "IndexLookup"), (SCAN, "HeapScan")] {
        assert!(format!("{:?}", db.execute_sql(&format!("explain {query}"))?.rows).contains(path));
    }
    db.close()?;
    Ok(t)
}
#[derive(Default)]
struct Samples {
    latency: Vec<u128>,
    wait: Vec<u128>,
    contended: usize,
    bytes: usize,
}
impl Samples {
    fn merge(&mut self, s: Self) {
        self.latency.extend(s.latency);
        self.wait.extend(s.wait);
        self.contended += s.contended;
        self.bytes += s.bytes;
    }
    fn report(mut self, label: &str, d: Duration, batch: usize) {
        if self.latency.is_empty() {
            return;
        }
        self.latency.sort_unstable();
        self.wait.sort_unstable();
        let n = self.latency.len();
        let quant = |v: &[u128], q: usize| v[(n * q).div_ceil(100) - 1];
        println!(
            "{label},{n},{},{:.2},{},{},{},{},{},{}",
            d.as_nanos(),
            (n * batch) as f64 / d.as_secs_f64(),
            quant(&self.latency, 50),
            quant(&self.latency, 95),
            quant(&self.wait, 50),
            quant(&self.wait, 95),
            self.contended,
            self.bytes
        );
    }
}
fn serialized(sql: &str, batch: usize, round: usize) -> SqlResult<()> {
    let t = prepare()?;
    let mut db = Database::open(&t.0, FRAMES)?;
    let mut data = Samples::default();
    let all = Instant::now();
    for _ in 0..N {
        let start = Instant::now();
        db.begin()?;
        for _ in 0..batch {
            assert_eq!(db.execute_sql(sql)?.rows.len(), 1);
        }
        data.bytes = data.bytes.max(db.resident_page_bytes());
        db.commit()?;
        data.latency.push(start.elapsed().as_nanos());
        data.wait.push(0);
    }
    let elapsed = all.elapsed();
    let label = if sql == POINT { "point" } else { "scan" };
    data.report(
        &format!("single,{label},1,{batch},{round},reader"),
        elapsed,
        batch,
    );
    Ok(())
}
fn run(case: &'static str, n: usize, batch: usize, round: usize) -> SqlResult<()> {
    let t = prepare()?;
    let db = SharedDatabase::open(&t.0, FRAMES)?;
    let mixed = case == "mixed";
    let workers = n + usize::from(mixed);
    let gate = Arc::new(Barrier::new(workers + 1));
    let mut jobs = Vec::new();
    for i in 0..workers {
        let owner = db.clone();
        let gate = gate.clone();
        let writer = i == n;
        jobs.push(thread::spawn(move || -> SqlResult<_> {
            let mut s = owner.session()?;
            s.set_timeout(Duration::from_secs(30));
            let mut data = Samples::default();
            gate.wait();
            for _ in 0..N {
                let start = Instant::now();
                if writer {
                    s.begin()?;
                } else {
                    s.begin_read_only()?;
                }
                data.wait.push(s.last_lock_wait().as_nanos());
                data.contended += usize::from(s.last_contended());
                for _ in 0..batch {
                    if writer {
                        assert_eq!(s.execute(WRITE)?.affected, Some(1));
                    } else {
                        let q = if case == "scan" { SCAN } else { POINT };
                        assert_eq!(s.execute(q)?.rows.len(), 1);
                    }
                }
                data.bytes = data.bytes.max(s.resident_page_bytes());
                s.commit()?;
                data.latency.push(start.elapsed().as_nanos());
            }
            Ok((writer, data, Instant::now()))
        }));
    }
    let start = Instant::now();
    gate.wait();
    let mut readers = Samples::default();
    let mut writes = Samples::default();
    let mut end = start;
    for job in jobs {
        let (writer, data, finish) = job.join().unwrap()?;
        end = end.max(finish);
        if writer {
            writes.merge(data);
        } else {
            readers.merge(data);
        }
    }
    let label = format!("shared,{case},{n},{batch},{round}");
    readers.report(&format!("{label},reader"), end - start, batch);
    writes.report(&format!("{label},writer"), end - start, batch);
    let expected = 256 + if mixed { (N * batch) as i64 } else { 0 };
    assert_eq!(db.session()?.execute(SCAN)?.rows, [vec![Int(expected)]]);
    Ok(())
}
fn main() -> SqlResult<()> {
    println!(
        "api,case,readers,batch,round,role,transactions,elapsed_ns,ops_s,p50_ns,p95_ns,wait50_ns,wait95_ns,contended,sum_peak_page_bytes"
    );
    for round in 0..=3 {
        for batch in [1, 8] {
            for q in [POINT, SCAN] {
                serialized(q, batch, round)?;
            }
            for n in [1, 2, 4, 8] {
                for case in ["point", "scan", "mixed"] {
                    run(case, n, batch, round)?;
                }
            }
        }
    }
    Ok(())
}

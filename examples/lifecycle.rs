#[path = "../tests/common/mod.rs"]
mod common;
use stratadb::{SharedDatabase, profile, sql::SqlResult};
fn dump(case: &str, round: usize) {
    for (step, (calls, ns)) in profile::take() {
        println!("{case},{round},{step},{calls},{ns}");
    }
}
fn main() -> SqlResult<()> {
    let fresh = std::env::args().any(|a| a == "--fresh");
    println!("case,round,stage,calls,ns");
    let t = common::Temp::new();
    let owner = SharedDatabase::create(&t.0, 16)?;
    let mut s = owner.session()?;
    s.begin()?;
    s.execute("create table a(id int,v int)")?;
    s.execute("create table b(k int)")?;
    for (table, n) in [("a", 256), ("b", 32)] {
        let rows = (0..n)
            .map(|i| {
                if table == "a" {
                    format!("({i},{})", i % 32)
                } else {
                    format!("({i})")
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        s.execute(&format!("insert into {table} values{rows}"))?;
    }
    s.execute("create unique index ix on a(id)")?;
    s.commit()?;
    profile::take();
    for round in 0..=3 {
        let mut r = owner.session()?;
        for _ in 0..20 {
            if fresh {
                r = owner.session()?;
            }
            r.begin_read_only()?;
            assert_eq!(r.execute("select v from a where id=128")?.rows.len(), 1);
            r.commit()?;
        }
        dump("point", round);
        s.begin()?;
        for (label, q) in [
            ("join", "select a.id from a join b on a.v=b.k"),
            ("sort", "select id from a order by v,id limit 10"),
            ("group", "select v,sum(id) from a group by v"),
        ] {
            profile::take();
            for _ in 0..5 {
                std::hint::black_box(s.execute(q)?);
            }
            dump(label, round);
        }
        for _ in 0..10 {
            s.execute("update a set v=v+1 where id=1")?;
        }
        s.commit()?;
        dump("write", round);
    }
    Ok(())
}

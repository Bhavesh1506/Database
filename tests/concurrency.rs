mod common;
#[test]
fn cached_reader_checks_generation_and_discards_stale_metadata() {
    let (_t, owner) = setup();
    let mut r = owner.session().unwrap();
    let mut w = owner.session().unwrap();
    let q = "select v from a where id=1";
    assert_eq!(r.execute(q).unwrap().rows, [vec![Int(50)]]);
    r.begin_read_only().unwrap();
    assert_eq!(r.reader_reuses(), 1);
    r.commit().unwrap();
    w.begin().unwrap();
    w.execute("delete from a").unwrap();
    assert!(w.execute("insert into a values(1,3),(1,4)").is_err());
    w.rollback().unwrap();
    assert_eq!(r.execute(q).unwrap().rows, [vec![Int(50)]]);
    assert_eq!(r.reader_reuses(), 2);
    w.begin().unwrap();
    w.execute("drop index ix").unwrap();
    w.execute("create table b(k int)").unwrap();
    w.execute("update a set v=73 where id=1").unwrap();
    w.execute("create index other on a(v)").unwrap();
    w.commit().unwrap();
    assert_eq!(r.execute(q).unwrap().rows, [vec![Int(73)]]);
    assert_eq!(r.reader_reuses(), 2);
    assert!(r.execute("select * from b").unwrap().rows.is_empty());
    assert!(
        format!(
            "{:?}",
            r.execute("explain select id from a where v=73").unwrap()
        )
        .contains("IndexLookup")
    );
    r.begin_read_only().unwrap();
    r.rollback().unwrap();
    let n = r.reader_reuses();
    r.execute(q).unwrap();
    assert_eq!(r.reader_reuses(), n);
    drop(r);
    let mut new = owner.session().unwrap();
    new.execute(q).unwrap();
    assert_eq!(new.reader_reuses(), 0);
}
use common::Temp;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use stratadb::{Database, Error, SharedDatabase, Value::Int, sql::SqlError};
const LIMIT: Duration = Duration::from_secs(15);
#[test]
fn seeded_transfers_match_model_and_readers_never_see_half() {
    let (_t, db) = setup();
    let (done, rx) = mpsc::channel();
    let mut jobs = Vec::new();
    let mut model = [50i64, 50];
    for worker in 0..6 {
        let mut seed = 9001u32 + worker;
        let mut ops = Vec::new();
        for _ in 0..16 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let delta = i64::from(seed % 9) - 4;
            let commit = seed & 64 != 0;
            if worker < 4 && commit {
                model[0] += delta;
                model[1] -= delta;
            }
            ops.push((delta, commit));
        }
        let owner = db.clone();
        let done = done.clone();
        jobs.push(thread::spawn(move || {
            let mut s = owner.session().unwrap();
            s.set_timeout(LIMIT);
            for (delta, commit) in ops {
                if worker >= 4 {
                    s.begin_read_only().unwrap();
                    let rows = s
                        .execute("select v from a where id>=1 order by id")
                        .unwrap()
                        .rows;
                    let (Int(a), Int(b)) = (&rows[0][0], &rows[1][0]) else {
                        panic!()
                    };
                    assert_eq!(a + b, 100);
                    s.commit().unwrap();
                } else {
                    s.begin().unwrap();
                    let Int(value) = s.execute("select v from a where id=1").unwrap().rows[0][0]
                    else {
                        panic!()
                    };
                    s.execute(&format!("update a set v={} where id=1", value + delta))
                        .unwrap();
                    s.execute(&format!("update a set v=v-({delta}) where id=2"))
                        .unwrap();
                    if commit {
                        s.commit().unwrap();
                    } else {
                        s.rollback().unwrap();
                    }
                }
            }
            done.send(()).unwrap();
        }));
    }
    drop(done);
    for _ in &jobs {
        rx.recv_timeout(LIMIT).unwrap();
    }
    for job in jobs {
        job.join().unwrap();
    }
    assert_eq!(
        db.session()
            .unwrap()
            .execute("select v from a order by id")
            .unwrap()
            .rows,
        model.map(|v| vec![Int(v)])
    );
}
#[test]
fn single_session_read_only_enforced_at_row_boundary() {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    db.execute_sql("create table a(v int)").unwrap();
    let id = db.table_named("a").unwrap().id;
    db.execute_sql("begin transaction read only").unwrap();
    assert!(db.insert(id, &[Int(2)]).is_err());
    assert!(db.execute_sql("delete from a").is_err());
    db.commit().unwrap();
    db.insert(id, &[Int(1)]).unwrap();
}
fn setup() -> (Temp, SharedDatabase) {
    let t = Temp::new();
    let db = SharedDatabase::create(&t.0, 1).unwrap();
    let mut s = db.session().unwrap();
    for q in [
        "begin",
        "create table a(id int, v int)",
        "create unique index ix on a(id)",
        "insert into a values(1,50),(2,50)",
        "commit",
    ] {
        s.execute(q).unwrap();
    }
    (t, db)
}
fn wait_for(condition: impl Fn() -> bool) {
    let end = Instant::now() + LIMIT;
    while !condition() {
        assert!(Instant::now() < end, "deadline");
        thread::yield_now();
    }
}
#[test]
fn repeatable_index_reads_fifo_and_catalog_refresh() {
    let (_t, db) = setup();
    let mut first = db.session().unwrap();
    let mut second = db.session().unwrap();
    assert_ne!(first.id(), second.id());
    first.execute("begin read only").unwrap();
    second.begin_read_only().unwrap();
    assert!(first.execute("begin").is_err());
    for sql in ["drop index ix", "update a set v=0", "create table b(k int)"] {
        assert!(first.execute(sql).is_err());
    }
    let query = "select id,v from a where id>=1 order by id";
    let original = first.execute(query).unwrap().rows;
    let (tx, rx) = mpsc::channel();
    let writer = db.clone();
    let job = thread::spawn(move || {
        let mut s = writer.session().unwrap();
        s.set_timeout(LIMIT);
        s.begin().unwrap();
        s.execute("update a set id=4 where id=1").unwrap();
        s.execute("insert into a values(3,0)").unwrap();
        s.execute("create table b(k int)").unwrap();
        assert_eq!(
            s.execute("select v from a where id=4").unwrap().rows,
            [vec![Int(50)]]
        );
        s.commit().unwrap();
        tx.send(()).unwrap();
    });
    wait_for(|| db.locks().unwrap().waiting_writers == 1);
    let mut late = db.session().unwrap();
    late.set_timeout(Duration::from_millis(20));
    assert!(matches!(
        late.execute(query),
        Err(SqlError::Storage(Error::LockTimeout))
    ));
    assert_eq!(db.locks().unwrap().waiting_readers, 0);
    assert_eq!(second.execute(query).unwrap().rows, original);
    second.rollback().unwrap();
    assert_eq!(first.execute(query).unwrap().rows, original);
    assert!(rx.try_recv().is_err());
    first.commit().unwrap();
    rx.recv_timeout(LIMIT).unwrap();
    job.join().unwrap();
    assert_eq!(
        first.execute(query).unwrap().rows,
        [
            vec![Int(2), Int(50)],
            vec![Int(3), Int(0)],
            vec![Int(4), Int(50)]
        ]
    );
    assert!(second.execute("select * from b").unwrap().rows.is_empty());
}
#[test]
fn exclusive_abandonment_and_timeout() {
    let (_t, db) = setup();
    let mut a = db.session().unwrap();
    let mut b = db.session().unwrap();
    b.set_timeout(Duration::ZERO);
    a.execute("begin transaction").unwrap();
    a.execute("update a set v=0").unwrap();
    assert!(b.commit().is_err());
    assert!(b.rollback().is_err());
    for sql in ["select * from a", "begin", "delete from a"] {
        assert!(matches!(
            b.execute(sql),
            Err(SqlError::Storage(Error::LockTimeout))
        ));
    }
    drop(a);
    assert_eq!(
        b.execute("select sum(v) from a").unwrap().rows,
        [vec![Int(100)]]
    );
    let copy = db.clone();
    let result = thread::spawn(move || {
        let mut s = copy.session().unwrap();
        s.begin().unwrap();
        s.execute("delete from a").unwrap();
        panic!("abandon staged edits");
    })
    .join();
    assert!(result.is_err());
    assert_eq!(
        b.execute("select sum(v) from a").unwrap().rows,
        [vec![Int(100)]]
    );
}
#[test]
fn independent_file_ownership() {
    let (t, db) = setup();
    drop(db);
    let alias = t.0.with_file_name("alias.strata");
    std::fs::hard_link(&t.0, &alias).unwrap();
    let db = SharedDatabase::open(&t.0, 1).unwrap();
    assert!(Database::open(&t.0, 1).is_err());
    assert!(SharedDatabase::open(&t.0, 1).is_err());
    assert!(stratadb::DiskManager::open(&t.0).is_err());
    assert!(Database::open(&alias, 1).is_err());
    let s = db.session().unwrap();
    drop(db);
    assert!(Database::open(&t.0, 1).is_err());
    drop(s);
    std::fs::remove_file(alias).unwrap();
    Database::open(&t.0, 1).unwrap();
}

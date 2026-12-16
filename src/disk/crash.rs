use super::*;

// Unix children can inherit another test's locked file. Returning from
// spawn does not prove all inherited file references have been released.
// Wait for exit before unrelated tests probe locks in the parent. The
// child runs an independent test binary and still probes live owners.
#[cfg(unix)]
pub(super) static SPAWN: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[test]
fn migrate_legacy_copy_and_exclude_second_writer() {
    let t = Temp::new();
    let new = Temp::new();
    drop(setup(&t.0));
    let mut bytes = fs::read(&t.0).unwrap();
    let count = (bytes.len() / PAGE_SIZE - 1) as u32;
    bytes[..PAGE_SIZE].copy_from_slice(&metadata(count, FileKind::Relational));
    fs::write(&t.0, &bytes).unwrap();
    assert!(matches!(
        Database::open(&t.0, 1),
        Err(Error::UnsupportedVersion(1))
    ));
    let db = Database::upgrade_v1(&t.0, &new.0, 1).unwrap();
    assert_eq!(fs::read(&t.0).unwrap(), bytes);
    assert!(Database::open(&new.0, 1).is_err());
    drop(db);
    verify(&new.0, false);
}
use crate::{Database, SharedDatabase, Value::Int, common::Temp};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
const LIMIT: Duration = Duration::from_secs(15);
use std::{fs, process::Command};
fn workload(db: &mut Database) {
    db.begin().unwrap();
    db.execute_sql("update accounts set balance=balance-10 where id=1")
        .unwrap();
    db.execute_sql("update accounts set balance=balance+10 where id=2")
        .unwrap();
    db.execute_sql("create table audit(k int)").unwrap();
    db.execute_sql("insert into audit values(42)").unwrap();
    let values = (3..303)
        .map(|i| format!("({i},0)"))
        .collect::<Vec<_>>()
        .join(",");
    db.execute_sql(&format!("insert into accounts values{values}"))
        .unwrap();
}
fn setup(path: &Path) -> Database {
    let mut db = Database::create(path, 1).unwrap();
    db.begin().unwrap();
    for q in [
        "create table accounts(id int,balance int)",
        "insert into accounts values (1,50),(2,50)",
        "create unique index ids on accounts(id)",
    ] {
        db.execute_sql(q).unwrap();
    }
    db.commit().unwrap();
    db
}
fn verify(path: &Path, committed: bool) {
    let mut db = Database::open(path, 1).unwrap();
    let ix = db.index_named("ids").unwrap().id;
    db.verify_index(ix).unwrap();
    assert_eq!(db.validate_index(ix).unwrap().height > 1, committed);
    assert_eq!(db.table_named("audit").is_some(), committed);
    if committed {
        assert_eq!(
            db.execute_sql("select k from audit").unwrap().rows,
            [vec![Int(42)]]
        );
    }
    let totals = db
        .execute_sql("select count(*),sum(balance) from accounts")
        .unwrap();
    assert_eq!(
        totals.rows,
        [vec![Int(if committed { 302 } else { 2 }), Int(100)]]
    );
    assert_eq!(
        db.execute_sql("select balance from accounts where id<=2 order by id")
            .unwrap()
            .rows,
        if committed {
            [vec![Int(40)], vec![Int(60)]]
        } else {
            [vec![Int(50)], vec![Int(50)]]
        }
    );
}
const BEFORE: &[&str] = &["create", "header", "image", "commit", "wal_sync", "rename"];
const AFTER: &[&str] = &[
    "published",
    "durable",
    "resize",
    "page",
    "index",
    "catalog",
    "metadata",
    "db_sync",
    "checkpoint",
    "removed",
];
#[test]
fn child() {
    let Some(path) = std::env::var_os("STRATA_CHILD_PATH") else {
        return;
    };
    let point = std::env::var("STRATA_POINT").unwrap();
    if point == "compete" {
        assert!(Database::open(&path, 1).is_err());
        assert!(SharedDatabase::open(&path, 1).is_err());
        std::process::exit(75);
    }
    if let Some(fault) = point.strip_prefix("shared-") {
        if fault == "replay" {
            wal::arm(fault, true);
        }
        let db = SharedDatabase::open(path, 1).unwrap();
        assert_ne!(fault, "replay");
        let mut s = db.session().unwrap();
        s.begin().unwrap();
        s.execute("update accounts set balance=balance+1 where id=1")
            .unwrap();
        wal::arm(fault, true);
        s.commit().unwrap();
        if fault == "ack" {
            std::process::exit(75);
        }
        panic!("missed shared fault {point}");
    }
    if point == "replay" {
        wal::arm(&point, true);
        let _db = Database::open(path, 1).unwrap();
        panic!("missed replay");
    }
    let mut db = Database::open(path, 1).unwrap();
    workload(&mut db);
    wal::arm(&point, true);
    db.commit().unwrap();
    if point == "ack" {
        std::process::exit(75);
    }
    panic!("missed fault {point}");
}
fn terminate(path: &Path, point: &str) {
    #[cfg(unix)]
    let _child_lifetime = SPAWN.write().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "disk::crash::child"])
        .env("STRATA_CHILD_PATH", path)
        .env("STRATA_POINT", point)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + LIMIT;
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("child timeout at {point}");
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(status.code(), Some(75), "{point}");
}
#[test]
fn process_ownership_and_recovery_before_sessions() {
    for fault in ["wal_sync", "durable", "page", "checkpoint", "ack"] {
        let t = Temp::new();
        drop(setup(&t.0));
        let db = SharedDatabase::open(&t.0, 1).unwrap();
        terminate(&t.0, "compete");
        drop(db);
        terminate(&t.0, &format!("shared-{fault}"));
        if fault == "durable" {
            terminate(&t.0, "shared-replay");
        }
        let db = SharedDatabase::open(&t.0, 1).unwrap();
        let mut s = db.session().unwrap();
        assert_eq!(
            s.execute("select balance from accounts where id=1")
                .unwrap()
                .rows,
            [vec![Int(if fault == "wal_sync" { 50 } else { 51 })]]
        );
    }
}
#[test]
fn failed_publication_fences_queued_readers() {
    for point in ["wal_sync", "published", "page", "db_sync", "checkpoint"] {
        let t = Temp::new();
        drop(setup(&t.0));
        let db = SharedDatabase::open(&t.0, 1).unwrap();
        let mut writer = db.session().unwrap();
        let mut cached = db.session().unwrap();
        cached.execute("select balance from accounts").unwrap();
        cached.execute("select balance from accounts").unwrap();
        assert_eq!(cached.reader_reuses(), 1);
        writer.begin().unwrap();
        writer
            .execute("update accounts set balance=17 where id=1")
            .unwrap();
        let owner = db.clone();
        let (tx, rx) = mpsc::channel();
        let job = thread::spawn(move || {
            let mut reader = owner.session().unwrap();
            reader.set_timeout(LIMIT);
            tx.send(reader.begin_read_only()).unwrap();
        });
        let end = Instant::now() + LIMIT;
        while db.locks().unwrap().waiting_readers == 0 {
            assert!(Instant::now() < end);
            thread::yield_now();
        }
        wal::arm(point, false);
        assert!(matches!(writer.commit(), Err(Error::CommitFailed { .. })));
        assert!(matches!(
            rx.recv_timeout(LIMIT).unwrap(),
            Err(Error::RecoveryRequired(_))
        ));
        job.join().unwrap();
        assert!(db.locks().unwrap().blocked);
        assert!(db.session().is_err());
        assert!(writer.begin().is_err());
        assert!(matches!(
            cached.begin_read_only(),
            Err(Error::RecoveryRequired(_))
        ));
        drop(cached);
        drop(writer);
        drop(db);
        let db = SharedDatabase::open(&t.0, 1).unwrap();
        assert_eq!(
            db.session()
                .unwrap()
                .execute("select balance from accounts where id=1")
                .unwrap()
                .rows,
            [vec![Int(if point == "wal_sync" { 50 } else { 17 })]]
        );
    }
}
#[test]
fn process_exits() {
    for &point in BEFORE.iter().chain(AFTER).chain(&["ack"]) {
        let t = Temp::new();
        drop(setup(&t.0));
        terminate(&t.0, point);
        if point == "durable" {
            terminate(&t.0, "replay");
            terminate(&t.0, "replay");
        }
        verify(&t.0, !BEFORE.contains(&point));
        verify(&t.0, !BEFORE.contains(&point));
    }
}
#[test]
fn storage_errors() {
    for &point in BEFORE.iter().chain(AFTER) {
        let t = Temp::new();
        let mut db = setup(&t.0);
        workload(&mut db);
        wal::arm(point, false);
        assert!(db.commit().is_err(), "{point}");
        assert!(db.begin().is_err());
        assert!(db.execute_sql("select * from accounts").is_err());
        drop(db);
        if point == "durable" {
            wal::arm("replay", false);
            assert!(Database::open(&t.0, 1).is_err());
        }
        verify(&t.0, !BEFORE.contains(&point));
    }
}
#[test]
fn reject_damaged_foreign_and_stale_logs() {
    let t = Temp::new();
    let other = Temp::new();
    drop(setup(&t.0));
    drop(setup(&other.0));
    terminate(&t.0, "durable");
    let path = t.0.with_added_extension("wal");
    let bytes = fs::read(&path).unwrap();
    let old = fs::read(&t.0).unwrap();
    let foreign = other.0.with_added_extension("wal");
    fs::write(&foreign, &bytes).unwrap();
    assert!(Database::open(&other.0, 1).is_err());
    assert_eq!(fs::read(&foreign).unwrap(), bytes);
    fs::remove_file(foreign).unwrap();
    for n in [0, 1, 23, 64, 4110, bytes.len() - 1] {
        fs::write(&path, &bytes[..n]).unwrap();
        assert!(Database::open(&t.0, 1).is_err());
        assert_eq!(fs::read(&path).unwrap(), &bytes[..n]);
    }
    for i in [0, 8, 12, 24, 44, 65, 81, 5030, bytes.len() - 1] {
        let mut bad = bytes.clone();
        bad[i] ^= 1;
        fs::write(&path, &bad).unwrap();
        assert!(Database::open(&t.0, 1).is_err());
        assert_eq!(fs::read(&path).unwrap(), bad);
    }
    assert_eq!(fs::read(&t.0).unwrap(), old);
    fs::write(&path, &bytes).unwrap();
    verify(&t.0, true);
    fs::write(&path, &bytes).unwrap();
    verify(&t.0, true);
    let mut db = Database::open(&t.0, 1).unwrap();
    db.execute_sql("insert into audit values(3)").unwrap();
    drop(db);
    fs::write(&path, &bytes).unwrap();
    assert!(Database::open(&t.0, 1).is_err());
    fs::remove_file(path).unwrap();
}

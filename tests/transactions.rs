mod common;
#[test]
fn relocation_and_tree_changes_undo() {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    for q in [
        "create table a(k int,v text)",
        "create unique index ix on a(k)",
        "insert into a values (1,'x'),(2,'y')",
    ] {
        db.execute_sql(q).unwrap();
    }
    let table = db.table_named("a").unwrap().id;
    let ix = db.index_named("ix").unwrap().id;
    let first = db.scan(table).unwrap().next().unwrap().unwrap().0;
    db.begin().unwrap();
    let values = (3..500)
        .map(|i| format!("({i},'abc')"))
        .collect::<Vec<_>>()
        .join(",");
    db.execute_sql(&format!("insert into a values{values}"))
        .unwrap();
    db.commit().unwrap();
    let count = db.page_count();
    assert!(db.validate_index(ix).unwrap().height > 1);
    db.begin().unwrap();
    db.execute_sql(&format!("update a set v='{}' where k=1", "w".repeat(3500)))
        .unwrap();
    assert!(db.get(table, first).unwrap().is_none());
    db.verify_index(ix).unwrap();
    db.execute_sql("delete from a where k>1").unwrap();
    assert_eq!(db.validate_index(ix).unwrap().height, 1);
    db.rebuild_index(ix).unwrap();
    db.rollback().unwrap();
    assert_eq!(db.page_count(), count);
    assert_eq!(db.get(table, first).unwrap().unwrap()[0], Int(1));
    db.verify_index(ix).unwrap();
    assert_eq!(db.validate_index(ix).unwrap().entries, 499);
    db.begin().unwrap();
    db.execute_sql("delete from a").unwrap();
    drop(db);
    let db = Database::open(&t.0, 1).unwrap();
    assert_eq!(db.validate_index(ix).unwrap().entries, 499);
}
#[test]
fn limit_and_repeated_transactions() {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    db.set_staging_limit(1).unwrap();
    db.begin().unwrap();
    db.execute_sql("create table x(k int)").unwrap();
    assert!(db.execute_sql("insert into x values(1)").is_err());
    db.commit().unwrap();
    db.set_staging_limit(4096).unwrap();
    let mut seed = 741u32;
    let mut model = Vec::new();
    for _ in 0..25 {
        db.begin().unwrap();
        let mut next = model.clone();
        for _ in 0..6 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let k = i64::from(seed % 10);
            if seed & 128 == 0 {
                db.execute_sql(&format!("insert into x values({k})"))
                    .unwrap();
                next.push(k);
            } else {
                db.execute_sql(&format!("delete from x where k={k}"))
                    .unwrap();
                next.retain(|v| *v != k);
            }
        }
        if seed & 256 == 0 {
            db.commit().unwrap();
            model = next;
        } else {
            db.rollback().unwrap();
        }
        model.sort();
        assert_eq!(
            db.execute_sql("select k from x order by k").unwrap().rows,
            model.iter().map(|k| vec![Int(*k)]).collect::<Vec<_>>()
        );
    }
}
use stratadb::{Database, Value::Int};
#[test]
fn statement_savepoint_and_no_steal() {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    for q in [
        "create table a(k int, v text)",
        "create unique index ix on a(k)",
        "insert into a values(1,'a')",
    ] {
        db.execute_sql(q).unwrap();
    }
    let before = std::fs::read(&t.0).unwrap();
    for q in ["commit", "rollback"] {
        assert!(db.execute_sql(q).is_err());
    }
    db.execute_sql("begin transaction").unwrap();
    assert!(db.execute_sql("begin").is_err());
    db.execute_sql("update a set k=2").unwrap();
    assert!(db.execute_sql("insert into a(k) values(1),(2)").is_err());
    db.execute_sql("create table other(i int)").unwrap();
    db.execute_sql("drop index ix").unwrap();
    db.sync().unwrap();
    assert_eq!(before, std::fs::read(&t.0).unwrap());
    assert_eq!(
        db.execute_sql("select k from a").unwrap().rows,
        [vec![Int(2)]]
    );
    db.execute_sql("rollback").unwrap();
    assert!(db.table_named("other").is_none());
    db.verify_index(db.index_named("ix").unwrap().id).unwrap();
    assert_eq!(
        db.execute_sql("select k from a where k=1").unwrap().rows,
        [vec![Int(1)]]
    );
    db.execute_sql("begin").unwrap();
    db.execute_sql("delete from a").unwrap();
    db.close().unwrap();
    assert_eq!(before, std::fs::read(&t.0).unwrap());
}

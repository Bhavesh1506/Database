use super::*;
use crate::common;
use crate::{Column, DataType, Value::Int};

fn schema() -> Schema {
    Schema::new(vec![Column::new("v", DataType::Integer, false)]).unwrap()
}

#[test]
fn sql_propagates_storage_failure_and_blocks_stale_index_reads() {
    use crate::sql::SqlError;
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    for sql in [
        "create table a(v integer)",
        "insert into a values (1)",
        "create index ix on a(v)",
    ] {
        db.execute_sql(sql).unwrap();
    }
    db.sync().unwrap();
    let mut disk = DiskManager::open_kind(&t.0, FileKind::Relational).unwrap();
    disk.use_read_only_handle(&t.0).unwrap();
    db.pool.replace_test_disk(disk);
    assert!(matches!(
        db.execute_sql("update a set v=2 where v=1"),
        Err(SqlError::Storage(Error::Io(_)))
    ));
    assert!(matches!(
        db.execute_sql("select * from a where v=1"),
        Err(SqlError::Storage(Error::IndexUnavailable))
    ));
    db.pool
        .replace_test_disk(DiskManager::open_kind(&t.0, FileKind::Relational).unwrap());
    db.close().unwrap();
    assert!(Database::open(&t.0, 1).is_err());
}

#[test]
fn failed_index_maintenance_blocks_queries_and_reopen_detects_partial_update() {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("a", schema()).unwrap();
    let id = db.insert(a, &[Int(10)]).unwrap();
    let ix = db.create_index(a, "by_v", "v", false).unwrap();
    db.sync().unwrap();
    let mut disk = DiskManager::open_kind(&t.0, FileKind::Relational).unwrap();
    disk.use_read_only_handle(&t.0).unwrap();
    db.pool.replace_test_disk(disk);
    // Updating the heap succeeds in memory. Fetching the leaf must write it back.
    assert!(matches!(db.update(a, id, &[Int(20)]), Err(Error::Io(_))));
    assert!(matches!(
        db.index_lookup(ix, &Int(10)),
        Err(Error::IndexUnavailable)
    ));
    assert!(matches!(
        db.insert(a, &[Int(11)]),
        Err(Error::IndexUnavailable)
    ));
    assert_eq!(db.get(a, id).unwrap(), Some(vec![Int(20)]));
    db.pool
        .replace_test_disk(DiskManager::open_kind(&t.0, FileKind::Relational).unwrap());
    db.close().unwrap();
    assert!(matches!(
        Database::open(&t.0, 1),
        Err(Error::Corrupt("index key mismatch"))
    ));
}

#[test]
fn rejected_catalog_append_and_writeback_leave_heap_usable() {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("a", schema()).unwrap();
    let id = db.insert(a, &[Int(10)]).unwrap();
    db.close().unwrap();

    let mut disk = DiskManager::open_kind(&t.0, FileKind::Relational).unwrap();
    disk.use_read_only_handle(&t.0).unwrap();
    let mut db = Database::load(disk, 1).unwrap();
    assert!(matches!(db.create_table("b", schema()), Err(Error::Io(_))));
    assert_eq!(db.tables().count(), 1);
    assert_eq!(db.page_count(), 2);
    db.update(a, id, &[Int(20)]).unwrap();
    assert!(matches!(db.sync(), Err(Error::Io(_))));
    assert!(matches!(db.create_table("b", schema()), Err(Error::Io(_))));
    assert_eq!(db.get(a, id).unwrap(), Some(vec![Int(20)]));
    db.pool
        .replace_test_disk(DiskManager::open_kind(&t.0, FileKind::Relational).unwrap());
    let b = db.create_table("b", schema()).unwrap();
    assert_eq!(b, TableId(3));
    db.close().unwrap();
    let db = Database::open(&t.0, 1).unwrap();
    assert_eq!(db.get(a, id).unwrap(), Some(vec![Int(20)]));
    assert_eq!(db.tables().count(), 2);
}

#[test]
fn scan_reports_one_io_error_and_releases_frame() {
    let t = common::Temp::new();
    let other = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("a", schema()).unwrap();
    let id = db.insert(a, &[Int(5)]).unwrap();
    db.create_table("b", schema()).unwrap();
    db.sync().unwrap();
    // A shorter file behind the same allocation count forces a short read.
    std::fs::write(&other.0, []).unwrap();
    let mut disk = DiskManager::open_kind(&t.0, FileKind::Relational).unwrap();
    disk.use_read_only_handle(&other.0).unwrap();
    db.pool.replace_test_disk(disk);
    let mut scan = db.scan(a).unwrap();
    assert!(matches!(scan.next(), Some(Err(Error::Io(_)))));
    assert!(scan.next().is_none());
    drop(scan);
    db.pool
        .replace_test_disk(DiskManager::open_kind(&t.0, FileKind::Relational).unwrap());
    assert_eq!(db.get(a, id).unwrap(), Some(vec![Int(5)]));
}

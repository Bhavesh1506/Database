use super::*;
use crate::common;
use crate::{Column, DataType, Value::Int};

fn schema() -> Schema {
    Schema::new(vec![Column::new("v", DataType::Integer, false)]).unwrap()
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

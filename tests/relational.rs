mod common;
use common::Temp;
use std::collections::HashMap;
use stratadb::{
    Column, DataType::*, Database, DiskManager, Error, PageId, RowId, Schema, TableId, Value::*,
};

fn schema() -> Schema {
    Schema::new(vec![
        Column::new("id", Integer, false),
        Column::new("name", Text, true),
        Column::new("flag", Boolean, true),
    ])
    .unwrap()
}
fn row(n: i64, len: usize) -> stratadb::Row {
    vec![Int(n), String("z".repeat(len)), Bool(n % 2 == 0)]
}

#[test]
fn codec_round_trips_and_rejects_every_truncation() {
    let s = schema();
    for r in [
        vec![Int(i64::MIN), Null, Null],
        vec![Int(i64::MAX), String("雪🦀".into()), Bool(true)],
        row(3, 0),
    ] {
        let bytes = s.encode(&r).unwrap();
        assert_eq!(s.decode(&bytes).unwrap(), r);
        for i in 0..bytes.len() {
            assert!(s.decode(&bytes[..i]).is_err());
        }
        let mut extra = bytes;
        extra.push(0);
        assert!(s.decode(&extra).is_err());
    }
    let mut bytes = s.encode(&row(-1, 1)).unwrap();
    assert_eq!(
        bytes,
        [
            1, 3, 0, 1, 255, 255, 255, 255, 255, 255, 255, 255, 2, 1, 0, 122, 3, 0
        ]
    );
    bytes[15] = 255;
    assert!(matches!(s.decode(&bytes), Err(Error::InvalidUtf8)));
    for (offset, v) in [
        (0, 2),
        (1, 8),
        (3, 3),
        (3, 129),
        (12, 255),
        (13, 240),
        (17, 2),
    ] {
        let mut b = s.encode(&row(1, 1)).unwrap();
        b[offset] = v;
        assert!(s.decode(&b).is_err());
    }
}

#[test]
fn reject_invalid_names_types_and_sizes() {
    let c = Column::new("x", Text, false);
    assert!(Schema::new(vec![c.clone(), c]).is_err());
    assert!(Schema::new(vec![]).is_err());
    assert!(Schema::new(vec![Column::new(" ", Boolean, false)]).is_err());
    let s = schema();
    for r in [
        vec![],
        vec![Null, Null, Null],
        vec![Bool(true), Null, Null],
        vec![Int(1), Bool(false), Null],
    ] {
        assert!(s.encode(&r).is_err());
    }
    assert!(matches!(s.encode(&row(1, 70000)), Err(Error::RowTooLarge)));
    let t = Temp::new();
    assert!(Database::create(&t.0, 0).is_err());
    let mut db = Database::create(&t.0, 1).unwrap();
    assert!(db.create_table("", s.clone()).is_err());
    let id = db.create_table("t", s).unwrap();
    assert!(db.insert(id, &[]).is_err());
    assert!(db.insert(id, &row(1, 4096)).is_err());
    assert_eq!(db.page_count(), 1);
}

#[test]
fn multi_table_catalog_one_frame_and_wrong_owner() {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("A", schema()).unwrap();
    let x = db.insert(a, &row(0, 3000)).unwrap();
    let b = db.create_table("β", schema()).unwrap();
    assert!(db.create_table("A", schema()).is_err());
    let y = db.insert(b, &row(8, 123)).unwrap();
    for n in 1..40 {
        db.insert(a, &row(n, 850)).unwrap();
    }
    assert!(db.page_count() > 10);
    assert!(db.get(b, x).is_err());
    assert!(db.get(b, RowId { table: b, ..x }).is_err());
    assert!(db.delete(a, y).is_err());
    assert!(
        db.get(
            a,
            RowId {
                record: stratadb::RecordId {
                    page: PageId(0),
                    slot: 0
                },
                ..x
            }
        )
        .is_err()
    );
    assert!(db.scan(TableId(999)).is_err());
    db.flush().unwrap();
    db.close().unwrap();
    let db = Database::open(&t.0, 1).unwrap();
    assert_eq!(db.tables().count(), 2);
    assert_eq!(db.table_named("β").unwrap().id, b);
    assert_eq!(db.table(a).unwrap().schema, schema());
    assert_eq!(db.table(a).unwrap().schema.columns()[1].id().0, 2);
    assert_eq!(db.get(a, x).unwrap(), Some(row(0, 3000)));
    assert_eq!(db.get(b, y).unwrap(), Some(row(8, 123)));
    let rows = db
        .scan(a)
        .unwrap()
        .collect::<stratadb::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(rows.len(), 40);
    for (i, (_, r)) in rows.iter().enumerate() {
        assert_eq!(r[0], Int(i as i64));
    }
    assert_eq!(db.scan(b).unwrap().count(), 1);
}

#[test]
fn generation_reuse_and_stable_update() {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("a", schema()).unwrap();
    let x = db.insert(a, &row(1, 1900)).unwrap();
    let y = db.insert(a, &row(2, 1800)).unwrap();
    assert!(matches!(db.update(a, x, &row(4, 3000)), Err(Error::Full)));
    assert_eq!(db.get(a, x).unwrap(), Some(row(1, 1900)));
    assert!(db.update(a, y, &row(2, 10)).unwrap());
    assert!(db.update(a, x, &row(3, 3000)).unwrap());
    assert_eq!(db.get(a, y).unwrap(), Some(row(2, 10)));
    assert!(db.delete(a, x).unwrap());
    db.close().unwrap();
    let mut db = Database::open(&t.0, 1).unwrap();
    let z = db.insert(a, &row(4, 3000)).unwrap();
    assert_eq!(z.record, x.record);
    assert!(z.generation > x.generation);
    assert_eq!(db.page_count(), 2);
    assert_eq!(db.get(a, x).unwrap(), None);
    assert!(!db.delete(a, x).unwrap());
    assert!(!db.update(a, x, &row(7, 0)).unwrap());
    assert_eq!(db.get(a, z).unwrap(), Some(row(4, 3000)));
}

#[test]
fn raw_and_relational_formats_are_distinct() {
    let t = Temp::new();
    let mut disk = DiskManager::create(&t.0).unwrap();
    disk.allocate().unwrap();
    drop(disk);
    assert!(Database::open(&t.0, 1).is_err());
    let u = Temp::new();
    Database::create(&u.0, 1).unwrap().close().unwrap();
    assert!(DiskManager::open(&u.0).is_err());
    assert_eq!(Database::open(&u.0, 1).unwrap().tables().count(), 0);
}

#[test]
fn exact_row_capacity_and_schema_limits() {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let wide = Schema::new(
        (0..30)
            .map(|i| Column::new(format!("{i}{}", "x".repeat(160)), Text, true))
            .collect(),
    )
    .unwrap();
    assert!(matches!(
        db.create_table("wide", wide),
        Err(Error::InvalidSchema(_))
    ));
    assert_eq!(db.page_count(), 0);
    let a = db.create_table("a", schema()).unwrap();
    let id = db.insert(a, &row(3, 4023)).unwrap();
    assert!(matches!(
        db.insert(a, &row(3, 4024)),
        Err(Error::RowTooLarge)
    ));
    assert_eq!(db.page_count(), 2);
    db.close().unwrap();
    let db = Database::open(&t.0, 1).unwrap();
    assert_eq!(db.get(a, id).unwrap(), Some(row(3, 4023)));
}

#[test]
fn reject_reassignment_to_another_existing_table_and_duplicate_names() {
    for (p, slot, offset, byte) in [(3, 0, 4, 2), (2, 0, 9, b'A'), (3, 2, 4, 1), (1, 0, 12, 3)] {
        let t = Temp::new();
        let mut db = Database::create(&t.0, 1).unwrap();
        let a = db.create_table("A", schema()).unwrap();
        db.create_table("B", schema()).unwrap();
        db.insert(a, &row(5, 8)).unwrap();
        db.insert(a, &row(6, 7)).unwrap();
        db.close().unwrap();
        damage(&t, p, slot, offset, byte);
        assert!(Database::open(&t.0, 1).is_err());
    }
}

#[test]
fn partial_scans_can_interleave_with_a_single_frame() {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("a", schema()).unwrap();
    let b = db.create_table("b", schema()).unwrap();
    for i in 0..6 {
        db.insert(a, &row(i, 2100)).unwrap();
        db.insert(b, &row(-i, 2100)).unwrap();
    }
    let left = db.scan(a).unwrap();
    let right = db.scan(b).unwrap();
    let mut seen = 0;
    for (l, r) in left.zip(right) {
        assert_eq!(l.unwrap().1, row(seen, 2100));
        assert_eq!(r.unwrap().1, row(-seen, 2100));
        seen += 1;
    }
    assert_eq!(seen, 6);
}

// Mutate live record bytes while preserving the outer v1 checksum.
fn damage(t: &Temp, page: usize, slot: usize, offset: usize, value: u8) {
    let mut file = std::fs::read(&t.0).unwrap();
    let b = &mut file[page * 4096..(page + 1) * 4096];
    let pos = 20 + slot * 4;
    let start = u16::from_le_bytes([b[pos], b[pos + 1]]) as usize;
    b[start + offset] = value;
    let sum = b[..16].iter().chain(&b[20..]).fold(2166136261u32, |h, &v| {
        (h ^ u32::from(v)).wrapping_mul(16777619)
    });
    b[16..20].copy_from_slice(&sum.to_le_bytes());
    std::fs::write(&t.0, file).unwrap();
}

#[test]
fn checksummed_metadata_corruption_is_rejected() {
    for (page, slot, offset, value) in [
        (1, 0, 0, 0),
        (1, 0, 4, 2),
        (2, 0, 4, 0),
        (2, 0, 8, 0),
        (2, 1, 0, 3),
        (2, 1, 4, 2),
        (2, 1, 12, 255),
    ] {
        let t = Temp::new();
        let mut db = Database::create(&t.0, 1).unwrap();
        let a = db.create_table("A", schema()).unwrap();
        db.insert(a, &row(1, 2)).unwrap();
        db.create_table("B", schema()).unwrap();
        db.close().unwrap();
        damage(&t, page, slot, offset, value);
        assert!(
            Database::open(&t.0, 1).is_err(),
            "page {page} slot {slot} offset {offset}"
        );
    }
}

#[test]
fn seeded_heap_trace_matches_independent_model() {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    let a = db.create_table("trace", schema()).unwrap();
    let mut ids = Vec::new();
    let mut model = HashMap::new();
    let mut seed = 47u32;
    for i in 0..1200 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let pos = (seed >> 10) as usize % ids.len().max(1);
        let r = row(i, seed as usize % 180);
        match seed % 6 {
            0 | 1 if !ids.is_empty() => {
                let id = ids.swap_remove(pos);
                assert!(db.delete(a, id).unwrap());
                model.remove(&id).unwrap();
                assert_eq!(db.get(a, id).unwrap(), None);
            }
            2 if !ids.is_empty() => {
                let id = ids[pos];
                match db.update(a, id, &r) {
                    Ok(true) => {
                        model.insert(id, r);
                    }
                    Err(Error::Full) => assert_eq!(db.get(a, id).unwrap().as_ref(), model.get(&id)),
                    other => panic!("{other:?}"),
                }
            }
            _ => {
                let id = db.insert(a, &r).unwrap();
                ids.push(id);
                assert!(model.insert(id, r).is_none());
            }
        }
        if i % 97 == 0 || i == 1199 {
            db.close().unwrap();
            db = Database::open(&t.0, 1).unwrap();
            let rows = db
                .scan(a)
                .unwrap()
                .collect::<stratadb::Result<HashMap<_, _>>>()
                .unwrap();
            assert_eq!(rows, model);
        }
    }
}

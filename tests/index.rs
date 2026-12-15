mod common;
use common::Temp;
use std::{collections::BTreeMap, ops::Bound::*};
use stratadb::{
    Column, DataType::*, Database, Error, IndexId, Result, RowId, Schema, TableId, Value::*,
};

#[test]
fn redistribute_then_merge_and_recycle() -> Result<()> {
    let (t, mut db, table) = setup(1);
    let ix = db.create_index(table, "k", "k", false)?;
    let mut ids = Vec::new();
    for k in 0..223 {
        ids.push(db.insert(table, &row(k))?);
    }
    for &id in &ids[..28] {
        db.delete(table, id)?;
    }
    let stats = db.validate_index(ix)?;
    assert!(stats.redistributions > 0);
    assert_eq!(stats.leaves, 2);
    for &id in &ids[28..150] {
        db.delete(table, id)?;
    }
    let stats = db.validate_index(ix)?;
    assert_eq!(stats.height, 1);
    assert!(stats.merges > 0);
    db.close()?;
    let mut db = Database::open(&t.0, 1)?;
    let count = db.page_count();
    for k in 0..120 {
        db.insert(table, &row(k))?;
    }
    assert_eq!(db.page_count(), count);
    db.verify_index(ix)
}

#[test]
fn unicode_limit_and_reused_slot() -> Result<()> {
    let (t, mut db, table) = setup(1);
    let ix = db.create_index(table, "utf8", "text", false)?;
    let old = db.insert(table, &row(3))?;
    db.delete(table, old)?;
    let new = db.insert(table, &row(4))?;
    assert_eq!(old.record, new.record);
    assert_ne!(old.generation, new.generation);
    assert!(db.index_lookup(ix, &row(3)[1])?.next().is_none());
    for s in ["雪", "é", "a", "", "A"] {
        db.insert(table, &[Int(1), String(s.into()), Bool(false)])?;
    }
    let actual = db
        .index_range_scan(ix, Unbounded, Unbounded)?
        .map(|r| r.unwrap().1[1].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        ["", "0004", "A", "a", "é", "雪"].map(|x| String(x.into()))
    );
    db.insert(table, &[Int(1), String("雪".repeat(128)), Bool(false)])?;
    assert!(matches!(
        db.insert(table, &[Int(2), String("雪".repeat(129)), Bool(false)]),
        Err(Error::KeyTooLarge)
    ));
    assert!(db.index_lookup(ix, &Bool(true)).is_err());
    db.close()?;
    Database::open(&t.0, 1)?.verify_index(ix)
}

#[test]
fn corrupted_index_records_are_rejected_even_with_valid_checksums() -> Result<()> {
    let (t, mut db, table) = setup(1);
    for k in 0..300 {
        db.insert(table, &row(k))?;
    }
    let ix = db.create_index(table, "ix", "k", false)?;
    let root = db.index(ix)?.root.0;
    db.close()?;
    let good = std::fs::read(&t.0)?;
    fn record(file: &[u8], page: u32) -> usize {
        let p = page as usize * 4096;
        p + u16::from_le_bytes([file[p + 20], file[p + 21]]) as usize
    }
    let branch = record(&good, root);
    let leaf = u32::from_le_bytes(good[branch + 39..branch + 43].try_into().unwrap());
    let other = u32::from_le_bytes(good[branch + 68..branch + 72].try_into().unwrap());
    for (page, offset, value) in [
        (ix.0, 16, 0),
        (ix.0, 15, 7),
        (root, 39, root),
        (root, 39, other),
        (root, 68, leaf),
        (root, 17, 1),
        (leaf, 4, 333),
        (leaf, 8, leaf),
        (leaf, 8, 0),
        (leaf, 14, 9999),
        (leaf, 16, 255),
        (leaf, 31, 123),
        (leaf, 0, 0),
        (leaf, 12, 0),
        (leaf, 41, 0),
    ] {
        let mut file = good.clone();
        let pos = record(&file, page) + offset;
        file[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
        let p = page as usize * 4096;
        let bytes = &mut file[p..p + 4096];
        let sum = bytes[..16]
            .iter()
            .chain(&bytes[20..])
            .fold(2166136261u32, |h, &v| {
                (h ^ u32::from(v)).wrapping_mul(16777619)
            });
        bytes[16..20].copy_from_slice(&sum.to_le_bytes());
        std::fs::write(&t.0, file)?;
        assert!(
            Database::open(&t.0, 1).is_err(),
            "page {page} offset {offset}"
        );
    }
    Ok(())
}
fn setup(frames: usize) -> (Temp, Database, TableId) {
    let t = Temp::new();
    let mut db = Database::create(&t.0, frames).unwrap();
    let table = db
        .create_table(
            "t",
            Schema::new(vec![
                Column::new("k", Integer, true),
                Column::new("text", Text, false),
                Column::new("flag", Boolean, false),
            ])
            .unwrap(),
        )
        .unwrap();
    (t, db, table)
}
fn row(k: i64) -> stratadb::Row {
    vec![Int(k), String(format!("{k:04}")), Bool(k % 2 == 0)]
}
fn lookup(db: &Database, ix: IndexId, k: i64) -> Vec<RowId> {
    db.index_lookup(ix, &Int(k))
        .unwrap()
        .map(|r| r.unwrap().0)
        .collect()
}

#[test]
fn populated_duplicates_ranges_reopen_and_drop() -> Result<()> {
    let (t, mut db, table) = setup(1);
    for k in [i64::MAX, 2, -1, i64::MIN, 3] {
        db.insert(table, &row(k))?;
    }
    db.insert(table, &[Null, String("".into()), Bool(true)])?;
    let mut ids = Vec::new();
    for _ in 0..400 {
        ids.push(db.insert(table, &row(1))?);
    }
    let ix = db.create_index(table, "by_key", "k", false)?;
    let flag = db.create_index(table, "by_flag", "flag", false)?;
    assert_eq!(
        db.index_lookup(flag, &Bool(false))?
            .collect::<Result<Vec<_>>>()?
            .len(),
        403
    );
    assert_eq!(lookup(&db, ix, 1), ids);
    assert_eq!(
        db.index_range_scan(ix, Excluded(&Int(1)), Included(&Int(3)))?
            .collect::<Result<Vec<_>>>()?
            .len(),
        2
    );
    assert_eq!(
        db.index_range_scan(ix, Included(&Int(1)), Excluded(&Int(2)))?
            .collect::<Result<Vec<_>>>()?
            .len(),
        400
    );
    for (a, b) in [
        (Excluded(&Int(1)), Included(&Int(1))),
        (Included(&Int(3)), Included(&Int(-1))),
    ] {
        assert!(db.index_range_scan(ix, a, b)?.next().is_none());
    }
    let keys = db
        .index_range_scan(ix, Unbounded, Excluded(&Int(1)))?
        .map(|x| x.unwrap().1[0].clone())
        .collect::<Vec<_>>();
    assert_eq!(keys, [Null, Int(i64::MIN), Int(-1)]);
    db.rebuild_index(ix)?;
    db.close()?;
    let mut db = Database::open(&t.0, 1)?;
    assert_eq!(db.index_named("by_key").unwrap().id, ix);
    assert_eq!(db.list_indexes().count(), 2);
    assert_eq!(lookup(&db, ix, 1), ids);
    db.verify_index(ix)?;
    db.drop_index(ix)?;
    assert!(db.index(ix).is_err());
    db.close()?;
    let db = Database::open(&t.0, 1)?;
    assert!(db.index_named("by_key").is_none());
    db.verify_index(flag)
}

#[test]
fn unique_and_heap_rejections_precede_tree_mutation() -> Result<()> {
    let (t, mut db, table) = setup(8);
    let a = db.insert(table, &row(1))?;
    let b = db.insert(table, &row(1))?;
    assert!(matches!(
        db.create_index(table, "u", "k", true),
        Err(Error::UniqueViolation)
    ));
    assert_eq!(db.list_indexes().count(), 0);
    db.delete(table, b)?;
    let ix = db.create_index(table, "u", "k", true)?;
    assert!(db.create_index(table, "u", "flag", false).is_err());
    assert!(matches!(
        db.insert(table, &row(1)),
        Err(Error::UniqueViolation)
    ));
    for _ in 0..2 {
        db.insert(table, &[Null, String("null".into()), Bool(false)])?;
    }
    let c = db.insert(table, &row(2))?;
    assert!(matches!(
        db.update(table, c, &row(1)),
        Err(Error::UniqueViolation)
    ));
    let mut large = row(3);
    large[1] = String("x".repeat(4000));
    assert!(matches!(db.update(table, c, &large), Err(Error::Full)));
    assert_eq!(lookup(&db, ix, 2), [c]);
    assert!(lookup(&db, ix, 3).is_empty());
    db.sync()?;
    let before = db.stats().writes;
    db.update(table, a, &[Int(1), String("new".into()), Bool(true)])?;
    db.sync()?;
    assert_eq!(db.stats().writes - before, 1);
    let text = db.create_index(table, "s", "text", false)?;
    assert!(matches!(
        db.update(table, c, &large),
        Err(Error::KeyTooLarge)
    ));
    assert_eq!(db.get(table, c)?, Some(row(2)));
    db.verify_index(text)?;
    db.close()?;
    Database::open(&t.0, 1)?.verify_index(ix)
}

#[test]
fn reverse_large_text_split_borrow_merge_and_reuse() -> Result<()> {
    let (t, mut db, table) = setup(1);
    let ix = db.create_index(table, "text", "text", true)?;
    assert_eq!(db.validate_index(ix)?.height, 1);
    let mut ids = Vec::new();
    for k in (0..450).rev() {
        let mut r = row(k);
        r[1] = String(format!("雪{k:05}{}", "a".repeat(180 + k as usize % 190)));
        ids.push(db.insert(table, &r)?);
    }
    let stats = db.validate_index(ix)?;
    assert!(stats.height >= 3 && stats.splits > 0);
    let count = db.page_count();
    db.close()?;
    let mut db = Database::open(&t.0, 1)?;
    for (n, &id) in ids.iter().enumerate() {
        assert!(db.delete(table, id)?);
        if n % 19 == 0 {
            db.verify_index(ix)?;
        }
    }
    let stats = db.validate_index(ix)?;
    assert_eq!((stats.height, stats.entries), (1, 0));
    assert!(stats.merges > 0);
    for i in 0..120 {
        db.insert(
            table,
            &[
                Int(i),
                String(format!("é{i:03}{}", "a".repeat(230))),
                Bool(false),
            ],
        )?;
    }
    assert!(db.page_count() <= count);
    db.verify_index(ix)
}

#[test]
fn mixed_differential() -> Result<()> {
    let (t, mut db, table) = setup(8);
    let ix = db.create_index(table, "key", "k", false)?;
    let mut ordered = BTreeMap::new();
    let mut ids = Vec::new();
    let mut seed = 9827u32;
    for i in 0..3500 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let k = i64::from((seed >> 15) % 80) - 40;
        let j = (seed >> 5) as usize % ids.len().max(1);
        match seed % 7 {
            0 | 1 if !ids.is_empty() => {
                let (id, old) = ids.swap_remove(j);
                db.delete(table, id)?;
                ordered.remove(&(old, id)).unwrap();
                assert_eq!(db.get(table, id)?, None);
            }
            2 if !ids.is_empty() => {
                let (id, old) = ids[j];
                db.update(table, id, &row(k))?;
                ordered.remove(&(old, id)).unwrap();
                ordered.insert((k, id), row(k));
                ids[j] = (id, k);
            }
            3 => assert_eq!(
                lookup(&db, ix, k),
                ordered
                    .keys()
                    .filter_map(|&(key, id)| (key == k).then_some(id))
                    .collect::<Vec<_>>()
            ),
            _ => {
                let id = db.insert(table, &row(k))?;
                ordered.insert((k, id), row(k));
                ids.push((id, k));
            }
        }
        if i % 350 == 349 {
            db.close()?;
            db = Database::open(&t.0, 1)?;
        }
        if i % 53 == 0 || i == 3499 {
            db.verify_index(ix)?;
            let mut heap = Vec::new();
            for item in db.scan(table)? {
                let (id, r) = item?;
                if let Int(key) = r[0]
                    && key > k - 7
                    && key <= k + 11
                {
                    heap.push((key, id));
                }
            }
            heap.sort();
            let range = db
                .index_range_scan(ix, Excluded(&Int(k - 7)), Included(&Int(k + 11)))?
                .map(|item| {
                    let (id, r) = item?;
                    let Int(value) = r[0] else {
                        return Err(Error::Corrupt("expected integer"));
                    };
                    Ok((value, id))
                })
                .collect::<Result<Vec<_>>>()?;
            assert_eq!(heap, range);
            let actual = db
                .index_range_scan(ix, Unbounded, Unbounded)?
                .collect::<Result<Vec<_>>>()?;
            assert_eq!(
                actual,
                ordered
                    .iter()
                    .map(|(&(_, id), r)| (id, r.clone()))
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(())
}

#[test]
fn late_build_failure_releases_nodes_and_preserves_other_indexes() -> Result<()> {
    let (t, mut db, table) = setup(1);
    let ix = db.create_index(table, "n", "k", true)?;
    for i in 0..400 {
        db.insert(table, &row(i))?;
    }
    let bad = db.insert(table, &[Int(-1), String("z".repeat(385)), Bool(false)])?;
    let before_failure = db.page_count();
    assert!(matches!(
        db.create_index(table, "text", "text", false),
        Err(Error::KeyTooLarge)
    ));
    assert!(db.index_named("text").is_none());
    assert_eq!(db.page_count(), before_failure);
    db.close()?;
    let mut db = Database::open(&t.0, 1)?;
    assert_eq!(lookup(&db, ix, -1), [bad]);
    db.update(table, bad, &row(-1))?;
    let pages = db.page_count();
    let text = db.create_index(table, "text", "text", true)?;
    let stats = db.validate_index(text)?;
    assert_eq!(
        db.page_count() as usize,
        pages as usize + 1 + stats.leaves + stats.internal
    );
    assert!(matches!(
        db.update(table, bad, &[Int(-3), row(2)[1].clone(), Bool(true)]),
        Err(Error::UniqueViolation)
    ));
    assert_eq!(lookup(&db, ix, -1), [bad]);
    assert!(lookup(&db, ix, -3).is_empty());
    db.verify_index(ix)?;
    db.verify_index(text)
}

#[test]
fn stale_leaf_cannot_resolve_reused_slot_after_reopen() -> Result<()> {
    let (t, mut db, table) = setup(1);
    let old = db.insert(table, &row(3))?;
    let ix = db.create_index(table, "ix", "k", false)?;
    let start = db.index(ix)?.root.0 as usize * 4096;
    db.sync()?;
    let before = std::fs::read(&t.0)?;
    db.delete(table, old)?;
    let new = db.insert(table, &row(3))?;
    assert_eq!(old.record, new.record);
    assert_ne!(old.generation, new.generation);
    db.close()?;
    // Replay an old but internally valid leaf with the same logical key.
    let mut file = std::fs::read(&t.0)?;
    file[start..start + 4096].copy_from_slice(&before[start..start + 4096]);
    std::fs::write(&t.0, file)?;
    assert!(matches!(
        Database::open(&t.0, 1),
        Err(Error::Corrupt("stale index reference"))
    ));
    Ok(())
}

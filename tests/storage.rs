use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use stratadb::{DiskManager, Error, PAGE_SIZE, PageId};

struct Temp(PathBuf);

#[test]
fn deleted_slot_survives_reopen_and_insert_reclaims_hole() {
    let t = Temp::new();
    let mut db = DiskManager::create(&t.0).unwrap();
    let mut p = db.allocate().unwrap();
    let old = p.insert(&[1; 3000]).unwrap();
    let live = p.insert(&[2; 1000]).unwrap();
    p.delete(old).unwrap();
    db.write(&p).unwrap();
    drop(db);
    let mut db = DiskManager::open(&t.0).unwrap();
    let mut p = db.read(live.page).unwrap();
    assert_eq!(p.get(old).unwrap(), None);
    assert_eq!(
        p.get(stratadb::RecordId {
            slot: u16::MAX,
            ..live
        })
        .unwrap(),
        None
    );
    assert_eq!(p.insert(&[3; 3068]).unwrap(), old);
    assert_eq!(p.get(live).unwrap().unwrap(), &[2; 1000]);
}

#[test]
fn invalid_write_cannot_extend_file() {
    let a = Temp::new();
    let b = Temp::new();
    let p = DiskManager::create(&a.0).unwrap().allocate().unwrap();
    let mut db = DiskManager::create(&b.0).unwrap();
    assert!(matches!(db.write(&p), Err(Error::InvalidPage(PageId(1)))));
    assert_eq!(fs::metadata(&b.0).unwrap().len(), PAGE_SIZE as u64);
}
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "strata-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.join("test.strata"))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if self.0.exists() {
            fs::remove_file(&self.0).unwrap();
        }
        fs::remove_dir(self.0.parent().unwrap()).unwrap();
    }
}

#[test]
fn create_reopen_and_address_pages() {
    let t = Temp::new();
    let db = DiskManager::create(&t.0).unwrap();
    assert_eq!(db.page_count(), 0);
    drop(db);
    assert!(DiskManager::create(&t.0).is_err());
    let mut db = DiskManager::open(&t.0).unwrap();
    for id in [0, 1, u32::MAX] {
        assert!(matches!(db.read(PageId(id)), Err(Error::InvalidPage(_))));
    }
    let mut a = db.allocate().unwrap();
    let mut b = db.allocate().unwrap();
    assert_eq!((a.id(), b.id()), (PageId(1), PageId(2)));
    let x = a.insert(&[0, 255, 42]).unwrap();
    let y = b.insert(b"").unwrap();
    assert!(matches!(b.get(x), Err(Error::InvalidPage(_))));
    db.write(&b).unwrap();
    db.write(&a).unwrap();
    db.sync().unwrap();
    drop(db);
    let bytes = fs::read(&t.0).unwrap();
    assert_eq!(bytes.len(), 3 * PAGE_SIZE);
    assert_eq!(&bytes[..8], b"STRATADB");
    assert_eq!(&bytes[12..16], &2u32.to_le_bytes());
    assert_eq!(&bytes[2 * PAGE_SIZE - 3..2 * PAGE_SIZE], &[0, 255, 42]);
    let mut db = DiskManager::open(&t.0).unwrap();
    assert_eq!(db.page_count(), 2);
    assert_eq!(
        db.read(PageId(1)).unwrap().get(x).unwrap(),
        Some([0, 255, 42].as_slice())
    );
    assert_eq!(
        db.read(PageId(2)).unwrap().get(y).unwrap(),
        Some(b"".as_slice())
    );
    assert_eq!(db.allocate().unwrap().id(), PageId(3));
}

#[test]
fn exact_capacity_and_failure_preserve_bytes() {
    let t = Temp::new();
    let mut db = DiskManager::create(&t.0).unwrap();
    let mut p = db.allocate().unwrap();
    let data = vec![9; PAGE_SIZE - 24];
    assert!(matches!(p.insert(&[0; PAGE_SIZE]), Err(Error::Full)));
    let id = p.insert(&data).unwrap();
    assert!(matches!(p.insert(b""), Err(Error::Full)));
    assert_eq!(p.get(id).unwrap(), Some(data.as_slice()));
    assert!(p.delete(id).unwrap());
    assert!(!p.delete(id).unwrap());
    assert_eq!(p.get(id).unwrap(), None);
    assert_eq!(p.insert(&data).unwrap(), id);
}

#[test]
fn compaction_preserves_live_slots_and_reuses_deleted_slot() {
    let t = Temp::new();
    let mut db = DiskManager::create(&t.0).unwrap();
    let mut p = db.allocate().unwrap();
    let a = p.insert(b"one").unwrap();
    let b = p.insert(&[2; 2000]).unwrap();
    let c = p.insert(b"three").unwrap();
    assert!(p.delete(b).unwrap());
    p.compact();
    assert_eq!(p.insert(&[7; 4000]).unwrap(), b);
    db.write(&p).unwrap();
    drop(db);
    let p = DiskManager::open(&t.0).unwrap().read(PageId(1)).unwrap();
    assert_eq!(p.get(a).unwrap().unwrap(), b"one");
    assert_eq!(p.get(c).unwrap().unwrap(), b"three");
    assert_eq!(p.get(b).unwrap().unwrap(), &[7; 4000]);
}

#[test]
fn reject_truncation_extra_bytes_and_corruption() {
    let t = Temp::new();
    let mut db = DiskManager::create(&t.0).unwrap();
    let mut p = db.allocate().unwrap();
    p.insert(b"abc").unwrap();
    db.write(&p).unwrap();
    drop(db);
    let good = fs::read(&t.0).unwrap();
    for len in [0, 7, 4095, 4096, 8191, 8193, 12288] {
        let mut bad = good.clone();
        bad.resize(len, 0);
        fs::write(&t.0, bad).unwrap();
        assert!(DiskManager::open(&t.0).is_err());
    }
    for offset in [0, 8, 10, 12, 16, 4095, 4096, 4104, 4116, 8191] {
        let mut bad = good.clone();
        bad[offset] ^= 1;
        fs::write(&t.0, bad).unwrap();
        if offset < PAGE_SIZE {
            assert!(DiskManager::open(&t.0).is_err());
        } else {
            assert!(DiskManager::open(&t.0).unwrap().read(PageId(1)).is_err());
        }
    }
}

#[test]
fn seeded_operations_match_reference() {
    let t = Temp::new();
    let mut db = DiskManager::create(&t.0).unwrap();
    let mut p = db.allocate().unwrap();
    let mut model = HashMap::new();
    let mut ids = Vec::new();
    let mut seed = 512u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as usize
    };
    let mut slots = 0usize;
    for i in 0..3000 {
        if !ids.is_empty() && next() % 100 < 42 {
            let id = ids.swap_remove(next() % ids.len());
            assert!(p.delete(id).unwrap());
            model.remove(&id).unwrap();
            assert_eq!(p.get(id).unwrap(), None);
        } else {
            let data = vec![next() as u8; next() % 300];
            let required = 20
                + 4 * slots.max(ids.len() + 1)
                + model.values().map(Vec::len).sum::<usize>()
                + data.len();
            if required > PAGE_SIZE {
                assert!(matches!(p.insert(&data), Err(Error::Full)));
            } else {
                let id = p.insert(&data).unwrap();
                assert!(model.insert(id, data).is_none());
                ids.push(id);
                slots = slots.max(ids.len());
            }
        }
        if i % 13 == 0 {
            p.compact();
        }
        if i % 41 == 0 {
            db.write(&p).unwrap();
            drop(db);
            db = DiskManager::open(&t.0).unwrap();
            p = db.read(PageId(1)).unwrap();
        }
        for (&id, data) in &model {
            assert_eq!(p.get(id).unwrap(), Some(data.as_slice()));
        }
    }
}

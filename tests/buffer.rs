mod common;
use common::Temp;
use stratadb::{BufferPoolManager, DiskManager, Error, PAGE_SIZE, PageId, RecordId};

fn setup(n: usize, capacity: usize) -> (Temp, BufferPoolManager) {
    let t = Temp::new();
    let mut d = DiskManager::create(&t.0).unwrap();
    for _ in 0..n {
        d.allocate().unwrap();
    }
    (t, BufferPoolManager::new(d, capacity).unwrap())
}

#[test]
fn capacity_and_invalid_ids() {
    for cap in [0, usize::MAX] {
        let t = Temp::new();
        assert!(matches!(
            BufferPoolManager::new(DiskManager::create(&t.0).unwrap(), cap),
            Err(Error::InvalidCapacity)
        ));
    }
    let (_t, p) = setup(1, 1);
    for id in [0, 2, u32::MAX] {
        assert!(matches!(p.fetch(PageId(id)), Err(Error::InvalidPage(_))));
        assert!(matches!(
            p.flush_page(PageId(id)),
            Err(Error::InvalidPage(_))
        ));
    }
    assert_eq!(p.resident_count(), 0);
    assert_eq!(p.stats(), Default::default());
}

#[test]
fn early_return_unpins_and_allocation_writes_dirty_victim() {
    fn edit(pool: &BufferPoolManager) -> stratadb::Result<()> {
        let guard = pool.fetch(PageId(1))?;
        guard.insert(b"kept")?;
        guard.insert(&[0; PAGE_SIZE])?;
        Ok(())
    }
    let (_t, p) = setup(1, 1);
    assert!(matches!(edit(&p), Err(Error::Full)));
    let second = p.allocate().unwrap();
    assert_eq!(second.id(), PageId(2));
    assert_eq!(p.stats().writes, 1);
    assert_eq!(p.stats().evictions, 1);
    p.flush_page(PageId(1)).unwrap();
    assert_eq!(p.stats().reads, 1);
    drop(second);
    let page = p.fetch(PageId(1)).unwrap();
    let id = RecordId {
        page: page.id(),
        slot: 0,
    };
    assert_eq!(page.read().get(id).unwrap(), Some(b"kept".as_slice()));
}

#[test]
fn drop_flushes_pending_edits_without_explicit_sync() {
    let (t, p) = setup(0, 1);
    let id = p.allocate().unwrap().insert(b"pending").unwrap();
    drop(p);
    let mut disk = DiskManager::open(&t.0).unwrap();
    assert_eq!(
        disk.read(id.page).unwrap().get(id).unwrap(),
        Some(b"pending".as_slice())
    );
}

#[test]
fn duplicate_pins_and_borrow_conflicts() {
    let (_t, p) = setup(2, 1);
    let a = p.fetch(PageId(1)).unwrap();
    let b = p.fetch(PageId(1)).unwrap();
    assert_eq!(a.pin_count(), 2);
    assert_eq!(p.resident_count(), 1);
    let read = a.read();
    assert!(matches!(b.insert(b"x"), Err(Error::PageBorrowed)));
    assert_eq!(read.id(), PageId(1));
    drop(read);
    assert!(matches!(p.allocate(), Err(Error::AllPinned)));
    assert_eq!(p.page_count(), 2);
    drop(a);
    assert_eq!(b.pin_count(), 1);
    assert!(matches!(p.fetch(PageId(2)), Err(Error::AllPinned)));
    assert_eq!(p.stats().reads, 1);
    assert_eq!(p.stats().hits, 1);
    assert_eq!(p.stats().misses, 2);
    let id = b.insert(b"x").unwrap();
    drop(b);
    drop(p.fetch(PageId(2)).unwrap());
    assert_eq!(p.stats().writes, 1);
    assert_eq!(
        p.fetch(PageId(1)).unwrap().read().get(id).unwrap(),
        Some(b"x".as_slice())
    );
    assert_eq!(p.stats().evictions, 2);
}

#[test]
fn deterministic_lru_skips_pins_and_clean_evictions_cost_no_writes() {
    let (_t, p) = setup(5, 3);
    let pin = p.fetch(PageId(1)).unwrap();
    for id in [2, 3, 2, 4] {
        drop(p.fetch(PageId(id)).unwrap());
    }
    assert!(!p.contains(PageId(3)));
    assert!(p.contains(PageId(1)));
    drop(pin);
    drop(p.fetch(PageId(5)).unwrap());
    assert!(!p.contains(PageId(1)));
    assert!(p.contains(PageId(2)));
    assert_eq!(p.stats().hits, 1);
    assert_eq!(p.stats().reads, 5);
    assert_eq!(p.stats().evictions, 2);
    assert_eq!(p.stats().writes, 0);
}

#[test]
fn explicit_flush_all_sync_and_reopen() {
    let (t, p) = setup(0, 2);
    let a = p.allocate().unwrap();
    let b = p.allocate().unwrap();
    assert_eq!(p.stats().allocations, 2);
    assert!(matches!(a.insert(&[0; PAGE_SIZE]), Err(Error::Full)));
    assert!(
        !a.delete(RecordId {
            page: a.id(),
            slot: 0
        })
        .unwrap()
    );
    p.flush_all().unwrap();
    assert_eq!(p.stats().writes, 0);
    let x = a.insert(b"one").unwrap();
    let y = b.insert(b"two").unwrap();
    p.flush_page(x.page).unwrap();
    p.flush_page(x.page).unwrap();
    assert_eq!(p.stats().writes, 1);
    p.flush_all().unwrap();
    assert_eq!(p.stats().writes, 2);
    assert!(a.delete(x).unwrap());
    b.compact().unwrap();
    p.sync().unwrap();
    assert_eq!(p.stats().writes, 4);
    drop((a, b));
    drop(p);
    let mut disk = DiskManager::open(&t.0).unwrap();
    assert_eq!(disk.read(x.page).unwrap().get(x).unwrap(), None);
    assert_eq!(
        disk.read(y.page).unwrap().get(y).unwrap(),
        Some(b"two".as_slice())
    );
}

#[test]
fn failed_read_keeps_dirty_victim() {
    let (t, p) = setup(2, 1);
    drop(p);
    let mut bytes = std::fs::read(&t.0).unwrap();
    bytes[2 * PAGE_SIZE + 80] ^= 1;
    std::fs::write(&t.0, bytes).unwrap();
    let p = BufferPoolManager::new(DiskManager::open(&t.0).unwrap(), 1).unwrap();
    let id = p.fetch(PageId(1)).unwrap().insert(b"keep").unwrap();
    assert!(matches!(p.fetch(PageId(2)), Err(Error::Corrupt(_))));
    assert_eq!(p.stats().evictions, 0);
    assert_eq!(p.stats().writes, 0);
    assert_eq!(
        p.fetch(id.page).unwrap().read().get(id).unwrap(),
        Some(b"keep".as_slice())
    );
    p.sync().unwrap();
    assert_eq!(p.stats().writes, 1);
}

#[test]
fn seeded_trace_matches_order_and_record_model() {
    let (t, p) = setup(9, 3);
    let mut model = [None; 9];
    let mut order = Vec::new();
    let mut seed = 77u32;
    let mut hits = 0;
    for step in 0..1500u32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let index = (seed >> 16) as usize % 9;
        let page = PageId(index as u32 + 1);
        if let Some(pos) = order.iter().position(|&x| x == page) {
            order.remove(pos);
            hits += 1;
        } else if order.len() == 3 {
            order.remove(0);
        }
        order.push(page);
        let guard = p.fetch(page).unwrap();
        let rid = RecordId { page, slot: 0 };
        assert_eq!(
            guard.read().get(rid).unwrap(),
            model[index].as_ref().map(|x: &[u8; 4]| x.as_slice())
        );
        match seed % 5 {
            0 => {
                assert_eq!(guard.delete(rid).unwrap(), model[index].take().is_some());
            }
            1 if model[index].is_none() => {
                assert_eq!(guard.insert(&step.to_le_bytes()).unwrap(), rid);
                model[index] = Some(step.to_le_bytes());
            }
            2 => p.flush_page(page).unwrap(),
            _ => {}
        }
        assert_eq!(p.resident_count(), order.len());
        for &id in &order {
            assert!(p.contains(id));
        }
        assert_eq!(p.stats().hits, hits);
        assert_eq!(p.stats().reads, u64::from(step) + 1 - hits);
    }
    p.sync().unwrap();
    drop(p);
    let mut disk = DiskManager::open(&t.0).unwrap();
    for (i, expected) in model.iter().enumerate() {
        let page = PageId(i as u32 + 1);
        assert_eq!(
            disk.read(page)
                .unwrap()
                .get(RecordId { page, slot: 0 })
                .unwrap(),
            expected.as_ref().map(|x| x.as_slice())
        );
    }
}

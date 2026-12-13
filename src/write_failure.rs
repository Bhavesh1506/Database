use super::*;
#[path = "../tests/common/mod.rs"]
mod common;

#[test]
fn failed_extension_preserves_clean_mapping() {
    let t = common::Temp::new();
    let mut disk = DiskManager::create(&t.0).unwrap();
    disk.allocate().unwrap();
    disk.use_read_only_handle(&t.0).unwrap();
    let pool = BufferPoolManager::new(disk, 1).unwrap();
    drop(pool.fetch(PageId(1)).unwrap());
    assert!(matches!(pool.allocate(), Err(Error::Io(_))));
    assert_eq!(pool.page_count(), 1);
    assert_eq!(pool.stats().allocations, 0);
    assert_eq!(pool.stats().evictions, 0);
    drop(pool.fetch(PageId(1)).unwrap());
    assert_eq!(pool.stats().hits, 1);
}

#[test]
fn read_only_handle_blocks_writeback_without_losing_frame() {
    let t = common::Temp::new();
    let mut disk = DiskManager::create(&t.0).unwrap();
    disk.allocate().unwrap();
    disk.allocate().unwrap();
    // Keep Phase 1's metadata, but replace its handle before handing it to the pool.
    disk.use_read_only_handle(&t.0).unwrap();
    let pool = BufferPoolManager::new(disk, 1).unwrap();
    let id = pool.fetch(PageId(1)).unwrap().insert(b"unsaved").unwrap();
    assert!(matches!(pool.fetch(PageId(2)), Err(Error::Io(_))));
    assert!(matches!(pool.allocate(), Err(Error::Io(_))));
    assert!(matches!(pool.flush_all(), Err(Error::Io(_))));
    assert!(matches!(pool.sync(), Err(Error::Io(_))));
    assert_eq!(pool.stats().writes, 0);
    assert_eq!(pool.stats().evictions, 0);
    assert_eq!(pool.page_count(), 2);
    assert!(!pool.contains(PageId(2)));
    assert_eq!(
        pool.fetch(id.page).unwrap().read().get(id).unwrap(),
        Some(b"unsaved".as_slice())
    );
    pool.state.borrow_mut().disk = DiskManager::open(&t.0).unwrap();
    drop(pool.fetch(PageId(2)).unwrap());
    assert_eq!(pool.stats().writes, 1);
    assert_eq!(pool.stats().evictions, 1);
    assert_eq!(
        pool.fetch(id.page).unwrap().read().get(id).unwrap(),
        Some(b"unsaved".as_slice())
    );
}

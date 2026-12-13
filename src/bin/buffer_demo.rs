use stratadb::{BufferPoolManager, DiskManager, Error, PageId, Result};

fn main() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "stratadb-buffer-{}-{}.strata",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    println!("Creating {}", path.display());
    let mut disk = DiskManager::create(&path)?;
    disk.allocate()?;
    disk.allocate()?;
    let pool = BufferPoolManager::new(disk, 1)?;
    let page = pool.fetch(PageId(1))?;
    let id = page.insert(b"buffered")?;
    println!("Miss and insert: {:?}", pool.stats());
    let again = pool.fetch(id.page)?;
    println!("Hit, {} pins: {:?}", again.pin_count(), pool.stats());
    drop((page, again));
    drop(pool.fetch(PageId(2))?);
    println!("Evict dirty page 1: {:?}", pool.stats());
    let saved = pool.fetch(id.page)?;
    if saved.read().get(id)? != Some(b"buffered".as_slice()) {
        return Err(Error::Corrupt("buffer demo round trip"));
    }
    println!("Reloaded 'buffered': {:?}", pool.stats());
    pool.sync()
}

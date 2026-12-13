#![forbid(unsafe_code)]
use stratadb::{DiskManager, Error, Result};

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!(
                "stratadb-demo-{}-{}.strata",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ))
        });
    println!("Creating {}", path.display());
    let records: [&[u8]; 2] = [b"Rust", &[0, 255, 42]];
    let mut db = DiskManager::create(&path)?;
    let mut page = db.allocate()?;
    let ids = [page.insert(records[0])?, page.insert(records[1])?];
    db.write(&page)?;
    db.sync()?;
    drop(db);

    let mut reopened = DiskManager::open(&path)?;
    let saved = reopened.read(page.id())?;
    for (id, expected) in ids.into_iter().zip(records) {
        let bytes = saved
            .get(id)?
            .ok_or(Error::Corrupt("missing demo record"))?;
        if bytes != expected {
            return Err(Error::Corrupt("demo round trip failed"));
        }
        println!("Reopened page {} slot {} = {bytes:?}", id.page.0, id.slot);
    }
    Ok(())
}

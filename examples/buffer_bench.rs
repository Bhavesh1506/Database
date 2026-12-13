//! Run with cargo run --release --example buffer_bench
use std::{path::Path, time::Instant};
use stratadb::{BufferPoolManager, DiskManager, Error, PageId, RecordId, Result, SlottedPage};
#[path = "../tests/common/mod.rs"]
mod common;

const PAGES: u32 = 128;
const OPS: usize = 4096;

fn trace(name: &str) -> Vec<PageId> {
    let mut seed = 0x5eed_u32;
    (0..OPS as u32)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let r = seed >> 8;
            let index = match name {
                "repeat" => i % 4,
                "scan" => i % PAGES,
                "random" => r % PAGES,
                "mixed" if i % 10 == 9 => 8 + r % (PAGES - 8),
                "mixed" => r % 8,
                _ => unreachable!(),
            };
            PageId(index + 1)
        })
        .collect()
}

fn check(page: &SlottedPage, id: PageId) -> Result<()> {
    if page.get(RecordId { page: id, slot: 0 })? != Some(id.0.to_le_bytes().as_slice()) {
        return Err(Error::Corrupt("benchmark record mismatch"));
    }
    Ok(())
}

fn sample(path: &Path, ids: &[PageId], cap: usize, round: usize, name: &str) -> Result<()> {
    let mut disk = DiskManager::open(path)?;
    if cap == 0 {
        let mut reads = 0;
        let start = Instant::now();
        for &id in ids {
            check(&disk.read(id)?, id)?;
            reads += 1;
        }
        let ns = start.elapsed().as_nanos();
        println!("{name},{round},direct,{ns},,,{reads},0,0");
    } else {
        let pool = BufferPoolManager::new(disk, cap)?;
        let start = Instant::now();
        for &id in ids {
            check(&pool.fetch(id)?.read(), id)?;
        }
        let ns = start.elapsed().as_nanos();
        let s = pool.stats();
        assert_eq!(s.hits + s.misses, ids.len() as u64);
        assert_eq!(s.reads, s.misses);
        assert_eq!(s.writes, 0);
        println!(
            "{name},{round},{cap},{ns},{},{},{},{},{}",
            s.hits, s.misses, s.reads, s.writes, s.evictions
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let t = common::Temp::new();
    let mut disk = DiskManager::create(&t.0)?;
    for _ in 0..PAGES {
        let mut page = disk.allocate()?;
        page.insert(&page.id().0.to_le_bytes())?;
        disk.write(&page)?;
    }
    disk.sync()?;
    drop(disk);
    println!("workload,round,frames,ns,hits,misses,reads,writes,evictions");
    for name in ["repeat", "scan", "random", "mixed"] {
        let ids = trace(name);
        let mut modes = [0, 4, 32, 128];
        // Round zero warms up each mode. Rotate to vary the starting mode.
        for round in 0..=5 {
            for cap in modes {
                sample(&t.0, &ids, cap, round, name)?;
            }
            modes.rotate_left(1);
        }
    }
    Ok(())
}

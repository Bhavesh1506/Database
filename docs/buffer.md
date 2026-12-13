# Buffer pool contract

[Implementation](../src/buffer.rs) · [Decision](adr/0002-buffer-pool.md) · [Integration tests](../tests/buffer.rs) · [Write failure test](../src/write_failure.rs)

## API

```rust
use stratadb::{BufferPoolManager, DiskManager, Result};

fn store(disk: DiskManager) -> Result<()> {
    let pool = BufferPoolManager::new(disk, 8)?;
    let page = pool.allocate()?;
    let record = page.insert(b"hello")?;
    let duplicate = pool.fetch(record.page)?;
    assert_eq!(duplicate.pin_count(), 2);
    assert_eq!(duplicate.read().get(record)?, Some(b"hello".as_slice()));
    pool.sync()
}
```

- new takes ownership of the disk handle. Use only one manager for the file. No external changes or file locking are supported. Capacity is a positive count of frames bounded by the u32 page ID space. Storage grows on demand. capacity, page_count, resident_count and contains inspect the pool without fetching.
- fetch validates the ID against allocated data pages. allocate asks Phase 1 to create an empty page and returns it clean. Both return pinned guards. Drop guards to release pins. A guard can read, insert, delete, compact or flush. Scope the read view to end before editing.
- flush_page writes a dirty resident page. An allocated nonresident or clean page is a successful no-op. A nonexistent ID is an error. flush_all visits frames in index order and stops at the first error. Earlier successful writes stay clean. Both operations permit pinned pages. sync calls flush_all then DiskManager::sync. If the OS sync fails, retry sync after diagnosing the error. Clean means written to the file interface, with no power-loss guarantee.
- Call sync before dropping the pool. Drop makes a best-effort flush without OS sync. A failed final flush can lose dirty data and produces a stderr warning. A failed explicit operation leaves the manager available for inspection. Real file errors may have partially changed the file, so assess storage integrity before retrying.

## Invariants

1. Each page ID maps to exactly one resident frame when cached, and each resident frame has one mapping and one LRU entry. Frame count never exceeds capacity. A staged read and temporary codec arrays are outside the resident frame count.
2. Only DiskManager reads and allocations can install pages. Phase 1 validates metadata and page bytes. A guard cannot replace a page or change its identity. Invalid requests do not touch LRU or counters.
3. Each guard contributes exactly one pin, with one permanent pool reference excluded. There is no public decrement operation. Multiple requests share the same frame. Pinned frames are ineligible for eviction. A miss or allocation with no eligible frame returns AllPinned before disk I/O. A hit still succeeds.
4. Successful fetches and allocations become most recent. Full pools evict the least recently accessed unpinned frame. Flushing, reading an existing guard, unpinning and failed replacements leave the order alone.
5. A successful insert, actual deletion or explicit compaction marks a page dirty. Compaction is conservatively tracked even when bytes already happen to be packed. Reads, failed edits and absent deletions leave the flag unchanged. Only successful write-back clears it. Clean eviction skips writing.
6. Mapping replacement follows successful I/O. Failure to load a page preserves the victim. Failure to write it preserves the dirty flag, old mapping and bytes. Allocation checks room before extending the file. File-level operations are separate and have no rollback.

## Counter definitions

stats returns a snapshot of saturating u64 counters. Valid fetch requests count as hits or misses at lookup, including misses that later fail. Reads count successfully validated DiskManager reads, including staged reads discarded after failed write-back. Writes count successful dirty page writes. Allocations separately count successful DiskManager::allocate calls, each of which creates a page and updates metadata. Evictions count completed replacements. OS sync, metadata I/O and physical device operations are outside these read/write counters.

# Architecture at Phase 3

One library crate serves the direct disk, buffered and relational demos. The public API is re-exported by [lib.rs](../src/lib.rs). Private modules separate responsibilities.

| Module | Owns |
|---|---|
| [database](../src/database.rs) | Database API, bootstrap, table lookup, manager lifetime |
| [catalog](../src/catalog.rs) | Table descriptors and persistent column definitions |
| [row](../src/row.rs) | Typed values, immutable validated schemas, bounded row codec |
| [heap](../src/heap.rs) | Page directory, space reuse, generations, point access and scans |
| [buffer](../src/buffer.rs) | DiskManager ownership, bounded frames, page table, LRU, pin guards, dirty tracking and statistics |
| [disk](../src/disk.rs) | File handle, allocation count, page addressing, full reads/writes, sync |
| [page](../src/page.rs) | Validated 4096-byte images, records, directory and compaction |
| [format](../src/format.rs) | Header codec, integer encoding and checksums |

## Relational API

Database owns one buffer pool and the reconstructed catalog of HeapTable objects. No page guards escape to relational callers. [ADR 0003](adr/0003-heaps.md) explains the [relational format](relational-format.md) and the placement and identity choices.

| Call | Behavior |
|---|---|
| Database::create(path, frames), Database::open(path, frames) | Exclusive creation or validated reopen. Opening checks every page and row through the pool and rebuilds the directory. |
| create_table(name, schema) | Returns a persistent TableId after appending an initialized descriptor. |
| tables(), table_named(name), table(id) | Inspect names, IDs and immutable schemas. A missing name gives None. An unknown table ID gives UnknownTable. |
| insert(table, values) | Validates and encodes a row, picks a page or allocates a new one, then returns a RowId. |
| get(table, id) | Returns an owned row or None for a deleted, absent or stale slot. |
| update(table, id, values), delete(table, id) | Return true for a change and false for a stale or missing row. Update keeps its ID and may fail with Full. |
| scan(table) | Returns an iterator of Result pairs containing a RowId and an owned Row. It decodes one page at a time, releases its guard before yielding and stops after the first error. |
| flush(), sync(), close() | Write dirty pages, flush plus OS sync, or sync and consume the handle respectively. |
| stats(), page_count() | Buffer counters including bootstrap and data page count including descriptor pages. |

Row IDs are file-local. The supplied table, ID owner and page directory must agree. Slot zero and generation zero are invalid. Only a matching generation is live. The API cannot recognize an ID copied from a different database that happens to match all fields. A scan borrows the database immutably so concurrent edits through that handle cannot occur. Even two interleaved scans can share one frame. Catalog and directory memory scale with schema and page counts. Scan output buffering is bounded by one decoded page per iterator.

## Errors and persistence

Validation happens before allocating a new page or overwriting a record. New pages are fully populated in memory before append. A descriptor or heap directory entry is published in memory after allocation succeeds. A rejected insertion on an existing page may leave a skipped generation, which cannot make an old ID live. Same-length replacement edits the existing bytes. A failed resize leaves the original page unchanged. Deletion clears a slot and its payload and updates the space estimate. Table pages are never returned to the file.

Database operations can cause eviction and write older changes. Successful return can leave dirty pages in memory. Use sync before close if you need to retain the handle on error. A failed explicit write-back keeps the affected cached page dirty. A failed sync does not undo file writes. Close consumes the handle even on failure and the pool attempts a best-effort flush on drop. File creation or an append interrupted during the page or header write can leave an incomplete file, an uncounted trailing block or corrupt metadata. Stop using the file after a real I/O failure and inspect a copy. Opening rejects inconsistent lengths or invalid pages. No automatic truncation, transaction rollback or crash repair is attempted.

## Storage foundation

For direct buffered access, move a DiskManager into BufferPoolManager. Fetch or allocate a guard, read or edit through the guard, then release it. The pool writes dirty pages on eviction or explicit flush. Call sync before close. Read the [buffer contract and invariants](buffer.md) and [ADR 0002](adr/0002-buffer-pool.md).

Direct Phase 1 access remains available. The caller creates or opens a DiskManager, allocates or reads an owned SlottedPage, edits it, writes it explicitly, then requests sync when needed. A page has no file handle. Dropping a directly edited page loses unwritten changes. Use one manager per file and one current copy per page. IDs are local to a file. The direct API checks numeric IDs but cannot detect a stale copy or a page from another file with a matching ID. There is no locking.

Allocation appends a complete empty page before updating the header count. The two writes are separate. A failed write can leave partial data or mismatched metadata. Stop using the file after a write error and inspect it before reuse. Opening rejects length mismatches. sync_all requests OS synchronization of file data and metadata. No guarantee covers a process crash, OS crash or power loss.

## Planned boundaries

Future SQL parsing and binding would feed execution. Execution could use the existing catalog and heap alongside a future index. Transactions and recovery require new visibility and write-ordering rules. None of these later layers is implemented.

See [ADR 0001](adr/0001-pages.md) for the unchanged disk format decision. Keep future compatibility decisions in new ADRs.

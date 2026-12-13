# Architecture at Phase 1

One library crate and one demo binary keep the disk boundary small. The public API is re-exported by [lib.rs](../src/lib.rs). Private modules separate responsibilities.

| Module | Owns |
|---|---|
| [disk](../src/disk.rs) | File handle, allocation count, page addressing, full reads/writes, sync |
| [page](../src/page.rs) | Validated 4096-byte images, records, directory and compaction |
| [format](../src/format.rs) | Header codec, integer encoding and checksums |

The caller creates or opens a DiskManager, allocates or reads an owned SlottedPage, edits it, writes it explicitly, then requests sync when needed. A page has no file handle. Dropping an edited page loses unwritten changes. Use one manager per file and one current copy per page. IDs are local to a file. The API checks numeric IDs but cannot detect a stale copy or a page from another file with a matching ID. There is no locking.

Allocation appends a complete empty page before updating the header count. The two writes are separate. A failed write can leave partial data or mismatched metadata. Stop using the file after a write error and inspect it before reuse. Opening rejects length mismatches. sync_all requests OS synchronization of file data and metadata. No guarantee covers a process crash, OS crash or power loss.

## Planned boundaries

SQL parsing and binding will feed execution. Execution will use catalog, heap and index interfaces. Those will access pages through a bounded buffer pool above disk. Transactions and recovery will coordinate visibility and write ordering through explicit interfaces. These are design boundaries only. No future modules are compiled yet.

See [ADR 0001](adr/0001-pages.md). Review the ownership of mutable pages and the lifetime of borrowed records together before choosing a buffer API. Keep future compatibility decisions in new ADRs.

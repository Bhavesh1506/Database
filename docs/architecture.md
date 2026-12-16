# Architecture at Phase 10

One library crate serves the direct disk, buffered and relational demos. The public API is re-exported by [lib.rs](../src/lib.rs). Private modules separate responsibilities.

| Module | Owns |
|---|---|
| [shared](../src/shared.rs) | OS owner lifetime, FIFO session admission, private workers and failure handling |
| [transactions](../src/database/transactions.rs) | Session lifecycle, statement savepoints and rollback |
| [WAL](../src/disk/wal.rs) | Database identity, publication, replay and checkpoint |
| [database/indexes](../src/database/indexes.rs) | Catalog reconstruction, uniqueness checks, maintenance, row resolution and index lifecycle |
| [index](../src/index/mod.rs) | Versioned keys, branch and leaf records, [edits](../src/index/edit.rs), [cursor](../src/index/scan.rs) and [validation](../src/index/check.rs) |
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
| flush(), sync(), close() | Stage dirty pages, synchronize committed storage, or roll back active work and close. |
| stats(), page_count() | Buffer counters including bootstrap and data page count including descriptor pages. |

Row IDs are file-local. The supplied table, ID owner and page directory must agree. Slot zero and generation zero are invalid. Only a matching generation is live. The API cannot recognize an ID copied from a different database that happens to match all fields. A scan borrows the database immutably so concurrent edits through that handle cannot occur. Even two interleaved scans can share one frame. Catalog and directory memory scale with schema and page counts. Scan output buffering is bounded by one decoded page per iterator.

## Errors and persistence

Validation happens before allocating a new page or overwriting a record. New pages are fully populated in memory before staging. A descriptor or heap directory entry is published in memory after allocation succeeds. A rejected insertion restores the previous generation. Same-length replacement edits the existing bytes. A failed direct resize leaves the original page unchanged. SQL can relocate a growing tuple within its statement savepoint. Deletion clears a slot and its payload and updates the space estimate. Table pages are never returned to the file.

All relational mutations, including direct Rust calls, use the [transaction protocol](wal.md). BEGIN saves the catalog. Each statement stages its allocation count and encoded pages below the buffer pool. Eviction and Drop cannot publish them. A failed statement restores its snapshot and invalidates frames. Autocommit wraps individual mutations. COMMIT writes and synchronizes a private log, publishes it, installs the committed images, synchronizes the database and checkpoints. Open performs redo before catalog validation. See [the failure model](adr/0008-wal.md).

## Storage foundation

For direct buffered access, move a DiskManager into BufferPoolManager. Fetch or allocate a guard, read or edit through the guard, then release it. The pool writes dirty pages on eviction or explicit flush. Call sync before close. Read the [buffer contract and invariants](buffer.md) and [ADR 0002](adr/0002-buffer-pool.md).

Direct Phase 1 access remains available. The caller creates or opens a DiskManager, allocates or reads an owned SlottedPage, edits it, writes it explicitly, then requests sync when needed. A page has no file handle. Dropping a directly edited page loses unwritten changes. Use one manager per file and one current copy per page. IDs are local to a file. The direct API checks numeric IDs but cannot detect a stale copy or a page from another file with a matching ID. There is no locking.

Allocation appends a complete empty page before updating the header count. The two writes are separate. A failed write can leave partial data or mismatched metadata. Stop using the file after a write error and inspect it before reuse. Opening rejects length mismatches. sync_all requests OS synchronization of file data and metadata. No guarantee covers a process crash, OS crash or power loss.

## Persistent indexes

The database coordinates the independent heap and tree modules. Both borrow the same buffer pool. Tree nodes store logical key bytes and generation-protected physical references. Index results always fetch the live row through the heap and recheck its value. The index never owns a second copy of the full row. See [ADR 0004](adr/0004-bplus-tree.md) and [the index format](index-format.md).

| Database method | Contract |
|---|---|
| create_index(table, name, column_name, unique) | Returns IndexId. Builds from a heap scan, including an empty table. Names are database-wide. |
| list_indexes(), index(id), index_named(name) | Inspect table, column, uniqueness, root and key version. |
| index_lookup(id, &value) | Iterator of fallible (RowId, Row) pairs for all equal keys. |
| index_range_scan(id, lower, upper) | Ascending iterator over Bound<&Value> bounds. Unbounded at both ends visits the whole tree. |
| validate_index(id) | Checks structure and returns height, node counts, entry payload occupancy and event counters. Counters start at zero on reopen or a fresh build. |
| verify_index(id) | Adds heap count and per-entry generation and value checks. Called at open. |
| describe_index(id, writer) | Streams a validated text tree with separators and leaf links. |
| rebuild_index(id), drop_index(id) | Rebuild a healthy index under the same ID or retire its descriptor and recycle its pages. |

Keys support integers, exact UTF-8 byte order up to 384 text bytes, booleans and NULL first. Multiple NULLs are allowed in unique indexes. Duplicates use RowId order. Inserts and edits preflight affected keys and check uniqueness. They change the heap first, then delete old and insert new pairs only where the key changed. A rejected heap update leaves every tree untouched. A successful delete removes every associated entry. Changes to unindexed columns never rewrite nodes.

Each tree needs memory for its page ownership set. Traversal uses bounded decoded scratch nodes. A scan holds at most one decoded leaf between requests. A single pool frame suffices, even during splits. Reopening validates all index pages, rescans each indexed heap for cardinality and resolves each entry. Large, poorly clustered indexes can make this expensive.

### Failure boundary

Index creation, retirement, rebuild, root changes, heap edits and catalog writes share the transaction overlay. A statement error restores the previous ownership sets and allocation state, including failed build reservations. A publication error blocks the handle until reopen. Recovery cannot reconstruct lost logs or repair arbitrary pre-existing corruption.

## SQL query pipeline

The [shell](../src/bin/stratadb.rs) owns one Database. [Session](../src/sql/session.rs) borrows it exclusively for SQL calls. Each statement sees the current catalog. The engine adds no persisted SQL state or file format changes.

1. [Lexer](../src/sql/lexer.rs) and [parser](../src/sql/parser.rs) convert a complete input into an [AST](../src/sql/ast.rs) without accessing storage.
2. [Binding](../src/sql/binder.rs) resolves sources, checks expressions and builds [logical operators](../src/sql/logical.rs) over persistent table IDs and positional columns.
3. [Physical planning](../src/sql/physical.rs) selects a source and pushes eligible bounds into the existing B+ tree cursor. The complete predicate remains authoritative.
4. [Execution](../src/sql/execute.rs) streams fallible rows through joins, filters and [expressions](../src/sql/eval.rs). Unordered LIMIT can stop early. Join right inputs, groups, sort keys, results and mutation targets use memory. All mutations pass through Database for generation and index checks.

See the [frontend decision](adr/0005-sql-frontend.md), [execution decision](adr/0006-query-execution.md) and [SQL contract](sql.md).

## Concurrent sessions

[SharedDatabase](concurrency.md) retains the original OS file ownership across worker lifetimes. It runs recovery once before admitting sessions. Each shared read or exclusive write lease gets a thread-local Database. The queue mutex never protects page data. Writers discard their private worker. A clean reader can retain its pool under the [generation checks](adr/0010-reader-reuse.md). Readers have independent read-only file positions and no write-ahead log publisher. The writer exclusively controls commit and checkpoint. See [ADR 0009](adr/0009-concurrency.md). Concurrent writers and MVCC remain out of scope.

See [ADR 0001](adr/0001-pages.md) for the unchanged disk format decision. Keep future compatibility decisions in new ADRs.

## From SQL to a committed page

For the [portfolio workload](../examples/portfolio.sql), parsing produces a statement. A shared session acquires the appropriate FIFO lease before binding names against the validated catalog. A direct Database already owns the file. The planner chooses an index lookup for score id 2. Execution retrieves a heap identity, checks its generation, decodes the typed row through the pool, tests the residual and projects points. [Hash join and Top-K](adr/0011-operators.md) specialize eligible queries.

A writer records a statement savepoint before changing heap and index images. An error restores that boundary. ROLLBACK discards the transaction. COMMIT synchronizes and publishes full-page redo, installs pages, synchronizes the database and checkpoints under exclusive ownership. An uncertain publication fences access until recovery. The next reader checks identity and generation after admission, replacing stale metadata and pages together. No reader cache substitutes for recovery at open.

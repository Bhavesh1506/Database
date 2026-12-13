# Learn Rust by following one record

Start in [demo.rs](../src/bin/demo.rs). Run `cargo run --bin demo -- lesson.strata` with a fresh path. The program verifies two records and leaves the file for inspection. In PowerShell try `Format-Hex -Path lesson.strata -Offset 4096 -Count 32` and then repeat with offset 8185 and count 7.

## How the Rust pieces fit

- **Structs** group related state. [DiskManager](../src/disk.rs) holds a File and a count. [RecordId](../src/lib.rs) groups a PageId and slot. PageId wraps u32 so passing a plain integer to read is a compile-time error.
- **Ownership** determines who releases a resource. The demo's db owns the open file. Calling drop(db) moves the manager into drop and closes the handle. Try using db afterward and the compiler will reject it. The separate page owns its byte array, so page.id() still works. Small IDs implement Copy, so passing one by value leaves the original usable.
- **Borrowing** lets a function use a value without taking ownership. In db.write(&page), the manager needs mutable access to its file cursor but only reads the page. [SlottedPage::insert](../src/page.rs) needs &mut self because it edits the directory and payload. A slice returned by get borrows the page. You cannot compact the page while you still need that slice. After its last use the borrow can end.
- **Byte slices** such as &[u8] describe a borrowed sequence with a length. The first demo value b"Rust" is a reference to four bytes. insert copies them into the page. get returns a view of those bytes without allocating a new vector.
- **Result** represents success or an error. The project alias Result<T> means std::result::Result<T, Error>. The ? in db.allocate()? returns early on error. The From implementation in lib.rs converts standard I/O errors into Error::Io.
- **Option** represents presence or absence. get returns Result<Option<&[u8]>>. Ok(Some(bytes)) is a live record, including an empty one. Ok(None) means a missing or deleted slot. A different page ID produces Err. The demo uses ok_or to treat an absent expected record as a failed round trip.
- **Traits** define shared behavior. Read, Write and Seek bring read_exact, write_all and seek into scope for File. The first two keep going through short transfers or report failure. The bound impl AsRef<Path> lets create accept multiple path representations.
- **File I/O** uses an explicit cursor. DiskManager seeks to the block, transfers the entire array, and exposes sync_all through sync. Only pages already written are included in that request.

## From b"Rust" to disk and back

1. create writes block 0. allocate appends page 1 and updates the count. Its file offset is 4096.
2. The first insert takes four bytes, hex `52 75 73 74`. The page frontier moves from 4096 to 4092. The returned ID is page 1, slot 0.
3. Slot 0 starts at page offset 20, file offset 4116. [format.rs](../src/format.rs) encodes 4092 as `fc 0f` and length 4 as `04 00`. The payload occupies file offsets 8188 through 8191 inclusive.
4. The second insert stores `00 ff 2a` just before the first payload. The frontier becomes 4089. Slot 0 still points to 4092.
5. write computes the page checksum and writes the full block. sync requests file synchronization. The demo drops the manager and opens a new one. The IDs remain in program memory.
6. read checks the block and get uses slot 0 to borrow bytes [4092,4096). The demo compares them with the original and prints decimal `[82, 117, 115, 116]`.

## Exercises

1. Predict the bytes of slot 1 and confirm them with Format-Hex. Hint — start four bytes after slot 0.
2. Add a test in [storage.rs](../tests/storage.rs) that inserts a live empty record, deletes it and checks both get results. Hint — distinguish Some from None.
3. In a scratch example, borrow a record, compact the page, then print the borrowed record. Read the compiler error. Make it compile by changing when you read the record. Hint — consider the last use of a borrow.
4. Test that two consecutive compactions preserve three surviving records after deleting a middle slot. Hint — save their IDs before deleting anything.

## Review questions

- Why is a slot number more useful than a byte offset after compaction?
- What prevents a borrowed slice from becoming stale during mutation?
- Why can a valid checksum and successful sync still leave a multi-page operation incomplete?

## Phase 2 • Follow a cached page

Run `cargo run --bin buffer_demo`. Begin in [buffer_demo.rs](../src/bin/buffer_demo.rs), then follow [buffer.rs](../src/buffer.rs). The Phase 1 [DiskManager](../src/disk.rs) seeks, copies a 4096-byte block and validates it on each read. Repeatedly asking for the same page repeats that work even when the operating system has the file in memory. A buffer pool keeps a bounded number of already validated pages ready to use.

Think of a page ID as the address of data in the file. A frame ID is a position in memory that can hold different pages over time. A pin promises that this position will keep its current page while you use it. A dirty bit tracks whether the in-memory page needs writing. A page can be clean and pinned, or dirty and unpinned.

### Trace the one-frame demo

1. After allocating pages 1 and 2 on disk, the demo moves disk into BufferPoolManager::new. Rust prevents the original variable from being used to edit that file handle behind the pool's back.
2. fetch(PageId(1)) misses the page table. State::target finds room for frame 0. DiskManager::read loads and validates the page. State::install records the mapping. State::pin returns a shared reference-counted handle wrapped in PageGuard.
3. PageGuard::insert calls SlottedPage::insert through the private edit method. It stores the bytes of `buffered` and sets the dirty bit. At this point there has been one read and zero write-backs.
4. The second fetch of page 1 hits frame 0. Both guards see the same changes. The reference count is three, including the pool's own reference, so there are two pins. Dropping both guards makes frame 0 eligible again.
5. Fetching page 2 requires eviction. After validating the incoming page, State::write_back uses DiskManager::write to encode and write page 1. Only then can frame 0 hold page 2. This operation writes a page without committing a transaction.
6. The demo drops page 2's guard. Fetching page 1 evicts clean page 2 without writing it. SlottedPage::get checks the saved record. Final counters are one hit, three misses, two evictions, three reads and one write. sync flushes any remaining dirty pages and requests OS synchronization.

### How LRU chooses

Least recently used (LRU) ranks frames by the most recent successful fetch or allocation. With two frames, fetching A, B, A leaves the order B, A from oldest to newest. Fetch C and B leaves. If B is pinned, A leaves instead. If both are pinned the request returns AllPinned. Releasing a pin does not move the frame to the back.

### Rust ownership, lifetimes and RAII

In `PageGuard<'pool>`, the lifetime says the pool must remain alive while the guard is in use. The guard owns an Rc pointing to the frame. Cloning an Rc adds a shared owner without copying the page. RAII means tying resource release to the lifetime of an owning value. Rust drops the Rc at scope exit, including an early return via `?`. This is how the guard releases its pin without a manual unpin call.

The shared reference `&self` allows two guards on one page. RefCell checks at runtime that a writer has exclusive access to the bytes. A read view returned by read keeps a shared borrow active until it drops. An overlapping insert returns PageBorrowed. Drop the view before editing. Keep the guard alive while using a borrowed record slice, or copy the bytes into a Vec if you need them after unpinning.

### Exercises

1. Change the demo's capacity to two. Predict the counters before and after sync, then print both snapshots. Hint — a dirty page can stay resident.
2. Keep the second guard alive during the page 2 fetch. Check the returned error. Hint — count pins and eligible frames separately.
3. Hold a read view from one guard and insert through the other. Handle the error, release the view and retry. Hint — a Ref value implements Drop.
4. Reproduce the [read experiment](benchmarks/phase2.md) with a 16-frame mode. Predict how the scan and mixed traces differ before running it.

### Interview questions

- Why does a cache hit still save work when the OS already has the file cached?
- How can a dirty frame be eligible for eviction without losing its changes?
- Why must a failed write leave the old mapping in place?
- How would exposing an unrestricted mutable page reference let a caller break the page table?

## Phase 3 • From a table to bytes

Run `cargo run --bin relational_demo` and open [relational_demo.rs](../src/bin/relational_demo.rs). A **table** is the logical collection you address by name or ID. Its **schema** tells you each column's name, type and whether a value can be missing. A **row** supplies those values in order. A **catalog** remembers the definitions so reopening the file needs no caller-provided schema.

A **heap file** stores rows wherever space is available. It has no sorting key. In StrataDB the tables share one physical file. Pages from different tables may alternate. HeapTable keeps a list of its pages and how much space a new record could use in each. The physical address of a row can stay the same while other rows move during compaction.

### Follow Ada through the demo

1. [Database::create_table](../src/database.rs) uses [Table::encode](../src/catalog.rs) to write the users definition to page 1 and notes to page 2. These descriptor pages are the persistent catalog. The users ID is TableId(1).
2. The demo supplies `[Int(7), String("Ada".into()), Bool(true)]`. [Value](../src/row.rs) is a Rust enum. Unlike a struct with three independent fields, each Value selects exactly one variant. The match in Schema::encode considers the pair of declared type and actual variant. An integer supplied for text returns an error.
3. The row codec writes the following 20 bytes. Read from left to right.

```text
01 03 00                     version 1, three columns
01 07 00 00 00 00 00 00 00  integer tag and little-endian 7
02 03 00 41 64 61            text tag, byte length 3, Ada
03 01                        boolean tag and true
```

   In the second user the missing name is one byte, hex 82. It is the text tag 02 with its top bit set. Empty text would be 02 00 00. A missing name is distinct from a missing row.
4. [Database::insert](../src/database.rs) calls [HeapTable::insert](../src/heap.rs). There are no user pages yet. The heap requests a page with two initial records through [BufferPoolManager::allocate_records](../src/buffer.rs). [DiskManager::allocate_records](../src/disk.rs) builds a [SlottedPage](../src/page.rs), inserts the 16-byte heap header in slot 0, then a 12-byte owner and generation prefix plus the 20-byte row in slot 1. It writes the checksummed block and updates the count.
5. The first row's ID refers to table 1, page 3, slot 1, generation 1. Its record starts at 4096 − 16 − 32 = 4048 inside page 3. The encoded values start at file offset 3 × 4096 + 4048 + 12 = 16348. After the demo completes, use `Format-Hex -Path <printed-file> -Offset 16348 -Count 20` in PowerShell with the actual quoted path.
6. Closing flushes changes and requests sync. Database::open calls load to reconstruct schemas and page ownership. Database::get looks up the heap, fetches page 3, checks the owner, slot and generation, and calls Schema::decode. You receive owned Rust values that remain usable after the guard drops.

### Why a generation matters

Delete Ada and her slot becomes free. A later insert can reuse page 3, slot 1. The page gives the new row a higher generation. The old ID now yields Ok(None) even after reopening. Updating Ada while she is live keeps the original ID. A larger replacement must fit on that same page.

### Iterators and errors

Calling db.scan(table)? checks the table first. The iterator can still encounter a read error later. The demo uses try_fold to add one for each successful item and return the first error. A plain count would also count an error item. The iterator owns decoded rows from just one page at a time and releases the page pin before giving you a row. A for loop can also use `let (id, row) = item?;` to propagate an error.

### Exercises

1. Change Ada's name to an empty string, then to NULL. Predict the payload sizes before inspecting the bytes. Hint — the encoded record starts at a different offset when its length changes.
2. Insert and delete a user, then reuse its slot. Save both IDs, reopen, and compare get results. Hint — inspect the generation as well as the slot.
3. Fill a page and try growing a row beyond available space. Verify its old value after Full. Hint — [the relational tests](../tests/relational.rs) include an example.
4. Rewrite the demo's count with a for loop that stops on the first error. Hint — propagate both the result of scan and each yielded result.

### Interview questions

- Why can the same physical slot legitimately hold two different rows at different times?
- What are the startup and memory costs of reconstructing a page directory?
- What prevents two interleaved scans from exhausting a one-frame cache?
- Why would updating a future indexed column require work even when RowId stays stable?

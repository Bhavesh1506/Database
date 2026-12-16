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

## Phase 4 • Finding every row with batch 42

Run `cargo run --bin index_demo -- --tree`. The [demo](../src/bin/index_demo.rs) stores 2000 parts, repeating batch numbers 0 through 499 four times. Each heap page holds rows with many different batch values. Without a separate index, proving you found all the parts in batch 42 takes a complete table scan.

### B-tree or B+ tree?

Both keep their search paths balanced. A conventional B-tree may store the desired record or reference in an internal node. In our B+ tree every searchable reference lives at a leaf. Internal nodes guide the search. Their separators are copies of subtree minima. The leaves link to their right neighbors so an ascending query can continue without restarting at the root.

Fanout is the number of children of a branch. For integer keys each branch entry takes 29 bytes. A node has 4058 entry bytes and can hold up to 139 children. Integer leaves can hold 162 pairs. Even half-full nodes can reach many thousands of rows in three levels. For average fanout F and N entries, root-to-leaf page visits grow roughly as log base F of N. Node decoding itself touches a bounded page, then partition_point or binary_search_by searches the ordered entries. A range also pays for the leaves it visits and the matching heap rows it resolves.

### Follow the actual demo

1. [Database::create_index](../src/database/indexes.rs) reserves a descriptor and scans the populated heap. It inserts one pair for each record. There are four equal logical keys for batch 42, distinguished by RowId. A unique index on batch would reject this build.
2. [Tree::key](../src/index/mod.rs) turns 42 into tag 01 and the bytes `80 00 00 00 00 00 00 2A`. Flipping the sign bit puts negative integers before nonnegative ones. Most-significant byte first makes byte comparisons agree with numeric order. Text uses raw UTF-8. The value NULL sorts first. An unbounded endpoint means something different from the key NULL.
3. In the demo's printed tree after reopen, branch 25 contains minimum keys 41 and 61 pointing to leaves 30 and 37. For 42, [Tree::cursor](../src/index/scan.rs) descends through 41 and uses binary search in leaf 30 to skip smaller keys. When the requested key equals a separator, an earlier leaf may also hold that key. Starting just before equal minima handles this case.
4. index_lookup sets both ends to Included(42). The cursor follows leaf links until a larger key appears. Database::resolve checks each RowId against the heap and confirms that the row still encodes the expected key. This prevents a deleted slot reused by a different generation from returning an unrelated record.
5. The demo changes one key to 999 and deletes another matching row. The first edit removes a pair and inserts its replacement. The deletion removes a pair. After reopening, the index and a heap scan both return two matches. The descriptor stores the root page number, so opening does not have to guess which page is the root.

### Splitting, borrowing and merging

When an insertion exceeds the byte budget, [Tree::change](../src/index/edit.rs) divides the entries near the byte midpoint. A new right leaf inherits the original next pointer and the left leaf points to it. The parent gets both minima. A full parent splits in turn. Splitting the root adds a level and records a new root ID.

Deletion may bring a node below its minimum size. Combine it with a neighbor in memory. When the contents fit on one page, merge them, remove the extra parent entry and mark the spare node reusable. Otherwise redistribute the entries near the midpoint. This is borrowing several entries at once. A root with one child contracts by one level. When keys have variable length, deleting the first key can replace a short separator with a long one, so even a deletion can split an ancestor.

### Rust details

Pair derives Ord. Rust compares its fields in declaration order, first the encoded bytes, then RowId. The tree comparison and the serialized key length are independent. The saved path owns decoded nodes, unlike a stack of borrowed page guards. Dropping each guard before the next fetch allows an entire split with one frame. A cursor borrows the database, owns its bounds and moves entries out of one leaf using IntoIter. Rust prevents mutable updates during the scan.

```rust
use std::ops::Bound::{Included, Excluded};
use stratadb::{Database, IndexId, Result, Value::Int};

fn batches(db: &Database, index: IndexId) -> Result<()> {
    for item in db.index_range_scan(index, Included(&Int(41)), Excluded(&Int(44)))? {
        let (id, row) = item?;
        println!("{id:?} {row:?}");
    }
    Ok(())
}
```

### Exercises

1. Change the upper endpoint to Included(44). Predict the row count before running the demo. Hint — each original batch appears four times.
2. Insert 163 distinct integer keys into an initially empty index. Print the tree before and after the last insertion. Hint — compare 25 bytes per leaf entry with 4058 available bytes.
3. Run `cargo test --test index redistribute_then_merge_and_recycle`. Trace the change in leaf count and explain why the first underflow needs redistribution.
4. Change only a label and check the write counter after sync. Hint — the key remains unchanged, but the heap page still changes.

### Interview questions

- Why does a high-fanout tree reduce page visits even though each node requires more work to decode?
- How can starting at an equal minimum lose duplicates?
- What can structural validation prove if every leaf still points at the wrong row generation?
- Why might a large ordered index range be slower than a heap scan on a randomly arranged table?

## Phases 5 and 6 • From a question to two names

Run the [school script and open its shell](sql.md). Try both lines below.

```sql
EXPLAIN SELECT name FROM students WHERE score >= 90 AND active ORDER BY name;
SELECT name FROM students WHERE score >= 90 AND active ORDER BY name;
```

1. [Lexical analysis](../src/sql/lexer.rs) turns characters into words, symbols and numbers. The sequence starts with select, name, from, students, where, score, a single >= token and 90. Byte positions let a diagnostic point into UTF-8 input.
2. [Recursive descent](../src/sql/parser.rs) follows SELECT clauses. The Pratt loop uses precedence to build the abstract syntax tree AND(Ge(score, 90), active). Rust's Box stores each recursive child indirectly so Expr has a finite size.
3. [Binding](../src/sql/binder.rs) changes Expr&lt;Name&gt; into Expr&lt;usize&gt;. In a fresh example students is TableId(2). Name, score and active occupy slots 1, 3 and 4. The comparison produces a boolean that AND can combine with active. The generic argument makes the difference between a name and a resolved position visible to the compiler.
4. The [logical plan](../src/sql/logical.rs) describes relational algebra. Scan supplies rows, selection filters them, projection keeps name and sorting orders the output. The [physical plan](../src/sql/physical.rs) chooses how to retrieve candidates. In this run it printed `IndexRange(IndexId(7), Included(Int(90)), Unbounded) -> ResidualFilter -> Project -> Sort`.
5. The [storage engine](../src/database/indexes.rs) supplies an ordered [cursor](../src/index/scan.rs). It searches the by_score tree from root page 8 on the fresh example, using buffered pages. The buffer pool can satisfy a request from a resident frame or load it from disk. Each matching key leads to a generation-checked heap row. A range scan can return several rows with the same score.
6. The [query engine](../src/sql/execute.rs) pulls owned rows. Iterator next returns None at the end, Some(Err(...)) on failure or Some(Ok(row)) for data. The residual test keeps only TRUE. At the script's first EXPLAIN the scores 94 and 97 qualify. After the script the inactive row has been deleted. Both times the name sort yields Ada then Lin. Try moving the SELECT just after UPDATE to see why a score of 90 alone is insufficient.

The script also joins students to departments. The equality join can hash department keys and probe for each student. The nested-loop fallback compares each student with every buffered department. Two matching department rows would yield two output rows for that student. Grouping then collects matches by department name. The Languages group has two students but only one known score. COUNT(*) gives 2, COUNT(score) gives 1 and AVG(score) gives 90/1. A missing score compared with 90 gives UNKNOWN. IS NULL explicitly finds it.

### Exercises

1. Compare EXPLAIN before and after dropping by_score on a disposable copy. Check that the ordered names stay the same.
2. Change the predicate to score >= 90 OR score IS NULL. Predict the access path and names before running it.
3. Add a test in [sql.rs](../tests/sql.rs) for swapping two integer columns in one UPDATE. Verify that both assignments read the old values.

### Interview questions

- Why can pushing one branch of OR into an index lose answers?
- Why does a full sort delay the first result even with LIMIT 1?
- Which borrow ends between collecting update targets and changing the heap? What could go wrong if a key changed under a live cursor?

## Phases 7 and 8 • Following a transfer through a crash

Build the shell with `cargo build --bin stratadb` and run `python examples/bank.py`. Read [the SQL](../examples/bank.sql) alongside the output. Each account starts with 50. Moving 10 gives 40 and 60. The sum should stay 100.

### Four properties to reason about

- **Atomicity** means both balance changes take effect together. A statement savepoint is smaller than a transaction. A duplicate in the second VALUES row removes the first insert too, while earlier successful statements in the transaction remain visible. Without BEGIN each mutation has its own implicit commit, so two standalone UPDATEs can leave a half-transfer.
- **Consistency** combines engine invariants, such as a unique account ID, with application rules. The application must check that each UPDATE affected exactly one account and roll back otherwise. SQL alone cannot infer that requirement.
- **Isolation** here comes from one owner executing serially. It reads its own staged changes. There are no simultaneous snapshots.
- **Durability** depends on the write ordering, filesystem and device. The [test contract](wal.md) covers process exits. A hardware power cut exercises additional layers.

### Trace the bytes

1. The [session](../src/sql/session.rs) borrows Database mutably. BEGIN saves directories, index state and free pages in [transactions.rs](../src/database/transactions.rs). Database owns that state across calls. Look for Option::take when finishing a transaction. It moves the original snapshot out exactly once.
2. The [executor](../src/sql/execute.rs) collects the matching RowId before changing a balance. [HeapTable::change](../src/heap.rs) encodes the replacement. The ID index requires no change for a balance-only edit. Later the demo changes the indexed key from 1 to 3. [Index maintenance](../src/database/indexes.rs) removes the old pair and inserts the new one. ROLLBACK restores both the heap and tree. The lookup for 1 finds balance 40 again.
3. [DiskManager](../src/disk.rs) redirects allocation and dirty eviction to private 4096-byte images. A one-frame pool can evict a modified heap page to make space for an index leaf. This is **NO-STEAL** because the main file never receives uncommitted changes. A STEAL design can require persistent undo information to reverse them. Rc shares immutable blocks between the live map and a statement snapshot. Replacing an entry leaves the old bytes available for rollback.
4. On the fresh demo both balances fit one heap page. The second UPDATE replaces the first staged image with a version containing both changes. [Log::encode](../src/disk/wal.rs) emits 64 header bytes, two 4112-byte records for block zero and the heap page, then 24 commit bytes. The resulting 8312-byte write-ahead log contains final page contents. A checksum can detect many wrong bytes. It cannot say whether all changes were authorized to reach the main file.
5. Log::commit writes and synchronizes pending, then publishes it by rename with the directory barrier where supported. A write can finish while bytes still sit in the OS cache. sync_all asks the OS to persist file data and metadata. The rename makes a complete log discoverable. After the commit point, an apply error requires **redo**. Returning an ordinary rollback result would mislead the client.
6. Log::install overwrites absolute page offsets. A **torn write** can leave part of an old page mixed with new bytes. Log::recover can replace that image before decoding the catalog. Writing the same final balance of 40 twice gives 40. Repeating a subtraction twice would give 30. This is why physical redo is idempotent.
7. A successful return waits for main-file sync (**FORCE**) and removal of the WAL (**checkpoint**). A NO-FORCE engine could return sooner but would need to retain redo until later. An interruption between publication and acknowledgment leaves the client uncertain. Check authoritative state after reopening before resubmitting any transfer. Result propagates the cause and commit outcome separately.

### Exercises

1. Inside BEGIN, insert two accounts with the same new ID. Predict the rows after the error, then run a valid insert and ROLLBACK. Check the index with a point lookup.
2. Run `cargo test --lib disk::crash::process_exits -- --nocapture`. In [the test](../src/disk/crash.rs), find the last fault that must yield 50/50 and the first one yielding 40/60 after process exit.
3. Set the staging limit to one page on an idle database with an indexed table. Predict why changing a key can fail while changing a balance succeeds. Compare with a one-frame buffer and the default staging limit.

### Interview questions

- Why can a complete commit record in the pending file still be abandoned?
- Why does flushing uncommitted frames directly to the database break redo-only recovery?
- What must survive a second interruption during replay?
- Why might transaction batching lower time per insert yet increase memory use?

## Phase 9 • Two readers and a waiting writer

Run `cargo run --bin concurrency_demo -- lesson.strata` on a new path. Open [the demo](../src/bin/concurrency_demo.rs), [the queue](../src/shared.rs) and [the overlap test](../src/shared/tests.rs).

### What crosses the thread boundary?

A Rust thread owns the values captured by its move closure. Send means a value may move to another thread. Sync means shared references to it may travel between threads. Cloning SharedDatabase increments an Arc reference count. Arc makes shared ownership safe across threads. The Inner fields must still support safe sharing. A Mutex protects changes to the queue. A Condvar puts a waiter to sleep while releasing the mutex, then reacquires it so the waiter can check its conditions again.

An RwLock also supports multiple readers or one writer. Its standard interface does not specify our FIFO and timeout policy. We implement that policy explicitly. Look at [buffer.rs](../src/buffer.rs). Rc counts pins without cross-thread atomic operations. RefCell checks mutable borrows at runtime. Cell stores dirty flags. Keeping those inside one thread lets us preserve guard lifetimes and eviction rules. Create a session inside its worker thread. Only the owner and coordination state need to be shared.

### Follow the demo

1. Two threads call begin_read_only. Each enters Inner::acquire, appends its session ID and requested mode, and takes a compatible lease. They leave the mutex before opening pages. Each receives a fresh private pool, catalog and file cursor. Duplicating a file handle can share its seek position, so [Owner::worker](../src/disk.rs) opens separate read handles.
2. Each reader finds account 1 through the index and sends 50 to the main thread through a channel. Receiving both messages establishes that both transactions are active. Concurrency means tasks can make progress over overlapping lifetimes. Parallelism means work can run simultaneously on different cores. The overlap test pauses both queries inside actual disk reads. It demonstrates that both execute without a common query mutex. CPU scheduling still determines physical parallelism.
3. The writer requests exclusive access. It waits with no queue mutex held. A later reader requests immediate entry and times out because the queued writer comes first. This prevents writer starvation from a continuing stream of new readers. A deadlock could arise if two readers each waited to upgrade while keeping their read leases. This engine rejects upgrades.
4. Each reader queries again, sees 50, then commits. The last reader releases its lease. The writer enters, changes both balances and keeps the exclusive lease through the WAL checkpoint. Rust drops the worker Database before its Lease. Dropping an unfinished transaction instead discards staged edits.
5. A new reader reloads the committed catalog, tree roots and pages. It sees 40. A returning reader can reuse its private state only under a new lease with matching identity and generation. See the [comparison with Phase 9](benchmarks/phase10/). OS file ownership remains with the shared instance even between leases, so another process cannot claim the database through a normal StrataDB open.

### Isolation in concrete terms

Reading a tentative debit would be a dirty read. Overwriting another writer's tentative edit would be a dirty write. Re-reading the same row and seeing a changed balance would be a non-repeatable read. Repeating a range scan and finding a new account would be a phantom. Holding the database lock until the end prevents all four. This is strict two-phase locking with one lock per transaction. The transaction acquires it before data access and releases it only at the end.

Two clients can still separately read 50, each calculate 51 and each store 51 if those steps use separate transactions. One increment disappears. Prevent this lost update with a single arithmetic UPDATE or a write transaction around the complete decision. MVCC could let a reader follow an older committed version during a write. That requires version visibility, retention, reclamation and recovery rules that this engine does not yet have.

### Exercises

1. Change the demo's first reader to a writer. Predict which channel receive will time out and why. Keep the deadlines.
2. In [the concurrency tests](../tests/concurrency.rs), add an indexed row between two separate read transactions and compare the results with two scans inside one read transaction.
3. Compare one and eight point queries per lease using `cargo run --release --example concurrency_bench`. Explain which work is repeated per transaction.

### Interview questions

- Why would Arc alone fail to make a RefCell-backed pool thread-safe?
- Why must a queued writer sometimes delay a compatible reader?
- Why must the exclusive lease cover checkpointing and failed publication?
- How does a filesystem ownership lock differ from the transaction queue?

## Final lab • Twelve stops through StrataDB

Start with `python examples/portfolio.py`. Follow the read of score 2, then follow the update in the opposite direction. Try each experiment before answering the question.

| Topic and source | Experiment | Interview question |
|---|---|---|
| 1. [Ownership](../src/buffer.rs) | Trace PageGuard from fetch through Drop. A guard owns a pin. A borrowed view cannot outlive its source. | Why can returning a bare slice make eviction unsafe? |
| 2. [Physical storage](../src/disk.rs) | Locate a page at its id times 4096 and inspect a disposable copy before and after a bit flip with the review test. | Why check size as well as checksum? |
| 3. [Slots](../src/page.rs) and [rows](../src/row.rs) | Encode a text value, delete its neighbor, compact and re-read. Compare the slot and payload offsets. | Why does heap identity also need a generation? |
| 4. [Buffer pool](buffer.md) | Run buffer_demo with one frame. Count the writes that a second lookup avoids. | Which state must survive failed dirty eviction? |
| 5. [B+ tree](index-format.md) | Run index_demo with --tree and follow a duplicated key through the leaves. | What determines ordering among equal keys? |
| 6. [SQL compiler](../src/sql/binder.rs) | Change points to a missing name and then to an incomplete expression. Compare binding and syntax errors. | Why can parsing run before a lease but binding requires it? |
| 7. [Planning](../src/sql/physical.rs) | Compare EXPLAIN for id equality and an unindexed points filter. | Why retain the predicate after an index lookup? |
| 8. [Optimization](../src/sql/execute.rs) | In a local copy of the operator tests add a duplicate key, a NULL and a tied cutoff. Compare forced plans. | Why can hashing suppress an arithmetic error? |
| 9. [ACID](../src/database/transactions.rs) | In the shell insert a duplicate id after a valid update. Inspect the update before rolling back. | How do statement atomicity, constraints, isolation and persistence differ? |
| 10. [Recovery](../src/disk/wal.rs) | Run the process_exits test. Identify which interruptions leave published redo. | Why must replay work twice? |
| 11. [Sessions](../src/shared.rs) | Trace the late reader timeout in concurrency_demo. Locate the generation check after a writer. | How can FIFO prevent overtaking yet allow a long wait? |
| 12. [Measurement](../examples/lifecycle.rs) | Compare fresh and reused bootstrap counts, then rerun without profiling using concurrency_bench. | Why can summing nested spans exceed wall time? |

### Reading the optimized Rust

In execute.rs the inner rows live in a Vec. The hash map owns a key and stores a position. A second vector links each duplicate to the next position. Positions avoid references into an owned vector that would complicate moving the join into its iterator. Building the chains backwards lets the iterator emit matches in original order. An absent bucket produces no pair. A failed budget check instead selects nested loops, preserving results. Compare Option for these alternatives with Result on fallible expression evaluation, where a caller must propagate an error.

For a second exercise, predict how many rows survive each partition with LIMIT 25 OFFSET 10. At 70 candidates the implementation keeps 35. Later candidates still compete. Add ties across two such boundaries and check that the ordinal preserves the full-sort answer.

### Production perspective

StrataDB resembles SQLite in embedding a database in the application, but restricts file ownership to one process and blocks writers behind readers. SQLite WAL can let readers continue on older snapshots while a writer appends. PostgreSQL uses multiple row versions and visibility rules to support concurrent work, with additional cleanup and conflict handling. StrataDB pays for simplicity with private worker memory, full verification on refresh, a single writer and synchronous checkpointing. Its rule-based planner, materialized groups and lack of disk spill make skew and large intermediate results especially important. Measure those limits before extrapolating a small benchmark.

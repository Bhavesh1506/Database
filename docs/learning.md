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

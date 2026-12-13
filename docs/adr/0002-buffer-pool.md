# 0002 • Pin frames with guards and replace by fetch recency

Accepted for Phase 2. No on-disk changes.

## Access and ownership

A callback taking a borrowed page makes a single operation easy to scope. Holding several pins would require nested callbacks. A guard borrowing the whole pool mutably would prevent another fetch until release. Explicit pin and unpin calls leave every early return responsible for balancing them.

Choose a single-owner BufferPoolManager with a shared-borrow PageGuard. The manager owns DiskManager. Its frame vector owns one Rc per frame. Every guard owns one more strong reference and borrows the manager for its lifetime. Dropping the guard releases that reference automatically, including on early return. Pin count is strong count minus the table owner. Only the manager can construct guards. Forgetting a guard deliberately can leak a pin.

The pool uses a RefCell for short internal metadata operations. Each frame has an independent RefCell for page bytes and a Cell for its dirty bit. A read view can coexist with another fetch. A conflicting edit returns PageBorrowed. Mutable page references stay private because replacing a whole SlottedPage could invalidate the page table. Expose insert, delete and compact instead. This costs runtime borrow checks and restricts the API to one thread.

## Replacement and failure ordering

A HashMap maps PageId to a private FrameId, an index into the frame vector. A second vector lists each frame once in order of successful fetch or allocation. Move the accessed entry to the end. Select the first unpinned entry when full. Unpin and flush do not change order. This defines exact, deterministic LRU without clock overflow. Hash lookup is expected constant time, recency updates and victim selection are linear in the number of resident frames. For a small teaching pool this is easy to inspect. Reconsider if profiling shows large-pool overhead.

A fetch miss stages one validated page before writing a dirty victim. This temporary page costs extra scratch space and can mean a wasted read if write-back fails. A malformed page cannot force a write. Allocation has a different order because it extends the file. Select an eligible frame and complete any required write-back first. Install the new mapping only after all required I/O succeeds. A failed allocation may leave a successfully flushed victim clean and still resident. Phase 1 partial file writes remain possible.

Use explicit flush and sync for observable errors. Drop attempts a final flush and reports failure to stderr. It cannot promise persistence or return an error. Before future transactions, revisit write-back and ensure private uncommitted changes cannot enter the main file under redo-only recovery.

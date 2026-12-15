# Roadmap

Phases 0 through 9 are implemented. Later phases are proposals for review. Each requires its own scope decision, invariants, automated tests and documentation before advancing.

| Phase | Scope | Verification goal |
|---|---|---|
| 0 • Implemented | Cargo, Git, safe Rust, CI configuration and learning guide | Local build and quality checks, remote CI pending |
| 1 • Implemented | Versioned files, disk manager, slotted records and demo | Reopen, capacity, malformed inputs, model comparison |
| 2 • Implemented | [Bounded buffer pool and page guards](buffer.md) | Pinning, LRU, dirty flush errors, exhaustion and [read experiments](benchmarks/phase2.md) |
| 3 • Implemented | [Typed rows, heap tables and catalog](relational-format.md) | Reopen, one-frame scans, generation reuse, corruption, I/O errors and [heap measurements](benchmarks/phase3.md) |
| 4 • Implemented | [Single-column persistent B+ trees](index-format.md) | Splits, merges, generation checks, root changes, differential tests and [measurements](benchmarks/phase4.md) |
| 5 • Implemented | [Tokenizer, parser, binder and logical plans](adr/0005-sql-frontend.md) | Full consumption, type, grouping and name errors |
| 6 • Implemented | [SQL execution and shell](sql.md) | SQLite comparisons, forced scans, index failures and [measurements](benchmarks/phase6.md) |
| 7 • Implemented | [Transactions](adr/0007-transactions.md), commit, rollback and visibility | Staged writes, abort behavior and isolation model |
| 8 • Implemented | [WAL](wal.md), redo recovery and checkpoints | Injected failures, committed replay, incomplete tails and replay twice |
| 9 • Implemented | [Concurrent sessions and database locks](concurrency.md) | Reader overlap, FIFO waits, rollback, file ownership, crash recovery and [scaling](benchmarks/phase9.md) |
| 10 • Proposed | Query planning, profiling and performance evaluation | Equivalent results, repeatable release workloads and documented trade-offs |

Phase 9 permits parallel readers and one exclusive writer. Review the measured cost of fresh worker initialization before deciding future optimization priorities.

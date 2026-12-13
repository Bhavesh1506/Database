# Roadmap

Phases 0 through 4 are implemented. Later phases are proposals for review. Each requires its own scope decision, invariants, automated tests and documentation before advancing.

| Phase | Scope | Verification goal |
|---|---|---|
| 0 • Implemented | Cargo, Git, safe Rust, CI configuration and learning guide | Local build and quality checks, remote CI pending |
| 1 • Implemented | Versioned files, disk manager, slotted records and demo | Reopen, capacity, malformed inputs, model comparison |
| 2 • Implemented | [Bounded buffer pool and page guards](buffer.md) | Pinning, LRU, dirty flush errors, exhaustion and [read experiments](benchmarks/phase2.md) |
| 3 • Implemented | [Typed rows, heap tables and catalog](relational-format.md) | Reopen, one-frame scans, generation reuse, corruption, I/O errors and [heap measurements](benchmarks/phase3.md) |
| 4 • Implemented | [Single-column persistent B+ trees](index-format.md) | Splits, merges, generation checks, root changes, differential tests and [measurements](benchmarks/phase4.md) |
| 5 • Proposed | SQL tokenizer, parser and binder | Full input consumption, type and name errors |
| 6 • Proposed | Execution, relational operators and index access paths | Differential tests against SQLite for the agreed subset |
| 7 • Proposed | Transactions, commit, rollback and visibility | Staged writes, abort behavior and isolation model |
| 8 • Proposed | WAL, redo recovery and checkpoints | Injected failures, committed replay, incomplete tails and replay twice |
| 9 • Proposed | Concurrency and isolation testing | Contention, lock ordering, bounded waits and anomalies |
| 10 • Proposed | Query planning, profiling and performance evaluation | Equivalent results, repeatable release workloads and documented trade-offs |

Before Phase 5, agree on the SQL subset and how its type and NULL rules map to the storage API. Before write-back caching interacts with transactions, define how uncommitted pages stay out of the main file under redo-only recovery.

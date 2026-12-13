# Roadmap

Only phases 0 and 1 are implemented. Later phases are proposals for review. Each requires its own scope decision, invariants, automated tests and documentation before advancing.

| Phase | Scope | Verification goal |
|---|---|---|
| 0 • Implemented | Cargo, Git, safe Rust, CI configuration and learning guide | Local build and quality checks, remote CI pending |
| 1 • Implemented | Versioned files, disk manager, slotted records and demo | Reopen, capacity, malformed inputs, model comparison |
| 2 • Proposed | Bounded buffer pool and page guards | Pinning, eviction, dirty flush errors and exhaustion |
| 3 • Proposed | Row encoding, heap files and catalog | Reopen schemas, typed rows and scans |
| 4 • Proposed | Persistent B+ tree indexes | Splits, merges, leaf order, root changes and reference comparison |
| 5 • Proposed | SQL tokenizer, parser and binder | Full input consumption, type and name errors |
| 6 • Proposed | Execution, relational operators and index maintenance | Differential tests against SQLite for the agreed subset |
| 7 • Proposed | Transactions, commit, rollback and visibility | Staged writes, abort behavior and isolation model |
| 8 • Proposed | WAL, redo recovery and checkpoints | Injected failures, committed replay, incomplete tails and replay twice |
| 9 • Proposed | Concurrency and isolation testing | Contention, lock ordering, bounded waits and anomalies |
| 10 • Proposed | Query planning, profiling and performance evaluation | Equivalent results, repeatable release workloads and documented trade-offs |

Before Phase 2, decide how callers should borrow cached pages and handle all frames pinned. Before write-back caching interacts with transactions, define how uncommitted pages stay out of the main file under redo-only recovery.

# Release candidate correctness review

Reviewed the public input paths, storage and plan invariants, transaction transitions and shared ownership. This is a bounded source review with regression tests. It cannot prove correctness on every input or schedule.

## Confirmed and fixed

The script runner used an early return on close, losing the original commit error when the handle was fenced. An occupied WAL path reproduced only “reopen for recovery” before the fix. [finish](../src/bin/stratadb.rs) attempts close and reports the primary outcome plus secondary failure. Run `cargo test --bin stratadb close_preserves_commit_diagnostic`. This does not resolve uncertain commits automatically.

## Suspicions checked

| Concern | Evidence and disposition |
|---|---|
| Bad page offsets, lengths, checksum, version or truncation lead to unchecked slicing | Storage and relational fixtures exercise rejection. [Review tests](../tests/review.rs) flip page bits every 127 bytes, truncate a UTF-8 row at each byte and feed 1536 deterministic inputs through codec and SQL entry points. No panic observed. |
| Compaction or slot reuse changes live identity | [Storage](../tests/storage.rs) checks slot stability. [Relational tests](../tests/relational.rs) exercise generation checks. Raw deleted slots can alias later records by design. |
| Guard drop underflows pins or failed eviction loses a dirty page | [Buffer tests](../tests/buffer.rs) cover duplicate pins, exhaustion, dirty write failures and reference sequences. One-frame workloads remain enabled. |
| Corrupt index or stale catalog survives open | [Index tests](../tests/index.rs) cover persistent structure and consistency. Full bootstrap remains mandatory on open and changed generation. |
| Hashing loses duplicates, changes NULL logic or hides arithmetic errors | [Operator tests](../tests/optimization.rs), forced paths and SQLite comparisons exercise equivalent results. Fallback preserves eager errors. Stable ordering within ties uses the scan ordinal. |
| Rollback, failed publication or a waiting reader leaks uncommitted state | [Transactions](../tests/transactions.rs), [shared sessions](../tests/concurrency.rs) and disk::crash exercise statement restoration, abandoned writers, commit fencing and replay. Same-generation reuse occurs after lease acquisition only. |
| Queued writers can be bypassed indefinitely by new readers | FIFO admission and no upgrade remove this internal cycle. Timeout and overlap tests exercise the queue. Progress still depends on lease release and scheduling. |

These suspected failures were not reproduced within the tested contracts. [SQL limits](sql.md) and [file ownership](concurrency.md) are part of those contracts.

## Remaining risks

- **Theoretical resource exhaustion.** Length checks and checked integer operations protect specific decoders and expressions. A CLI line is allocated before token limits apply. Deep manually constructed ASTs bypass text parsing limits. Materialized groups, staging, concurrent active pools and allocator overhead can still consume significant memory. Do not expose this shell to hostile traffic.
- **Documented limitations.** A leaked lease or an application waiting cyclically across sessions can stall progress. Use deadlines. External edits, hard-link aliases across restarts and moving sidecars violate ownership assumptions. Checksums detect accidental damage without authentication. Process termination tests do not cover hardware power failure.
- **Platform gap.** Windows ownership, competing opens, hard links, publication, synchronization calls, failure injection and interrupted replay were exercised locally. Linux advisory locking, directory sync and replay still require a Linux run.

## Reproduce

Run the [full checks](../README.md#verification) and `cargo test --test review`, `cargo test --test optimization`, `cargo test --lib shared::tests`, `cargo test --test concurrency` and `cargo test --lib disk::crash`. Review mutations use seeds 7943, 104729 and 881726. Transfers use 9001 through 9006. The SQLite driver runs 7943, 20261213, 104729 and 881726. Retain the failing seed and first differing statement when investigating a mismatch.

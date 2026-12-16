# StrataDB v0.1.0 • Proposed release

This local candidate completes Phase 10. No tag or publication. Use disposable data. Start with the [guided demo](../README.md) and inspect the [review](review.md) and [measurement report](benchmarks/phase10/).

## Verification record

On Windows, the isolated c8d57ef baseline passed formatting, strict Clippy, 68 tests each in debug and release and 1792 SQLite comparisons. The candidate passed the same checks with 76 tests per profile and 3664 comparisons against SQLite 3.50.4. These are repeated profiles of the same tests. All seven disk crash module tests also passed separately. The portfolio and bank demos verified reopen, rollback, overlapping readers, queued writers and transfer totals. Linux CI remains unverified.

## Compatibility and operating limits

Phase 10 leaves relational v2, SLOT v1 and WAL encoding unchanged. Use [offline copy migration](wal.md) for a clean relational v1 file. Keep the original until verified. Never edit raw bytes of a live database. On publication error inspect the commit outcome, close all owners and reopen the original path for recovery before deciding whether to retry. One process owns the file. The executor implements a [SQL subset](sql.md). No concurrent writers, MVCC, network server, replication or physical power-loss guarantee.

## Portfolio wording

- Built a dependency-free embedded relational database in safe Rust with persistent B+ trees, SQL planning, FIFO reader/writer isolation and full-page WAL recovery tested through process termination.
- Reduced median latency for a local 100k × 32 equality join from 510.44 ms with forced nested loops to 62.46 ms with bounded hashing. Verified the SQL subset against 3664 SQLite statements across four seeds.

Before publishing, run the verification matrix on Linux and review any platform-specific ownership and recovery differences.

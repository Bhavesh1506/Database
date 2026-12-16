# StrataDB v0.1.0 • Proposed release

This candidate completes Phase 10. No tag or publication. Use disposable data. Start with the [guided demo](../README.md) and inspect the [review](review.md) and [measurement report](benchmarks/phase10/).

## Release checklist

- [x] Verified the [MIT license](../LICENSE), Cargo and lockfile version 0.1.0, edition 2024, zero dependencies and disabled registry publishing.
- [x] Built a fresh export of c232e37 on Windows GNU with stable Rust 1.100.1. Ran the portfolio, league, school, concurrent sessions and storage examples using disposable files. The indexed score changed to 99 and returned to 35 after rollback.
- [x] Passed the [Windows checks](../README.md#verification) and strict library rustdoc. No doctests were present. One standalone six-test concurrency run reported 837.76 seconds. Three repeats passed in 0.45–0.53 seconds. The delay remains unexplained.
- [x] Checked historical benchmark tables against the archived CSVs and recomputed Phase 10 comparisons. These are checks of recorded evidence. No new performance run is claimed.
- [x] Reviewed the tracked tree, reachable Git objects, documentation links and Cargo file list. A pattern scan found no embedded credentials, absolute user paths or generated databases. This scan cannot rule out every secret.
- [x] Verified [b182026](https://github.com/Bhavesh1506/Database/commit/b182026374d8b15816aea123db50ad422376c8dd) on [Ubuntu](https://github.com/Bhavesh1506/Database/actions/runs/49852898167/job/153616811229) and [Windows](https://github.com/Bhavesh1506/Database/actions/runs/49852898167/job/153616810498). Both jobs passed formatting, strict Clippy, debug and release tests, SQLite comparisons and both demo drivers. The logs include ownership, hard-link, interrupted publication and replay tests.
- [ ] Obtain release authorization before tagging or publishing.

## Verification record

On Windows, the isolated c8d57ef baseline passed formatting, strict Clippy, 68 tests each in debug and release and 1792 SQLite comparisons. The candidate passed the same checks with 76 tests per profile and 3664 comparisons against SQLite 3.50.4. These are repeated profiles of the same tests. All seven disk crash module tests also passed separately. The portfolio and bank demos verified reopen, rollback, overlapping readers, queued writers and transfer totals. GitHub Actions reproduced the test counts with Rust 1.100.1 on Linux GNU (SQLite 3.46.1) and Windows MSVC (SQLite 3.50.4).

## Compatibility and operating limits

Phase 10 leaves relational v2, SLOT v1 and WAL encoding unchanged. Use [offline copy migration](wal.md) for a clean relational v1 file. Keep the original until verified. Never edit raw bytes of a live database. On publication error inspect the commit outcome, close all owners and reopen the original path for recovery before deciding whether to retry. One process owns the file. The executor implements a [SQL subset](sql.md). No concurrent writers, MVCC, network server, replication or physical power-loss guarantee.

## Portfolio wording

- Built a dependency-free embedded relational database in safe Rust with persistent B+ trees, SQL planning, FIFO reader/writer isolation and full-page WAL recovery tested through process termination.
- Reduced median latency for a local 100k × 32 equality join from 510.44 ms with forced nested loops to 62.46 ms with bounded hashing in a [three-round Windows release benchmark](benchmarks/phase10/). Verified the SQL subset against 3664 SQLite statements across four seeds.

Before publishing, confirm both [workflow](../.github/workflows/ci.yml) jobs passed on the commit selected for tagging.

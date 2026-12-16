# Phase 10 performance report

Windows NT 10.0.26200, AMD Ryzen 5 5600H (12 logical processors), stable Rust 1.100.1 x86_64-pc-windows-gnu, default release profile. OS cache, CPU frequency, antivirus and scheduling uncontrolled. These are local observations. All CSV times are ns unless indicated. Round zero warms repeated cases. Reported medians use rounds 1–3 for repeated queries and 1–5 for transaction measurements. The 100k insertion median uses batches 1–9 after the first batch. Each index build was timed once. No confidence intervals or query tails inferred from three samples.

## Reproduce from the repository root

```powershell
cargo run --release --example concurrency_bench
cargo run --release --features profile --example lifecycle -- --fresh
cargo run --release --features profile --example lifecycle
cargo run --release --example release_bench
python examples/sqlite_read.py
$env:STRATA_MEASURE="1"
cargo test --release --lib transaction_measurements -- --nocapture
Remove-Item Env:STRATA_MEASURE
```

Pass `-- 10000` to release_bench to restrict the size. For the earlier reader baseline run concurrency_bench from an isolated export of c8d57ef. The [Phase 9 method](../phase9.md) uses 256 rows, 16 frames per worker, ten transactions per client, a barrier and one or eight statements per transaction. Point probes read key 128, scans sum values and mixed runs add one writer incrementing key 1. Reader throughput uses whole-run elapsed time including the competing writer. Samples include startup. Larger client counts do more work.

## Priorities from instrumentation

[Lifecycle harness](../../../examples/lifecycle.rs) at ec26ca5, [fresh](fresh.csv) and [reuse](reuse.csv). Timers are inclusive and overlap. Calls and copied rows proxy allocation pressure. Instrumentation itself adds overhead, especially on short operations. Throughput runs omit profiling.

1. **Repeated reader setup.** Across 20 fresh point transactions attach took about 10.87 ms and bootstrap 6.56 ms including catalog 3.23 and index verification 3.27. In warmup, acquisition and release together took 7.7 µs, pool initialization 3.2 µs, parse/bind/plan 138 µs, page reads 2.31 ms including decode 1.11 ms and LRU rotation 192 µs. Avoiding 19 bootstraps should remove most repeated verification. With reuse, one bootstrap took 0.44 ms and 19 rechecks 2.78 ms. Initial attachment was noisy (9.23 ms). [ADR 0010](../../adr/0010-reader-reuse.md) addresses stale reads.
2. **Join pair construction.** Five joins copied 40,960 candidate pairs in about 4.86 ms. Restricting candidate construction gave the largest query win. Keep residual checks and fall back for error-sensitive expressions.
3. **Sorting.** Partitioning the best 35 rows saved about 56 ms at 100k. Stable ties require an input position. See [ADR 0011](../../adr/0011-operators.md).
4. **Publication.** In the first ten-update sample savepoint copying took 6.6 µs, staging 50.4 µs and WAL encoding 18.7 µs against 2.02 ms WAL sync and 1.99 ms database sync. Prefer explicit batches. Encoding deltas complicates replay and skipping a sync changes the contract.
5. **Build and validation.** Opening three indexes at 100k took 1.90 s. Incremental index builds took 2.21 s ordered, 2.92 s scattered and 2.24 s duplicate-heavy (one observation each). The million-row tree in [Phase 4](../phase4.md) used 12,372 nodes. Building that tree in one transaction exceeds the current 4096-page staging limit. A loader could avoid splits but needs separate occupancy, uniqueness and rollback checks. Defer it. Retain validation on open and generation changes. Neither linear LRU nor parsing dominated the measured fresh path. Replacing LRU, skipping decode checks or retaining parsed inputs adds bookkeeping, corruption risk or memory cost with limited evidence of benefit.

## Reader throughput

Median statements/s in order of 1, 2, 4 and 8 readers. Compare [fresh baseline](before.csv) and [retained implementation](refresh.csv).

| Workload | Phase 9 | Phase 10 |
|---|---|---|
| Point ×1 | 1306 / 2442 / 3575 / 4392 | 3843 / 6029 / 7912 / 6295 |
| Point ×8 | 9900 / 17800 / 26934 / 33174 | 17551 / 35676 / 46483 / 55699 |
| Mixed ×1 | 53 / 128 / 240 / 357 | 101 / 200 / 363 / 606 |
| Mixed ×8 | 515 / 862 / 1992 / 3729 | 765 / 1438 / 2639 / 5102 |

The [first attempt](after.csv) reached 3371 on one point reader but regressed mixed ×1 to 48 / 98 / 182 / 345. Refresh now reuses the checked file cursor and rebuilds all derived state. Eight readers trail four on short point requests. The direct control also fell from 48,077 to 43,573 queries/s across runs. Historical 65,617 direct and 1199 shared measurements illustrate variance.

At eight readers ×1 (80 reader transactions per round), median of per-round p50/p95 point latency changed from 1.691/2.314 to 1.003/2.271 ms. Scan throughput rose from 4593 to 7231 but p95 rose from 2.217 to 2.463 ms. Mixed reader p95 fell from 27.56 to 20.28 ms while p95 admission wait grew from 11.74 to 13.90 ms. Sum of point reader page peaks was 294,912 bytes in both. This excludes idle metadata, allocator overhead and OS cache.

## SQL and storage

[Harness](../../../examples/release_bench.rs) and [raw results](scale.csv) at 01f2958. Sequential id, deterministic permutation r = 7919 × id modulo n, duplicate k = id modulo 32, 32 right-hand keys. 128 frames. SQL statements of 500 rows grouped into commits up to 10k, then three incremental index builds and reopen. Timings include parsing, execution and result construction. Cases run in fixed order with shared cache state. Forced paths use the same build. [Pre-hash 10k](old-query.csv) and [intermediate hash](hash.csv) recorded 52.34 and 4.398 ms for the join.

| Median ms | 1k | 10k | 100k |
|---|---:|---:|---:|
| Indexed point / forced heap | .020 / .168 | .064 / 1.186 | .135 / 23.254 |
| Hash / forced nested | .467 / 5.446 | 4.204 / 46.186 | 62.457 / 510.440 |
| Top-K / forced full sort | .381 / .474 | 4.498 / 6.635 | 42.559 / 98.388 |

At 100k the ordered 1% range took 0.806 ms versus 12.598 scattered and 23.187 ordered forced heap. Round 2 recorded 989 hits and 26 logical reads (97.4% hit rate) versus 5 and 1008 (0.49%) scattered. Point had four misses there. Returning 90% via index took 72.285 ms against 42.962 heap. Cardinality alone misses locality. No calibrated crossover on arbitrary data justifies persistent histograms, transactional maintenance or a universal threshold. Force heap with Session::force_heap(true). Automatic selection still favors eligible bounds. Defer index-only reads because the heap validates live row generations, and sort elimination because secondary keys, NULLs and ties require proof. Grouping already hashes keys. Grouping took 48.309 ms and duplicate lookup 14.390 ms.

At 100k a 10k insert batch after the first took 24.246 ms median (~412k rows/s before index builds). Indexed update/delete took 27.134/25.263 ms across distinct successive keys. Round 2 logged 16,536/28,872 WAL bytes. File size 19,030,016 bytes, resident page payload at most 524,288 bytes. Building the id index staged 5,070,848 bytes. Staging and result memory are outside the frame cap. At one million rows the heap-only database occupied 46,563,328 bytes. Point by scan took 262.584 ms with 11,364 reads and open took 269.007 ms with 11,367 reads. This isolates heap scaling from index validation.

[Transaction trials](transactions.csv) repeat the [Phase 8 method](../phase8.md) including one-frame runs and reopening after interrupted installation. At 32 frames with a unique index, one autocommit took 7.417 ms, 100 statements in one transaction 11.136 ms and 1000 took 63.138 ms with 90,552 WAL bytes and 98,304 peak image bytes. Recovery of a second 1000-row batch took 17.305 ms including open. Image bytes exclude serialization and process RSS. Logical reads need not reach physical storage.

[SQLite 3.50.4](sqlite.csv) via [Python](../../../examples/sqlite_read.py) uses the same 100k values and indexes, WAL, FULL sync, 4096-byte pages, 128 cache pages, statement caching disabled and individual implicit reads after setup commit. Median point, ordered range, sort and join times were 0.454, 0.533, 0.395 and 142.699 ms. SQLite can exploit index ordering. Python conversion, optimizer choices and cache state differ. These end-to-end reads cannot establish an engine ranking or equivalent write durability.

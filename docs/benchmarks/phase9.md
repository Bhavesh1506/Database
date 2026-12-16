# Phase 9 • Reader scaling and queueing

**Historical measurement.** Run the commands below in an isolated export of `c8d57ef` with a fresh target directory. The current build reuses validated reader state. See the [paired measurements](phase10/).

Run `cargo run --release --example concurrency_bench`. [Harness](../../examples/concurrency_bench.rs) and [144 CSV rows](phase9.csv) from the Phase 9 checkout based on a9b0fbb, Rust 1.100.1 x86_64-pc-windows-gnu, Windows 10.0.26200, Ryzen 5 5600H. Default release profile. No external SQL engine. OS cache and CPU scheduling uncontrolled.

## What was measured

Each case starts with 256 sequential integer keys, a value of 1, a unique index and 16 frames per worker. Setup and EXPLAIN checks are untimed. Each client completes ten transactions with one or eight SQL statements each. Point reads probe key 128. Scans sum the values. Mixed runs add one competing client incrementing key 1 with synchronized Phase 8 commits. The harness checks the final sum. All shared clients start through a barrier. Client counts scale the total workload. Timing includes barrier release through the last worker's finish, including worker bootstrap and teardown for each transaction. Mixed roles share the elapsed denominator.

Single uses the retained Phase 8 API on this build with one open Database, BEGIN and COMMIT for equivalent read work. Its warm pool persists. Shared uses BEGIN READ ONLY with fresh workers. This compares end-to-end API costs. No direct estimate of mutex cost follows from subtracting the two.

Round 0 warms up. Each cell is the median of that metric over rounds 1–3. Nearest-rank percentiles are computed within each run by role. With ten observations the 95th percentile is the maximum. Interpret tails cautiously. Ops/s counts SQL statements. Latency includes transaction start and finish. Wait covers lease acquisition before loading the worker, including queue bookkeeping. Single has no queue. Queued counts requests that had to wait. KiB sums each client's maximum observed resident frame payload before commit. It measures cache duplication, excludes metadata, allocator, query and staging space, and is not peak process RSS.

| API | Query | Readers | Batch | Role | Ops/s | p50 µs | p95 µs | Wait p50 µs | Wait p95 µs | Queued | KiB |
|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|
| single | point | 1 | 1 | reader | 65617 | 13.1 | 30.2 | 0.0 | 0.0 | 0/10 | 36 |
| single | scan | 1 | 1 | reader | 19062 | 45.8 | 95.4 | 0.0 | 0.0 | 0/10 | 36 |
| shared | point | 1 | 1 | reader | 1199 | 730.2 | 1088.7 | 0.2 | 1.1 | 0/10 | 36 |
| shared | scan | 1 | 1 | reader | 1229 | 788.8 | 1091.4 | 0.2 | 1.6 | 0/10 | 36 |
| shared | mixed | 1 | 1 | reader | 61 | 16399.2 | 18704.6 | 7880.9 | 8537.9 | 10/10 | 36 |
| shared | mixed | 1 | 1 | writer | 61 | 15829.1 | 18836.8 | 8130.7 | 11055.6 | 9/10 | 36 |
| shared | point | 2 | 1 | reader | 2247 | 884.3 | 1016.3 | 0.2 | 0.4 | 0/20 | 72 |
| shared | scan | 2 | 1 | reader | 2179 | 905.9 | 1172.5 | 0.2 | 0.5 | 0/20 | 72 |
| shared | mixed | 2 | 1 | reader | 114 | 17320.6 | 18439.7 | 8078.3 | 8443.4 | 20/20 | 72 |
| shared | mixed | 2 | 1 | writer | 57 | 17110.3 | 18384.7 | 9201.1 | 10269.3 | 9/10 | 36 |
| shared | point | 4 | 1 | reader | 3273 | 1119.5 | 1736.3 | 0.2 | 0.6 | 0/40 | 144 |
| shared | scan | 4 | 1 | reader | 3014 | 1194.7 | 2118.6 | 0.2 | 0.6 | 0/40 | 144 |
| shared | mixed | 4 | 1 | reader | 224 | 17443.7 | 20300.5 | 8203.6 | 8696.4 | 39/40 | 144 |
| shared | mixed | 4 | 1 | writer | 56 | 17183.2 | 20845.6 | 9072.2 | 12214.2 | 10/10 | 36 |
| shared | point | 8 | 1 | reader | 3931 | 1918.0 | 2660.5 | 0.2 | 0.7 | 0/80 | 288 |
| shared | scan | 8 | 1 | reader | 3740 | 1937.3 | 2882.1 | 0.2 | 0.5 | 0/80 | 288 |
| shared | mixed | 8 | 1 | reader | 405 | 19807.1 | 21654.2 | 8577.6 | 9435.2 | 78/80 | 288 |
| shared | mixed | 8 | 1 | writer | 51 | 19010.8 | 20818.0 | 10952.9 | 12445.2 | 10/10 | 36 |
| single | point | 1 | 8 | reader | 52033 | 145.8 | 191.4 | 0.0 | 0.0 | 0/10 | 36 |
| single | scan | 1 | 8 | reader | 16488 | 503.3 | 637.1 | 0.0 | 0.0 | 0/10 | 36 |
| shared | point | 1 | 8 | reader | 11195 | 684.7 | 985.5 | 0.1 | 1.5 | 0/10 | 36 |
| shared | scan | 1 | 8 | reader | 5669 | 1354.7 | 1700.5 | 0.2 | 1.8 | 0/10 | 36 |
| shared | mixed | 1 | 8 | reader | 434 | 18739.0 | 21486.7 | 8299.0 | 9037.7 | 10/10 | 36 |
| shared | mixed | 1 | 8 | writer | 434 | 18719.3 | 20757.0 | 10324.8 | 11800.8 | 9/10 | 36 |
| shared | point | 2 | 8 | reader | 14930 | 1006.1 | 1389.7 | 0.2 | 0.7 | 0/20 | 72 |
| shared | scan | 2 | 8 | reader | 10585 | 1545.4 | 1686.0 | 0.2 | 0.6 | 0/20 | 72 |
| shared | mixed | 2 | 8 | reader | 861 | 18633.9 | 20509.1 | 8683.1 | 9448.9 | 20/20 | 72 |
| shared | mixed | 2 | 8 | writer | 430 | 18556.5 | 19517.7 | 9276.8 | 11600.6 | 9/10 | 36 |
| shared | point | 4 | 8 | reader | 23747 | 1215.8 | 1734.3 | 0.2 | 0.6 | 0/40 | 144 |
| shared | scan | 4 | 8 | reader | 18212 | 1619.0 | 2263.8 | 0.2 | 0.9 | 0/40 | 144 |
| shared | mixed | 4 | 8 | reader | 1601 | 19411.2 | 21921.6 | 8389.0 | 9508.4 | 38/40 | 144 |
| shared | mixed | 4 | 8 | writer | 400 | 18297.3 | 21853.3 | 10048.4 | 13325.4 | 10/10 | 36 |
| shared | point | 8 | 8 | reader | 30370 | 1964.4 | 2596.8 | 0.2 | 0.4 | 0/80 | 288 |
| shared | scan | 8 | 8 | reader | 25875 | 2258.4 | 3508.8 | 0.2 | 0.4 | 0/80 | 288 |
| shared | mixed | 8 | 8 | reader | 3240 | 19253.2 | 21474.6 | 8935.2 | 10107.3 | 79/80 | 288 |
| shared | mixed | 8 | 8 | writer | 405 | 18776.8 | 21312.0 | 10387.5 | 11595.1 | 10/10 | 36 |

## Interpretation

One to eight shared readers raised single-statement point throughput from 1,199 to 3,931 ops/s (3.28×) and scan throughput from 1,229 to 3,740 (3.04×). Per-transaction validation and private pools make individual shared queries expensive compared with a warm serialized handle. Even eight shared clients fell well below the direct point baseline of 65,617 ops/s. With eight statements per transaction the eight-reader scan reached 25,875 ops/s. Startup work is amortized across more statements. Parallel workers still compete for CPU and filesystem resources and repeat bootstrap work. This experiment cannot separate those effects.

With eight readers and eight statements per transaction the mixed writer queued on all ten acquisitions in the median run. Its median wait was 10.39 ms. Exclusive publication and checkpointing stop new reads. Reader payload grew from 36 to 288 KiB while the index and table size stayed fixed. These are local observations on small tables, without a claim of linear scaling.

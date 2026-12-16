# Phase 6 SQL measurements

**Historical measurement.** Run the commands below in an isolated export of `1d9d14c` with a fresh target directory. This run predates synchronized autocommits, hash joins and Top-K. The current SQL harness expects a different join plan.

Run `cargo run --release --example sql_bench` from the root. The [harness](../../examples/sql_bench.rs) emits [raw CSV](phase6.csv). Local x86-64 Windows 10.0.26200, AMD Ryzen 5 5600H (12 logical processors), stable Rust 1.100.1 GNU, default release profile. No external database runs in this experiment.

For each size a fresh database gets 32 frames, sequential integer IDs starting at zero, bucket = ID modulo ten, a unique ID tree and ten label keys. Population, index creation, sync and plan checks are outside timing. The harness checks EXPLAIN for lookup, range, heap and nested loop and asserts output counts. Each round runs the cases below in order on the same handle. Round zero warms up. Cells are median microseconds per operation over rounds 1–3, dividing each elapsed batch by repetitions first. CSV counts rows returned, buffer hits, misses and logical reads per batch. These reads may hit the OS cache. Cache state and CPU frequency were uncontrolled.

| Operation | 1,000 | 10,000 | 100,000 |
|---|---:|---:|---:|
| parse | 0.94 | 0.99 | 0.98 |
| bind | 0.60 | 0.59 | 1.18 |
| rust | 6.63 | 13.87 | 20.70 |
| index_eq | 8.97 | 16.34 | 18.87 |
| heap_eq | 111.80 | 1677.37 | 20324.80 |
| index_range | 14.70 | 103.73 | 678.63 |
| heap_range | 137.37 | 2227.63 | 23936.30 |
| filter | 110.50 | 2136.50 | 21519.05 |
| sort | 440.20 | 5882.60 | 96744.90 |
| group | 197.10 | 3732.05 | 39012.85 |
| join | 1557.40 | 16631.40 | 191893.70 |

Parse and bind each repeat 1,000 times on a midpoint equality query. Binding consumes prepared ASTs. Direct Rust collects index entries including IDs, SQL collects projected values and includes parsing and planning. Both indexed point paths repeat 100 times. Forced heap point and both half-open ranges (middle 1% starting at the midpoint) repeat three times. Filter projects ID + 1 for bucket four and group computes count and ID sum per bucket, each twice. Sort by descending bucket then ID with LIMIT 25 and join to ten labels run once per round.

At 100,000 rows filtering processed about 4.65 million input rows/s. Selective index probes avoided most of the heap work. The direct and SQL point times change relative order across sizes, so subtracting them would be an unreliable frontend estimate. The range benefits from clustered IDs. Wider or scattered scans could cost more. The sort still builds all keys for 25 outputs. The slowest case was the join, testing a million pairs and emitting 100,000 rows. These totals include row construction and copying. A separate profile would be needed to attribute CPU time. Three observations per size support local comparisons only.

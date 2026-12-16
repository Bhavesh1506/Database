# Phase 3 heap experiment • 13 December 2026

**Historical measurement.** Run the commands below in an isolated export of `53a5204` with a fresh target directory. The original timed batches predate WAL. In v0.1.0 each standalone row mutation autocommits, changing both the work and the timing.

How do text size and frame count affect insert, scan and random point throughput? Can the heap refill holes without extending the file? [Workload](../../examples/heap_bench.rs) and [raw samples](phase3.csv) are included. Baseline commit `bba3019` had no typed heap API. These are absolute measurements of the Phase 3 implementation.

## Reproduce

From a built checkout, run `cargo run --release --example heap_bench > target/heap.csv`. Windows NT 10.0.26200 on AMD Ryzen 5 5600H, 12 logical processors, one application thread, stable Windows GNU x64 Rust 1.100.1 and Cargo 1.100.1. Default release profile. One temporary database per sample. For each row count and width, round 0 warms up each mode. Rounds 1–3 are measured and alternate the order of 1 and 32 frames. Each CSV time is wall-clock nanoseconds for the entire operation group. Rates below divide operation count by median elapsed time.

1. Create a table with a required integer, text and boolean. Sync before timing. Insert consecutive integers, a repeated ASCII string of 16 or 192 bytes, and true. Include mutation of the integer, encoding, saving IDs, page allocation, write-back and one final sync. No per-row sync. Record actual file size and heap page count.
2. Close and reopen outside timing. Reconstruction reads every page and primes the engine cache. Scan in physical order and compare every row and ID against the expected data. This workload inserts equal sizes without deletion, so its initial slot order matches insertion order.
3. With the post-scan cache, probe min(N, 10000) saved IDs with replacement. Precompute positions from seed 12345 with wrapping u32 multiplication by 1664525 and addition of 1013904223, shift right four and reduce modulo N. Compare the returned rows with expected values during timing.
4. Delete every tenth original row starting at zero, reinsert the same values and sync. Check that every replacement used an existing page and the page count stayed constant. Check the final scan count outside timing. This experiment tests page reuse. Separate correctness tests verify generation and slot semantics.

## Measured medians

Text is bytes per value. The encoded rows are 33 and 209 bytes respectively. Utilization is total encoded row bytes divided by actual file bytes including the file header and table descriptor. It excludes generation prefixes, directory entries and page headers from the numerator. Point rates count lookups per second. Reads are logical calls per trace.

| Rows | Text | Frames | Inserts/s | Scan rows/s | Points/s | Heap pages | Utilization | Scan reads | Point reads |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 16 | 1 | 349,797 | 3,405,995 | 121,985 | 13 | 53.7% | 13 | 924 |
| 1,000 | 16 | 32 | 322,518 | 6,544,503 | 4,079,967 | 13 | 53.7% | 0 | 0 |
| 1,000 | 192 | 1 | 240,877 | 1,486,989 | 114,720 | 56 | 88.0% | 56 | 977 |
| 1,000 | 192 | 32 | 227,764 | 1,686,910 | 303,509 | 56 | 88.0% | 56 | 397 |
| 10,000 | 16 | 1 | 882,909 | 3,894,991 | 103,100 | 122 | 65.0% | 122 | 9,911 |
| 10,000 | 16 | 32 | 864,790 | 2,770,544 | 133,345 | 122 | 65.0% | 122 | 7,431 |
| 10,000 | 192 | 1 | 336,362 | 1,103,558 | 83,996 | 556 | 91.4% | 556 | 9,983 |
| 10,000 | 192 | 32 | 382,825 | 1,279,984 | 91,952 | 556 | 91.4% | 556 | 9,469 |
| 100,000 | 16 | 1 | 829,566 | 2,854,500 | 71,168 | 1,220 | 65.9% | 1,220 | 9,991 |
| 100,000 | 16 | 32 | 777,100 | 2,655,669 | 67,316 | 1,220 | 65.9% | 1,220 | 9,753 |
| 100,000 | 192 | 1 | 325,057 | 1,080,336 | 65,854 | 5,556 | 91.8% | 5,556 | 9,999 |
| 100,000 | 192 | 32 | 295,822 | 1,103,412 | 66,645 | 5,556 | 91.8% | 5,556 | 9,955 |

All initial insert traces had zero logical reads, one allocation per heap page and one subsequent dirty write per heap page. Allocations also write an initialized page and the count block. Those writes are tracked separately from dirty write-backs. Timed scans and point probes had zero writes. Every refill made zero allocations, reusing 100, 1000 or 10000 row positions on existing pages. For 100000 rows and 32 frames the short-row refill used 2404 logical reads and 2404 dirty writes, and the long-row refill used 11076 of each.

The 1000-row short case fits entirely in 32 frames after reconstruction. At 100000 rows the heaps occupied 1220 or 5556 pages and nearly every random lookup missed even with 32 frames. In the 32-frame run the corresponding file sizes were 5005312 and 22765568 bytes. The larger rows devote a smaller fraction of each page to per-record metadata. More frames did not consistently increase throughput.

The Windows filesystem cache was uncontrolled. These counts measure application calls, with no direct measurement of physical disk activity. Three measured samples per configuration are insufficient for reliable tail latency or broad speed claims. The benchmark uses uniform row widths, no transactions and an already reconstructed directory. Startup costs and highly fragmented, mixed-width workloads warrant separate experiments.

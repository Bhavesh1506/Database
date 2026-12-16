# Phase 4 • Index and heap measurements

**Historical measurement.** Run the commands below in an isolated export of `5a6f8fc` with a fresh target directory. The original build predates transaction staging. Its million-row tree used 12,372 nodes, exceeding the v0.1.0 limit of 4096 staged data pages per transaction. Use the historical checkout for this experiment.

The [release benchmark](../../examples/index_bench.rs) compares the same Phase 3 heap API with and without a non-unique integer index in the Phase 4 build. Phase 3 checkpoint `53a5204` supplied the baseline implementation. Each sample uses a new database and a byte-for-byte copy for the unindexed operations. See [raw results](phase4.csv).

## Reproduction

Run these commands from the project root after building.

```sh
cargo run --release --example index_bench > target/index.csv
cargo run --release --example index_bench -- --million > target/million.csv
```

The recorded CSV combines these files with a single header. Both include a 1000-row warm-up marked round 0. Excluding those leaves 111 samples, three per configuration. Windows NT 10.0.26200, AMD Ryzen 5 5600H, 12 logical processors, one application thread, Rust and Cargo 1.100.1 stable x86_64-pc-windows-gnu, default release profile. Wall clock durations use Instant. Raw times are nanoseconds.

- The main matrix runs 1000, 10000 and 100000 rows across 1, 8, 32 and 128 frames, rotating the starting capacity each round. The additional million-row experiment uses eight frames and sequential keys only to bound runtime. One full million-row build took 34.79–51.72 seconds.
- One required integer column. Sequential uses 0 through N−1. Random shuffles that sequence using reverse Fisher-Yates with a wrapping u32 generator seeded at 0x5eed, multiplier 1664525 and increment 1013904223. Duplicates cycles through 100 keys. Setup, initial population, file copying and key generation are outside the timers.
- Heap open includes reconstruction. Build includes descriptor reservation, scanning the existing heap, incremental insertion, structural validation, publication and sync. Index open includes structural checks, a count scan and generation and value checks of every entry. Occupancy uses entry bytes divided by 4058 times node count. File growth includes the descriptor, all nodes and their page overhead.
- Before timing exact matches, each path runs one warm-up query for zero. Five probes use zero, one fifth, one half, three quarters and the last value of the key domain. A heap probe scans every row. An index probe follows the tree and fetches every matching row. Both paths check equivalent counts and generation sums. The differential tests separately compare complete ordered rows. Duplicate-heavy probes return N/100 rows each. The indexed cache counters below cover all five probes, including heap fetches.
- Range scans start at the middle of the key domain and return exactly 1% and 10% of the rows. Each sample checks the cardinalities. The 1% duplicate case is an exact lookup, equivalent to the corresponding one-key interval. These rates count returned rows, including heap resolution.
- Both files receive 256 inserts of new negative keys, 256 key updates of original rows 256–511, then 256 deletions of the first original rows. Each batch includes one sync. Counters for these three batches begin after reopening. The indexed path follows its range queries, so its starting cache state differs from the heap path.

## Read results

Medians of three elapsed times per configuration. Rates divide work by the median time. Point rates are queries per second. Range rates are rows per second. Hits, misses and logical reads describe the indexed point trace.

| Rows | Keys | Frames | Build ms | Heap open ms | Index open ms | Heap points/s | Index points/s | 1% rows/s | 10% rows/s | Hit | Miss | Reads |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | sequential | 1 | 44.59 | 9.80 | 11.72 | 7,082 | 19,099 | 212,766 | 1,157,407 | 0.0% | 100.0% | 15 |
| 1,000 | sequential | 8 | 18.85 | 9.55 | 10.70 | 10,903 | 45,788 | 1,075,269 | 1,968,504 | 46.7% | 53.3% | 8 |
| 1,000 | sequential | 32 | 18.25 | 11.13 | 9.30 | 14,124 | 137,741 | 1,098,901 | 2,958,580 | 100.0% | 0.0% | 0 |
| 1,000 | sequential | 128 | 16.44 | 9.04 | 8.77 | 16,031 | 138,889 | 1,123,596 | 3,021,148 | 100.0% | 0.0% | 0 |
| 1,000 | random | 1 | 49.83 | 9.29 | 30.67 | 4,564 | 18,457 | 55,096 | 78,895 | 0.0% | 100.0% | 15 |
| 1,000 | random | 8 | 19.33 | 9.92 | 17.27 | 9,741 | 25,025 | 158,479 | 803,859 | 46.7% | 53.3% | 8 |
| 1,000 | random | 32 | 16.89 | 11.40 | 16.20 | 9,137 | 92,764 | 746,269 | 2,123,142 | 100.0% | 0.0% | 0 |
| 1,000 | random | 128 | 20.16 | 10.76 | 18.55 | 15,918 | 84,746 | 432,900 | 1,236,094 | 100.0% | 0.0% | 0 |
| 1,000 | duplicates | 1 | 41.75 | 10.64 | 19.62 | 5,893 | 6,855 | 100,402 | 105,899 | 24.6% | 75.4% | 46 |
| 1,000 | duplicates | 8 | 19.22 | 9.20 | 11.00 | 9,176 | 9,927 | 104,384 | 739,098 | 24.6% | 75.4% | 46 |
| 1,000 | duplicates | 32 | 16.88 | 9.18 | 10.03 | 15,733 | 39,936 | 487,805 | 1,190,476 | 100.0% | 0.0% | 0 |
| 1,000 | duplicates | 128 | 17.80 | 9.34 | 11.09 | 15,446 | 63,131 | 833,333 | 2,336,449 | 100.0% | 0.0% | 0 |
| 10,000 | sequential | 1 | 542.48 | 11.09 | 22.74 | 625 | 21,673 | 837,521 | 1,505,117 | 0.0% | 100.0% | 15 |
| 10,000 | sequential | 8 | 227.89 | 12.56 | 24.60 | 618 | 31,095 | 1,321,004 | 2,105,263 | 46.7% | 53.3% | 8 |
| 10,000 | sequential | 32 | 204.07 | 11.99 | 22.20 | 618 | 23,855 | 935,454 | 1,444,252 | 60.0% | 40.0% | 6 |
| 10,000 | sequential | 128 | 196.29 | 11.72 | 21.91 | 1,024 | 42,194 | 1,508,296 | 1,595,151 | 86.7% | 13.3% | 2 |
| 10,000 | random | 1 | 675.34 | 13.10 | 166.50 | 518 | 16,313 | 72,574 | 64,025 | 0.0% | 100.0% | 15 |
| 10,000 | random | 8 | 508.34 | 15.58 | 139.28 | 516 | 21,626 | 71,159 | 73,783 | 46.7% | 53.3% | 8 |
| 10,000 | random | 32 | 403.67 | 15.25 | 87.48 | 492 | 26,867 | 124,069 | 132,779 | 66.7% | 33.3% | 5 |
| 10,000 | random | 128 | 235.70 | 14.67 | 21.29 | 958 | 56,497 | 1,700,680 | 2,482,005 | 93.3% | 6.7% | 1 |
| 10,000 | duplicates | 1 | 522.27 | 17.04 | 108.04 | 552 | 945 | 102,135 | 106,337 | 29.6% | 70.4% | 361 |
| 10,000 | duplicates | 8 | 386.81 | 14.39 | 145.81 | 506 | 1,008 | 116,891 | 79,451 | 29.6% | 70.4% | 361 |
| 10,000 | duplicates | 32 | 342.61 | 15.73 | 135.25 | 555 | 922 | 89,326 | 110,989 | 29.6% | 70.4% | 361 |
| 10,000 | duplicates | 128 | 206.72 | 15.91 | 21.24 | 1,145 | 18,295 | 2,178,649 | 2,491,281 | 99.6% | 0.4% | 2 |
| 100,000 | sequential | 1 | 18241.80 | 189.06 | 364.37 | 18 | 6,985 | 855,871 | 659,848 | 0.0% | 100.0% | 20 |
| 100,000 | sequential | 8 | 3636.55 | 51.03 | 187.03 | 45 | 13,228 | 1,091,346 | 992,054 | 40.0% | 60.0% | 12 |
| 100,000 | sequential | 32 | 4621.92 | 52.73 | 243.06 | 38 | 15,323 | 1,206,709 | 1,297,438 | 50.0% | 50.0% | 10 |
| 100,000 | sequential | 128 | 5135.36 | 86.47 | 655.59 | 24 | 9,964 | 688,279 | 759,965 | 50.0% | 50.0% | 10 |
| 100,000 | random | 1 | 9347.59 | 41.85 | 1837.08 | 45 | 7,053 | 56,085 | 55,069 | 0.0% | 100.0% | 20 |
| 100,000 | random | 8 | 6816.16 | 42.73 | 2234.44 | 48 | 11,153 | 53,656 | 55,954 | 40.0% | 60.0% | 12 |
| 100,000 | random | 32 | 6088.13 | 39.35 | 1997.21 | 49 | 11,751 | 55,864 | 60,581 | 45.0% | 55.0% | 11 |
| 100,000 | random | 128 | 5347.01 | 41.21 | 1601.34 | 53 | 12,413 | 67,804 | 65,262 | 50.0% | 50.0% | 10 |
| 100,000 | duplicates | 1 | 9572.26 | 68.61 | 1689.36 | 41 | 53 | 75,494 | 71,732 | 29.7% | 70.3% | 3564 |
| 100,000 | duplicates | 8 | 6065.75 | 41.18 | 1230.33 | 48 | 88 | 93,298 | 88,482 | 30.1% | 69.9% | 3546 |
| 100,000 | duplicates | 32 | 6658.18 | 43.69 | 1322.25 | 44 | 85 | 86,552 | 81,770 | 30.1% | 69.9% | 3546 |
| 100,000 | duplicates | 128 | 3464.98 | 40.16 | 1462.92 | 45 | 70 | 59,508 | 68,540 | 30.1% | 69.9% | 3546 |
| 1,000,000 | sequential | 8 | 41987.03 | 300.50 | 1755.31 | 5 | 12,984 | 1,309,158 | 1,415,342 | 48.0% | 52.0% | 13 |

## Structure after build

The layout was independent of pool size for a fixed trace. Height counts the leaf level. The last column counts individual node splits during construction.

| Rows | Keys | Height | Internal | Leaves | Occupancy | File growth bytes | Splits |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1,000 | sequential | 2 | 1 | 12 | 48.0% | 57,344 | 11 |
| 1,000 | random | 2 | 1 | 8 | 69.1% | 40,960 | 7 |
| 1,000 | duplicates | 2 | 1 | 9 | 62.2% | 45,056 | 8 |
| 10,000 | sequential | 2 | 1 | 121 | 51.2% | 503,808 | 120 |
| 10,000 | random | 2 | 1 | 92 | 67.0% | 385,024 | 91 |
| 10,000 | duplicates | 2 | 1 | 97 | 63.6% | 405,504 | 96 |
| 100,000 | sequential | 3 | 18 | 1219 | 50.5% | 5,070,848 | 1234 |
| 100,000 | random | 3 | 10 | 893 | 68.9% | 3,702,784 | 900 |
| 100,000 | duplicates | 3 | 13 | 1184 | 52.2% | 4,907,008 | 1194 |
| 1,000,000 | sequential | 4 | 177 | 12195 | 50.5% | 50,679,808 | 12368 |

## Edit costs and balancing events

Each timing cell gives median milliseconds for **heap only / indexed** per 256 operations. Event columns count splits, merges and redistributions per 768 edits. A zero count means that the workload did not exercise that event. Targeted tests also force borrowing, merging and root contraction.

| Rows | Keys | Frames | Insert ms | Update ms | Delete ms | Splits | Merges | Redistributions |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | sequential | 1 | 2.22 / 26.31 | 1.96 / 41.37 | 1.92 / 21.18 | 6 | 6 | 0 |
| 1,000 | sequential | 8 | 2.41 / 5.91 | 1.97 / 11.02 | 1.99 / 5.02 | 6 | 6 | 0 |
| 1,000 | sequential | 32 | 2.36 / 7.35 | 2.08 / 9.38 | 1.88 / 4.67 | 6 | 6 | 0 |
| 1,000 | sequential | 128 | 2.24 / 6.48 | 1.95 / 8.75 | 1.98 / 5.06 | 6 | 6 | 0 |
| 1,000 | random | 1 | 2.64 / 26.53 | 2.16 / 39.90 | 2.00 / 19.11 | 6 | 2 | 1 |
| 1,000 | random | 8 | 2.63 / 8.14 | 2.00 / 14.13 | 1.98 / 7.39 | 6 | 2 | 1 |
| 1,000 | random | 32 | 2.70 / 7.85 | 2.00 / 11.97 | 1.90 / 5.49 | 6 | 2 | 1 |
| 1,000 | random | 128 | 2.55 / 9.10 | 1.96 / 14.57 | 1.99 / 5.36 | 6 | 2 | 1 |
| 1,000 | duplicates | 1 | 2.46 / 25.46 | 2.06 / 38.46 | 1.91 / 19.36 | 6 | 3 | 2 |
| 1,000 | duplicates | 8 | 2.43 / 6.67 | 1.93 / 10.57 | 1.97 / 5.12 | 6 | 3 | 2 |
| 1,000 | duplicates | 32 | 2.35 / 7.60 | 2.09 / 10.91 | 1.92 / 5.53 | 6 | 3 | 2 |
| 1,000 | duplicates | 128 | 2.41 / 7.04 | 1.98 / 10.07 | 1.89 / 5.51 | 6 | 3 | 2 |
| 10,000 | sequential | 1 | 2.68 / 30.69 | 2.13 / 44.08 | 1.89 / 22.32 | 6 | 6 | 0 |
| 10,000 | sequential | 8 | 3.02 / 10.85 | 2.36 / 16.67 | 1.93 / 8.23 | 6 | 6 | 0 |
| 10,000 | sequential | 32 | 2.64 / 10.59 | 2.01 / 16.95 | 1.92 / 7.22 | 6 | 6 | 0 |
| 10,000 | sequential | 128 | 2.68 / 11.33 | 2.00 / 17.35 | 1.92 / 8.71 | 6 | 6 | 0 |
| 10,000 | random | 1 | 4.34 / 34.96 | 2.13 / 53.14 | 2.02 / 26.91 | 6 | 0 | 0 |
| 10,000 | random | 8 | 4.06 / 11.68 | 2.16 / 25.85 | 2.09 / 19.50 | 6 | 0 | 0 |
| 10,000 | random | 32 | 3.02 / 22.15 | 2.33 / 24.76 | 2.12 / 14.61 | 6 | 0 | 0 |
| 10,000 | random | 128 | 2.90 / 9.81 | 2.08 / 20.02 | 1.95 / 11.10 | 6 | 0 | 0 |
| 10,000 | duplicates | 1 | 2.91 / 34.21 | 2.16 / 51.33 | 2.03 / 24.02 | 6 | 0 | 0 |
| 10,000 | duplicates | 8 | 3.25 / 18.27 | 2.24 / 21.39 | 2.12 / 15.43 | 6 | 0 | 0 |
| 10,000 | duplicates | 32 | 2.71 / 10.46 | 2.05 / 25.47 | 2.06 / 14.19 | 6 | 0 | 0 |
| 10,000 | duplicates | 128 | 2.75 / 9.23 | 2.09 / 19.07 | 1.93 / 8.93 | 6 | 0 | 0 |
| 100,000 | sequential | 1 | 3.72 / 94.28 | 2.32 / 114.15 | 2.20 / 32.12 | 6 | 6 | 0 |
| 100,000 | sequential | 8 | 8.07 / 12.90 | 2.39 / 23.41 | 2.12 / 9.86 | 6 | 6 | 0 |
| 100,000 | sequential | 32 | 2.90 / 16.75 | 2.21 / 23.60 | 2.15 / 14.92 | 6 | 6 | 0 |
| 100,000 | sequential | 128 | 10.00 / 37.39 | 2.38 / 70.82 | 2.43 / 19.32 | 6 | 6 | 0 |
| 100,000 | random | 1 | 2.75 / 45.42 | 2.29 / 87.93 | 2.12 / 52.85 | 6 | 0 | 0 |
| 100,000 | random | 8 | 8.21 / 11.41 | 2.40 / 47.68 | 2.03 / 36.58 | 6 | 0 | 0 |
| 100,000 | random | 32 | 4.85 / 12.54 | 2.28 / 47.00 | 2.05 / 33.20 | 6 | 0 | 0 |
| 100,000 | random | 128 | 6.87 / 12.51 | 2.30 / 43.35 | 2.01 / 34.21 | 6 | 0 | 0 |
| 100,000 | duplicates | 1 | 3.59 / 45.65 | 2.33 / 71.86 | 2.30 / 32.89 | 6 | 0 | 0 |
| 100,000 | duplicates | 8 | 2.52 / 13.86 | 2.08 / 33.44 | 1.97 / 20.43 | 6 | 0 | 0 |
| 100,000 | duplicates | 32 | 6.58 / 15.24 | 2.22 / 34.95 | 2.15 / 20.21 | 6 | 0 | 0 |
| 100,000 | duplicates | 128 | 4.57 / 16.45 | 2.25 / 35.66 | 2.13 / 16.88 | 6 | 0 | 0 |
| 1,000,000 | sequential | 8 | 46.66 / 13.64 | 2.28 / 24.33 | 2.09 / 9.97 | 6 | 6 | 0 |

## Interpretation and limits

At 100000 random rows and 32 frames, five lookups used 11 logical page reads. In the duplicate workload the same number of probes used 3546 reads because the index still resolves every matching record. A 10% range at 32 frames yielded about 1.30 million rows/s for sequential keys and 60581 rows/s for shuffled keys. Adjacent keys in a shuffled heap frequently require different heap pages.

The million-row sequential tree had four levels. Its five probes took a median 0.3851 ms versus 1032.4099 ms for five scans. Building and synchronizing the tree took 41.99 seconds and opening it took 1.76 seconds. The million-row heap-only insert samples varied from 4.83 to 58.18 ms, so the apparent reversal in median insert overhead is not evidence that maintaining an index makes inserts faster.

The OS filesystem cache was uncontrolled. Logical reads are successful DiskManager calls, not physical device reads. Short probe batches, background builds and tests during parts of the main run, synchronization variability, a fixed order of workloads and three repetitions limit inference. These numbers characterize this machine and implementation. They do not establish tail latency, performance on cold storage or transactional throughput.

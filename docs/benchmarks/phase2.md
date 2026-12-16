# Phase 2 read experiment • 13 December 2026

**Historical measurement.** Run the commands below in an isolated export of `bba3019` with a fresh target directory. The raw buffer experiment has no relational transaction layer.

How does locality change elapsed time and the number of calls to DiskManager::read? The [release example](../../examples/buffer_bench.rs) compares direct and cached access in one process. The Phase 1 baseline is commit `ab7f3bf`. Both paths use its same production DiskManager and v1 codec in the Phase 2 build. The comparison uses the direct API in that build, without checking out another revision.

## Method

- Windows NT 10.0.26200, AMD Ryzen 5 5600H, 12 logical processors. Rust 1.100.1 stable x86_64-pc-windows-gnu, Cargo 1.100.1, default release profile. One application thread.
- Run `cargo run --release --example buffer_bench > target/phase2.csv` after building the project. The [recorded CSV](phase2.csv) includes round 0 warmups and five measured rounds per combination. Each round rotates which access mode goes first. Times are wall-clock nanoseconds for the whole trace.
- A temporary file contains a metadata block and 128 data pages of 4096 bytes, each with its own little-endian page ID in slot 0. Creation, writing, sync, trace generation, opening, pool construction and teardown are outside the timing. Each timed request fetches and checks the same four bytes. Frame population, checksum verification on reads and cache bookkeeping are timed. Every checked record matched. All timed workloads are read-only with zero logical writes.
- Each sample starts with an empty StrataDB cache. Windows filesystem caching was uncontrolled and likely warm from setup and prior samples. Direct access still benefits from that cache. Successful logical reads count DiskManager reads, including page validation. Hits reuse validated bytes. Physical disk I/O was not measured.
- Each trace has 4096 requests. Repeat cycles over four pages. Scan makes 32 sequential passes over all 128 pages. Random uses a deterministic linear congruential generator seeded with 0x5eed, taking the upper 24 bits modulo 128. Mixed uses the same generator, directing nine of each ten requests to pages 1–8 and every tenth to 9–128. All capacities replay identical traces.

## Results

Times below cover one trace. Rates use the unrounded median time. Counts and hit rates were identical across measured rounds. The range shows the minimum and maximum of five samples.

| Trace | Frames | Median ms | Range ms | Requests/s | Hits | Reads | Evictions |
|---|---:|---:|---:|---:|---:|---:|---:|
| repeat | 4 | 0.107 | 0.104–0.132 | 38,388,004 | 99.90% | 4 | 0 |
| repeat | 32 | 0.105 | 0.104–0.114 | 38,935,361 | 99.90% | 4 | 0 |
| repeat | 128 | 0.105 | 0.104–0.106 | 38,972,407 | 99.90% | 4 | 0 |
| repeat | direct | 28.374 | 28.110–29.844 | 144,358 | — | 4096 | 0 |
| scan | 4 | 33.080 | 29.418–38.563 | 123,823 | 0.00% | 4096 | 4092 |
| scan | 32 | 32.732 | 29.013–33.980 | 125,139 | 0.00% | 4096 | 4064 |
| scan | 128 | 1.596 | 1.533–1.841 | 2,566,899 | 96.88% | 128 | 0 |
| scan | direct | 33.718 | 32.091–34.369 | 121,479 | — | 4096 | 0 |
| random | 4 | 29.247 | 28.065–35.621 | 140,049 | 3.25% | 3963 | 3959 |
| random | 32 | 21.691 | 21.282–25.588 | 188,835 | 26.34% | 3017 | 2985 |
| random | 128 | 1.403 | 1.285–1.975 | 2,920,291 | 96.88% | 128 | 0 |
| random | direct | 30.730 | 28.256–36.178 | 133,290 | — | 4096 | 0 |
| mixed | 4 | 18.670 | 17.650–22.318 | 219,392 | 38.94% | 2501 | 2497 |
| mixed | 32 | 3.088 | 2.635–3.705 | 1,326,468 | 91.60% | 344 | 312 |
| mixed | 128 | 1.433 | 1.337–1.742 | 2,858,738 | 97.00% | 123 | 0 |
| mixed | direct | 30.913 | 28.603–34.480 | 132,503 | — | 4096 | 0 |

A four-frame pool served the four-page cycle after its first four reads. With 32 frames the mixed trace kept most hot pages resident. A scan with 32 frames evicted each page before its next use, saving zero reads. Its timing range overlaps direct access. With 128 frames the scan paid for one pass of reads and reused the pages for the other 31 passes.

The data set fits in 512 KiB of page payload space. The timings reflect validation, copying, system calls and lookup overhead on this machine. Short traces, process scheduling and uncontrolled OS caching limit generalization. These measurements do not establish write performance, tail latency, cold storage performance or an optimal capacity.

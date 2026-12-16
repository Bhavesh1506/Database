# Phase 8 • How much work shares one synchronization?

**Historical measurement.** Run the commands below in an isolated export of `a9b0fbb` with a fresh target directory. The current transaction harness also has a [Phase 10 run](phase10/transactions.csv).

Local Windows 10.0.26200, AMD Ryzen 5 5600H, Rust 1.100.1 x86_64-pc-windows-gnu release test binary. Phase 8 sources based on 8fcdc6c. Use PowerShell from the repository root.

```powershell
$env:STRATA_MEASURE="1"
cargo test --release --lib transaction_measurements -- --nocapture
Remove-Item Env:STRATA_MEASURE
```

[Harness](../../src/disk/measure.rs) • [Raw samples](phase8.csv)

One fresh database per sample. Create one integer table and optionally a unique index before timing. SQL strings for sequential integers starting at zero are prepared outside timing. Each trial times a single autocommit insert or one explicit BEGIN with N individual SQL inserts and COMMIT. Both paths use the same synchronized publication and checkpoint. Timing includes SQL parsing and execution. COMMIT timing is separate only for explicit batches. No separate autocommit commit latency was measured. The first round warms up. For rounds 1–5, times below are **median milliseconds (minimum–maximum)**. Samples run sequentially without clearing the OS cache. Sizes are bytes. Buffer counts in the CSV cover logical overlay activity as well as disk reads. The image peak includes statement savepoint versions at successful boundaries and excludes the serialized WAL.

After validating each batch, insert the next N keys under BEGIN and inject a test-only failure just after WAL publication. Time Database::open on a fresh pool, including validation, replay, sync, checkpoint and catalog/index bootstrap. Verify the resulting 2N rows. The two one-row recovery cases have identical setup. The CSV uses zero for inapplicable commit and recovery image counters. Recovery WAL size can differ from the first batch. This harness uses the release unit-test binary to isolate fault hooks from production.

| Frames | Indexed | N | Total ms | Commit ms | WAL | Peak images | Recovery + open ms |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1 | false | auto | 8.30 (7.54–8.34) | — | 8312 | 4096 | 15.81 (12.89–17.13) |
| 1 | false | 1 | 8.55 (7.92–10.28) | 8.50 (7.87–10.24) | 8312 | 4096 | 14.22 (13.10–15.12) |
| 1 | false | 10 | 8.05 (7.57–9.62) | 7.91 (7.41–9.46) | 8312 | 8192 | 14.07 (13.67–15.61) |
| 1 | false | 100 | 10.56 (10.07–12.04) | 9.19 (8.87–10.28) | 8312 | 8192 | 14.28 (14.03–16.12) |
| 1 | false | 1000 | 19.34 (19.01–21.86) | 8.82 (8.41–9.70) | 32984 | 32768 | 15.48 (13.54–18.64) |
| 1 | true | auto | 8.14 (7.77–9.02) | — | 12424 | 8192 | 11.35 (10.91–13.38) |
| 1 | true | 1 | 7.59 (6.94–8.73) | 7.48 (6.85–8.63) | 12424 | 8192 | 11.36 (10.21–16.18) |
| 1 | true | 10 | 7.77 (7.22–8.09) | 7.41 (6.75–7.67) | 12424 | 16384 | 12.16 (11.22–15.59) |
| 1 | true | 100 | 12.23 (11.36–13.15) | 7.82 (7.25–8.06) | 12424 | 16384 | 14.92 (12.67–30.32) |
| 1 | true | 1000 | 84.16 (77.37–87.40) | 8.93 (8.46–10.58) | 90552 | 98304 | 17.64 (14.60–20.90) |
| 32 | false | auto | 7.54 (7.07–8.00) | — | 8312 | 4096 | 12.79 (12.04–16.63) |
| 32 | false | 1 | 10.94 (8.07–11.81) | 10.87 (8.03–11.76) | 8312 | 4096 | 19.44 (15.39–29.64) |
| 32 | false | 10 | 9.27 (7.48–10.49) | 9.11 (7.30–10.35) | 8312 | 8192 | 13.12 (12.11–14.87) |
| 32 | false | 100 | 9.79 (9.58–10.44) | 8.78 (8.33–9.38) | 8312 | 8192 | 15.20 (12.94–21.09) |
| 32 | false | 1000 | 17.56 (16.48–18.33) | 7.99 (7.85–9.55) | 32984 | 32768 | 12.96 (11.40–13.98) |
| 32 | true | auto | 7.62 (7.32–9.32) | — | 12424 | 8192 | 10.43 (9.93–12.25) |
| 32 | true | 1 | 7.55 (7.22–8.65) | 7.48 (7.18–8.59) | 12424 | 8192 | 10.67 (10.14–12.23) |
| 32 | true | 10 | 7.92 (7.66–8.30) | 7.66 (7.42–8.03) | 12424 | 16384 | 11.47 (10.54–13.42) |
| 32 | true | 100 | 11.32 (10.19–11.53) | 7.83 (7.59–8.13) | 12424 | 16384 | 12.90 (12.40–17.29) |
| 32 | true | 1000 | 48.31 (46.19–48.95) | 9.79 (8.44–10.41) | 90552 | 98304 | 15.73 (13.37–16.75) |

With 32 frames and a unique index, a one-row explicit commit occupied 7.48 ms of 7.55 ms total. A thousand inserts took 48.31 ms including 9.79 ms to commit, about 20,700 inserts/s for this batch. The auto case measured one standalone insert at 7.62 ms. These samples measure different batch sizes, without extrapolating a thousand separate commits. Each batch pays for WAL synchronization, publication and database synchronization once. Repeated edits of one page share one final image. The first 100 indexed inserts still fit in the same two data images and one header. Larger batches add heap and tree pages, and opening with an index also verifies row references. Variability and filesystem behavior limit comparisons across machines. No power-loss resilience is inferred from timing.

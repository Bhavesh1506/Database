# StrataDB

A disk-backed, embedded relational database built from scratch in safe Rust 2024. The engine uses only the standard library. Follow one SQL statement from tokens to a checksummed page, then interrupt a commit and watch recovery replay it.

**Proposed v0.1.0 educational release** · [MIT license](LICENSE) · [Release notes](docs/release.md) · [Architecture](docs/architecture.md) · [Learning guide](docs/learning.md) · [Correctness review](docs/review.md)

```text
SQL shell / Rust API
       │
       ├── shared sessions → FIFO read or exclusive write lease
       ▼
parser → binder → logical plan → physical operators → result rows
                                      │
                            catalog · heap · B+ tree
                                      │
                        private pool + staged changes
                                      │
                 full-page redo → install → checkpoint
                                      │
                             4096-byte pages
```

## Quick start

Install stable Rust with rustup and a native linker. Python 3 with sqlite3 is optional for the verification and demo scripts. Run from the repository root.

```sh
rustup toolchain install stable --component rustfmt,clippy --no-update --no-self-update
cargo +stable build --release
python examples/portfolio.py
```

The [driver](examples/portfolio.py) runs a [SQL workload](examples/portfolio.sql), checks the original scores after rollback and reopen, then runs two concurrent readers and a waiting writer in a separate temporary database. For a persistent copy, choose a fresh path for the first command.

```sh
cargo run --bin stratadb -- league.strata examples/portfolio.sql
cargo run --bin stratadb -- league.strata
```

Try the following in the shell. The unique index on scores.id enables IndexLookup. The final read returns 35.

```sql
EXPLAIN SELECT points FROM scores WHERE id=2;
BEGIN;
UPDATE scores SET points=99 WHERE id=2;
SELECT points FROM scores WHERE id=2;
ROLLBACK;
SELECT points FROM scores WHERE id=2;
```

Use `.help` for commands. The [SQL subset](docs/sql.md) includes typed tables, nullable values, single-column indexes, inner joins, grouping, aggregates, ordering, limits and transactional DDL and DML. Run `cargo run --bin concurrency_demo -- accounts.strata` on a fresh path to inspect [session isolation](docs/concurrency.md).

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo test --release --workspace --all-targets --all-features
cargo build --bin stratadb
python tests/sqlite_diff.py
python examples/bank.py
cargo test --lib disk::crash
```

[Linux and Windows CI](docs/release.md#release-checklist) each passed 76 tests per profile and 3664 SQLite statement comparisons. Hard-link tests need a filesystem that allows creating aliases.

## Measurements

Run `cargo run --release --example release_bench` and `cargo run --release --example concurrency_bench`. Local release measurements on Windows with a Ryzen 5 5600H used one warm-up and three measured rounds. With 128 frames, the 100k × 32 equality join median fell from 510.44 ms forced nested to 62.46 ms hashed. ORDER BY on 100k rows with LIMIT 25 OFFSET 10 took 42.56 ms versus 98.39 ms forced full sort. An index scan returning 90% of 100k rows lost to the heap (72.29 vs 42.96 ms). On a separate 256-row fixture with 16 frames and ten single-statement transactions per round, one shared reader went from 1306 at c8d57ef to 3843 indexed lookups/s with reader reuse. See [workloads, regressions, raw CSV and SQLite reference](docs/benchmarks/phase10/) before comparing machines.

## Compatibility and failure model

Use [relational v2](docs/wal.md) with Database and the separate [raw format](docs/format.md) with DiskManager. Pages use explicit little-endian fields. Phase 10 changes no disk format. Copy a clean v1 database with Database::upgrade_v1 to a new path. Keep sidecars together. One owner supports overlapping readers or an exclusive writer. Transactions stage changes privately and synchronize redo before installing committed pages. Reopen after a publication failure to recover before retrying. Tests cover process exits. Power loss, concurrent writers, MVCC, multi-process sessions and general SQL compatibility are outside this release. Use disposable data.

## Storage demos

From this directory with stable Rust, rustfmt and Clippy installed, run

```sh
cargo build
cargo run --bin demo
cargo run --bin buffer_demo
cargo run --bin relational_demo
cargo run --bin index_demo -- --tree
cargo test --all-targets
```

All demos leave a new file in the temporary directory and print its path. To choose a path for the disk demo, run `cargo run --bin demo -- example.strata`. An existing file is refused. Use a fresh path each time.

The [index demo](src/bin/index_demo.rs) builds a tree over 2,000 rows, queries duplicates and ranges, changes records and checks its results against the heap after reopening with one frame. Omit `--tree` for shorter output. See the [index API](docs/architecture.md), [page format](docs/index-format.md), [trade-offs](docs/adr/0004-bplus-tree.md), [measurements](docs/benchmarks/phase4.md) and [raw CSV](docs/benchmarks/phase4.csv). Use the [historical Phase 4 checkout](docs/benchmarks/phase4.md) to reproduce the million-row index build. Its 12,372 nodes exceed the current 4096-page transaction limit. The release benchmark runs the million-row case on the heap only.

The [relational demo](src/bin/relational_demo.rs) creates two tables and reopens them with one buffer frame. Use Database for relational files and DiskManager for raw files. The APIs check distinct signatures. See the [table API and failure semantics](docs/architecture.md), [relational layout](docs/relational-format.md), [storage decisions](docs/adr/0003-heaps.md) and [heap measurements](docs/benchmarks/phase3.md). Reproduce the original heap timings with the pre-WAL checkout specified in the Phase 3 report.

The buffer demo uses one frame to show duplicate pins, a dirty eviction and a reload. See the [buffer contract](docs/buffer.md), [guard and LRU decision](docs/adr/0002-buffer-pool.md) and [read experiment](docs/benchmarks/phase2.md). Reproduce the experiment with `cargo run --release --example buffer_bench`.

Read the [Rust walkthrough](docs/learning.md), [architecture](docs/architecture.md), [format](docs/format.md), [decision record](docs/adr/0001-pages.md) and [roadmap](docs/roadmap.md). See [AGENTS.md](AGENTS.md) for the full quality checks. CI is configured for Windows and Linux.

Use one owner per file. Keep sidecars with their database. There is no MVCC or verified power-loss guarantee. Use disposable data.

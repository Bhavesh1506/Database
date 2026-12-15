# StrataDB

An educational embedded database in Rust 2024. Phases 0 through 9 cover disk pages, a bounded buffer pool, typed heap tables, a persistent catalog, single-column B+ trees, SQL, redo recovery and concurrent sessions. The engine uses only the standard library.

## Try concurrent sessions

Run `cargo run --bin concurrency_demo -- accounts.strata` with a fresh path. One owner admits multiple read-only transactions or one exclusive writer. See the [shared Rust API and isolation contract](docs/concurrency.md), [decision](docs/adr/0009-concurrency.md) and [reader scaling experiment](docs/benchmarks/phase9.md).

## Try SQL

Choose a fresh database path for the script. Reopen it interactively with the second command.

```sh
cargo run --bin stratadb -- school.strata examples/school.sql
cargo run --bin stratadb -- school.strata
```

Try `EXPLAIN SELECT name FROM students WHERE score >= 90;` and `.help`. See the [SQL reference and verification](docs/sql.md), [query walkthrough](docs/learning.md) and [release measurements](docs/benchmarks/phase6.md). Failed statements restore their savepoint. See the [transaction contract and v1 migration](docs/wal.md) before opening older files.

## Try transactions

```sh
cargo build --bin stratadb
python examples/bank.py
python tests/sqlite_diff.py
```

The [bank script](examples/bank.sql) transfers funds and rolls back an indexed edit. The driver checks a rejected multi-row insert and reopens the file, then runs process-exit tests. Python is only needed for these drivers. See [Phase 8 measurements](docs/benchmarks/phase8.md).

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

The [index demo](src/bin/index_demo.rs) builds a tree over 2,000 rows, queries duplicates and ranges, changes records and checks its results against the heap after reopening with one frame. Omit `--tree` for shorter output. See the [index API](docs/architecture.md), [page format](docs/index-format.md), [trade-offs](docs/adr/0004-bplus-tree.md), [measurements](docs/benchmarks/phase4.md) and [raw CSV](docs/benchmarks/phase4.csv). Reproduce with `cargo run --release --example index_bench`. Run the additional sequential million-row case with `cargo run --release --example index_bench -- --million`. Each takes several minutes.

The [relational demo](src/bin/relational_demo.rs) creates two tables and reopens them with one buffer frame. Use Database for relational files and DiskManager for raw files. The APIs check distinct signatures. See the [table API and failure semantics](docs/architecture.md), [relational layout](docs/relational-format.md), [storage decisions](docs/adr/0003-heaps.md) and [heap measurements](docs/benchmarks/phase3.md). Run `cargo run --release --example heap_bench` to reproduce the workload.

The buffer demo uses one frame to show duplicate pins, a dirty eviction and a reload. See the [buffer contract](docs/buffer.md), [guard and LRU decision](docs/adr/0002-buffer-pool.md) and [read experiment](docs/benchmarks/phase2.md). Reproduce the experiment with `cargo run --release --example buffer_bench`.

Read the [Rust walkthrough](docs/learning.md), [architecture](docs/architecture.md), [format](docs/format.md), [decision record](docs/adr/0001-pages.md) and [roadmap](docs/roadmap.md). See [AGENTS.md](AGENTS.md) for the full quality checks. CI runs on Windows and Linux.

Use one owner per file. Keep sidecars with their database. There is no MVCC or verified power-loss guarantee. Use disposable data.

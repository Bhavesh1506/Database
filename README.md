# StrataDB

An educational embedded database in Rust 2024. Phases 0 through 3 cover the engineering harness, disk pages, a bounded buffer pool, typed heap tables and a persistent catalog. The engine uses only the standard library.

From this directory with stable Rust, rustfmt and Clippy installed, run

```sh
cargo build
cargo run --bin demo
cargo run --bin buffer_demo
cargo run --bin relational_demo
cargo test --all-targets
```

All demos leave a new file in the temporary directory and print its path. To choose a path for the disk demo, run `cargo run --bin demo -- example.strata`. An existing file is refused. Use a fresh path each time.

The [relational demo](src/bin/relational_demo.rs) creates two tables and reopens them with one buffer frame. Use Database for relational files and DiskManager for raw files. The APIs check distinct signatures. See the [table API and failure semantics](docs/architecture.md), [relational layout](docs/relational-format.md), [storage decisions](docs/adr/0003-heaps.md) and [heap measurements](docs/benchmarks/phase3.md). Run `cargo run --release --example heap_bench` to reproduce the workload.

The buffer demo uses one frame to show duplicate pins, a dirty eviction and a reload. See the [buffer contract](docs/buffer.md), [guard and LRU decision](docs/adr/0002-buffer-pool.md) and [read experiment](docs/benchmarks/phase2.md). Reproduce the experiment with `cargo run --release --example buffer_bench`.

Read the [Rust walkthrough](docs/learning.md), [architecture](docs/architecture.md), [format](docs/format.md), [decision record](docs/adr/0001-pages.md) and [roadmap](docs/roadmap.md). See [AGENTS.md](AGENTS.md) for the full quality checks. CI runs on Windows and Linux.

Use one owner per file. There are no transactions, concurrent access guarantees or crash recovery. Use disposable data.

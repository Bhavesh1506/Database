# StrataDB

An educational embedded database in Rust 2024. Phases 0 and 1 cover the project harness and disk storage. The engine uses only the standard library.

From this directory with stable Rust, rustfmt and Clippy installed, run

```sh
cargo build
cargo run --bin demo
cargo test --all-targets
```

The demo leaves a new file in the temporary directory and prints its path. To choose a path, run `cargo run --bin demo -- example.strata`. An existing file is refused. Use a fresh path each time.

Read the [Rust walkthrough](docs/learning.md), [architecture](docs/architecture.md), [format](docs/format.md), [decision record](docs/adr/0001-pages.md) and [roadmap](docs/roadmap.md). See [AGENTS.md](AGENTS.md) for the full quality checks. CI runs on Windows and Linux.

Use one owner per file. There are no transactions, concurrent access guarantees or crash recovery. Use disposable data.

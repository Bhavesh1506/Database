# StrataDB

[![Rust CI](https://github.com/Bhavesh1506/Database/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Bhavesh1506/Database/actions/workflows/ci.yml)
[![Release](https://img.shields.io/badge/release-v0.1.0-11695B)](https://github.com/Bhavesh1506/Database/releases/tag/v0.1.0)
[![License](https://img.shields.io/badge/license-MIT-40588A)](LICENSE)

**An educational, disk-backed relational database built from scratch in safe Rust.** StrataDB implements its own page format, buffer pool, B+ trees, SQL executor, transaction manager and recovery protocol. The engine uses only the Rust standard library. SQLite serves as an external test oracle.

[Quick start](#quick-start) · [Inside the engine](#inside-the-engine) · [Benchmarks](#benchmarks) · [Verification](#verification) · [Learning guide](docs/learning.md) · [Release notes](https://github.com/Bhavesh1506/Database/releases/tag/v0.1.0)

| v0.1.0 milestone | Evidence |
| --- | --- |
| **76 tests** per build profile | Debug and release on [Ubuntu](https://github.com/Bhavesh1506/Database/actions/runs/49855073688/job/153624474424) and [Windows](https://github.com/Bhavesh1506/Database/actions/runs/49855073688/job/153624473794) |
| **3,664 statements** matched SQLite on each platform | [Four deterministic seeds](tests/sqlite_diff.py), including joins, mutations, transactions and reopen |
| **10 extra recovery runs** on Linux | Five per profile, seven tests per run, six test threads |
| **1 million rows** stored and scanned | [Heap-only scale experiment](docs/benchmarks/phase10/), 128 frames, 46,563,328-byte file |

## Quick start

Install current stable Rust with Cargo and a native linker. The shell runs without Python. These commands check out the [tested release](https://github.com/Bhavesh1506/Database/tree/v0.1.0) and create a local database. Use a fresh filename when loading the script.

```sh
git clone --branch v0.1.0 --depth 1 https://github.com/Bhavesh1506/Database.git
cd Database
cargo build --release --locked
cargo run --release --bin stratadb -- league.strata examples/portfolio.sql
cargo run --release --bin stratadb -- league.strata
```

The [portfolio script](examples/portfolio.sql) creates two teams, four scores and a unique index. In the shell, inspect the plan and try changing one score.

```sql
EXPLAIN SELECT points FROM scores WHERE id = 2;
BEGIN;
UPDATE scores SET points = 99 WHERE id = 2;
SELECT points FROM scores WHERE id = 2;
ROLLBACK;
SELECT points FROM scores WHERE id = 2;
```

Look for `IndexLookup` in the physical plan. The first read returns **99** inside the transaction. The second returns **35** after rollback. Use `.stats` to inspect buffer activity, `.help` for shell commands and `.exit` to close the file.

### Try a join

```sql
SELECT teams.name, SUM(scores.points) AS total
FROM scores JOIN teams ON scores.team = teams.id
GROUP BY teams.name
ORDER BY total DESC;
```

| name | total |
| --- | ---: |
| Red | 45 |
| Blue | 35 |

Blue has two scores, 35 and NULL. SUM skips the missing value. Prefix the query with `EXPLAIN` to see how StrataDB plans the equality join.

For an automated tour, run `python examples/portfolio.py` with Python 3. It verifies rollback after reopening, then runs two simultaneous readers and a queued writer against a separate database. The final 20 competing transfers preserve the total balance of 100.

## Inside the engine

```mermaid
flowchart TD
    A["SQL shell or embedded Rust API"] --> B["Direct handle or FIFO session lease"]
    B --> C["Parser → binder → logical plan"]
    C --> D["Physical plan and execution"]
    D --> E["Catalog, typed heap rows and B+ trees"]
    E --> F["Bounded buffer pool"]
    F -->|Read| G["4096-byte database pages"]
    F -->|Write| H["Private transaction images"]
    H -->|Commit| I["Sync and publish full-page redo"]
    I -->|Install and sync| G
    I -->|Replay on reopen| G
```

| Component | What it does | Read the source |
| --- | --- | --- |
| Storage | Versioned little-endian files, checksums, checked offsets, variable-length records and compaction that preserves live slot IDs | [Disk](src/disk.rs) · [Pages](src/page.rs) |
| Buffer pool | Configurable capacity, pin guards, deterministic LRU replacement, dirty write-back and hit/miss counters | [Buffer manager](src/buffer.rs) |
| Heap and catalog | Persistent schemas, typed rows, free-space tracking and generation checks on reused slots | [Catalog](src/catalog.rs) · [Heap](src/heap.rs) · [Row codec](src/row.rs) |
| B+ trees | Persistent single-column unique and duplicate indexes, exact and range lookups, splits, merges, redistribution and validation | [Tree](src/index/) · [Maintenance](src/database/indexes.rs) |
| SQL frontend | Tokenization, Pratt parsing, name resolution, type checking, logical plans and EXPLAIN | [Parser](src/sql/parser.rs) · [Binder](src/sql/binder.rs) |
| Query execution | Heap and index scans, residual filters, bounded hash joins with nested-loop fallback, grouping, full sort and Top-K | [Planner](src/sql/physical.rs) · [Executor](src/sql/execute.rs) |
| Transactions | Autocommit, explicit transactions, statement savepoints, private staging and rollback of row and schema changes | [Transactions](src/database/transactions.rs) |
| Recovery | Synchronized full-page write-ahead log, publication by rename, checkpointing and idempotent replay | [WAL](src/disk/wal.rs) · [Crash tests](src/disk/crash.rs) |
| Concurrency | Serializable database-wide locking, parallel readers or one exclusive writer, FIFO admission, timeouts and generation-aware reader reuse | [Sessions](src/shared.rs) · [Isolation contract](docs/concurrency.md) |

### SQL and Rust interfaces

The [SQL reference](docs/sql.md) covers CREATE TABLE, CREATE/DROP INDEX, INSERT, UPDATE, DELETE, SELECT, inner joins, WHERE, GROUP BY, HAVING, aggregates, ORDER BY, LIMIT/OFFSET and transaction control. Values include signed 64-bit integers, UTF-8 text, booleans and NULL. Arithmetic is checked. Integer AVG returns an exact fraction as text.

For embedded use, [Database](src/database.rs) owns one file and exposes SQL and typed row operations. [SharedDatabase](src/shared.rs) allows threads to create private sessions under one owner. The [architecture walkthrough](docs/architecture.md) traces a score lookup from a bound column to a generation-checked heap row.

## Benchmarks

**Where does an index help?** On 100,000 rows, an indexed midpoint lookup took 0.135 ms. Returning 90% of the same table through the index took longer than scanning the heap. The cost of fetching matching heap rows matters alongside the cost of finding keys.

| Query on 100k rows | Reference plan | Compared plan |
| --- | ---: | ---: |
| Midpoint equality | Heap scan 23.254 ms | Index lookup **0.135 ms** |
| Ordered 1% range | Heap scan 23.187 ms | Index range **0.806 ms** |
| Ordered 90% range | Heap scan **42.962 ms** | Index range 72.285 ms |
| Equality join with 32 right-hand keys | Nested loops 510.440 ms | Hash join **62.457 ms** |
| ORDER BY with LIMIT 25 OFFSET 10 | Full sort 98.388 ms | Top-K **42.559 ms** |

These are [Phase 10 measurements](docs/benchmarks/phase10/scale.csv) from the same Windows release build on a Ryzen 5 5600H with Rust 1.100.1 and 128 frames. Each query ran once to warm up and three more times for the median. Timings include parsing, execution and result construction. The OS cache and scheduling were uncontrolled.

### Reader scaling

Reader reuse checks the database identity, committed generation and WAL state under each new lease. A generation change triggers a fresh bootstrap. The [experiment](docs/benchmarks/phase10/) used 256 rows, 16 frames per worker and ten transactions per client. Values are median indexed lookups per second over three measured rounds.

| Readers | Statements per transaction | [Fresh workers](docs/benchmarks/phase10/before.csv) | [Validated reuse](docs/benchmarks/phase10/refresh.csv) |
| ---: | ---: | ---: | ---: |
| 1 | 1 | 1,306 | 3,843 |
| 4 | 1 | 3,575 | 7,912 |
| 8 | 1 | 4,392 | 6,295 |
| 8 | 8 | 33,174 | 55,699 |

Four readers outperformed eight on short transactions. Batching let eight readers share setup costs across more statements. See the [full report](docs/benchmarks/phase10/) for lock waits, mixed workloads, memory accounting, SQLite comparisons and regressions.

```sh
cargo run --release --example release_bench -- 10000
cargo run --release --example concurrency_bench
cargo run --release --features profile --example lifecycle
```

Omit `-- 10000` for the full scale experiment. The [historical million-row B+ tree](docs/benchmarks/phase4.md) used a pre-WAL checkout. Its 12,372 nodes exceed the current transaction staging limit for a single build. The v0.1.0 million-row benchmark covers the heap only.

## Verification

The [release workflow](https://github.com/Bhavesh1506/Database/actions/runs/49855073688) ran on [7cd8159](https://github.com/Bhavesh1506/Database/commit/7cd8159af9d6e4975f2f5d1ea49b38436a707191). To reproduce the main checks, install rustfmt and Clippy plus Python 3 with sqlite3. Hard-link tests require a filesystem that permits aliases.

```sh
rustup component add rustfmt clippy
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo test --release --workspace --all-targets --all-features
cargo build --bin stratadb
python tests/sqlite_diff.py
python examples/portfolio.py
python examples/bank.py
cargo test --lib disk::crash
```

The [bank demo](examples/bank.py) checks a transfer, a rejected multi-row insert and the balances after reopen. The crash suite interrupts child processes during WAL preparation, publication, installation and replay. [Randomized tests](tests/) also check row identity, page reuse, index contents and concurrent transfer totals against reference models.

## Operating limits

Use disposable data. A process crash and a machine losing power are different failure modes. StrataDB tests process termination and injected I/O errors. Hardware power-loss durability remains unverified.

- **Ownership.** One process owns the database. Readers can overlap. Writers require exclusive access. There is no MVCC, replication or network server.
- **Memory.** A transaction can stage at most 4096 data pages. The buffer limit excludes transaction images, metadata and materialized query results. There is no spill to disk.
- **SQL.** The dialect excludes outer joins, subqueries, window functions, floating-point types and implicit type conversions.
- **Files.** Use [relational v2](docs/relational-format.md) with Database and the separate [raw v1 format](docs/format.md) with DiskManager. Migrate a clean relational v1 file to a new path with `Database::upgrade_v1`.
- **Recovery.** Keep the database and sidecars together. If publication fails, close all owners, reopen and check the outcome before retrying. Read the [recovery contract](docs/wal.md).

## Explore the implementation

| Run from the repository root | What to watch |
| --- | --- |
| `cargo run --bin demo` | A binary record survives a close and reopen |
| `cargo run --bin buffer_demo` | A one-frame pool protects pinned pages and writes back a dirty victim |
| `cargo run --bin relational_demo` | Two tables reopen with a single frame |
| `cargo run --bin index_demo -- --tree` | A 2,000-row tree resolves duplicates, ranges and edits |
| `cargo run --bin concurrency_demo -- accounts.strata` | A queued writer takes priority over a later reader. Use a fresh path |

Start with the [Rust learning guide](docs/learning.md), then follow the [project roadmap](docs/roadmap.md), [architecture decisions](docs/adr/) and [correctness review](docs/review.md).

## License

[MIT](LICENSE) · Source distribution through [GitHub Releases](https://github.com/Bhavesh1506/Database/releases).

# Transaction and recovery contract

[Staging decision](adr/0007-transactions.md) • [Publication decision](adr/0008-wal.md) • [Implementation](../src/disk/wal.rs)

## Ownership and failure model

Phase 9 adds [shared sessions](concurrency.md) within one owning process. Recovery runs under exclusive ownership before the first lease. Individual reader workers cannot publish or replay logs. The transaction lifecycle below applies to the private Database used by an exclusive writer as well as the original single-session API.

A Database is one serialized session. SQL Session is a short-lived adapter borrowing it. Windows denies a second write open through file sharing. Unix uses a cooperative exclusive file lock. Use a stable local pathname and one owner. Never hard-link, rename, replace, copy live files or modify sidecars. A backup requires a successful clean close. Do not exchange logs between copies with the same identity. Raw STRATADB files retain the original nontransactional API. The two APIs reject each other's formats.

The protocol assumes atomic same-directory rename, successful file syncs that preserve data and size, stable directory entries and no unrelated corruption. Unix requests parent-directory sync after creation, publication and removal, and before replay. Windows uses file sync and same-directory rename without a portable directory barrier. The tested failure model is abrupt process termination and injected I/O errors. No OS crash, controller cache, hardware power-loss or physical sector guarantee is established. Initial database creation and offline migration can leave an incomplete new destination on failure. Keep the source.

## Transaction boundaries

Database::begin saves the starting metadata. A mutation outside BEGIN creates an implicit transaction. One SQL mutation can call several direct methods under the same statement savepoint. The buffer pool flushes into a private map of immutable encoded images on successful statements. Its own dirty frames also write there during eviction. Reads prefer frames then overlay then file. Allocation changes the overlay count. Both sync and Drop lack authority to publish it. A statement error invalidates every frame, restores the old map, page count, free pages, heap directories, generation bytes and tree state and leaves an explicit transaction usable. Explicit rollback and close discard all tentative work. Losing a handle discards active work too. A tentative table, index or row ID can be reused after rollback. Discard such IDs. A growing SQL update can move a record by deleting and reinserting under the savepoint. Direct update retains its stable-ID contract and can return Full.

Use set_staging_limit while idle for 1–4096 distinct data pages. Default 4096 × 4096 bytes = 16 MiB. A statement snapshot shares Rc images until replacement, adding at most another 16 MiB of image payload. The frame pool and existing query limits are separate. Catalog snapshots and map bookkeeping scale with database metadata and staged page count. The WAL encoder uses up to 16,846,952 bytes for a transaction. Recovery holds bounded log bytes and decoded images. No disk spill. Exceeding the overlay limit rejects the statement. peak_staged_bytes reports peak distinct live image payload across successful statement boundaries including retained savepoint versions. This excludes allocator overhead, temporary blocks, WAL serialization, metadata and frames.

## Binary formats

All offsets are zero-based. Integers are unsigned little-endian. Page size is 4096. Relational v2 block zero keeps STRATARE at 0..8, u16 version 2 at 8, u16 size at 10, u32 count of data pages at 12, existing [block checksum](format.md) at 16, immutable 16-byte identity at 20..36, u64 last installed transaction at 36 and zeros from 44. Two independently seeded RandomState hashes supply the identity for accidental mismatch detection. This is not authentication. Data pages stay SLOT v1. Transaction numbers increase from the installed generation and may skip aborted attempts. Unpublished IDs can be reused on reopen.

Opening v1 reports UnsupportedVersion. For a clean offline Phase 6 file call `Database::upgrade_v1("old.strata", "new.strata", 32)?`. This checks geometry and page checksums, copies pages to a new file with fresh identity and generation zero, synchronizes and runs normal open validation. Existing destinations are refused. Preserve the original until the new file has been verified.

For a path D, the published log is D.wal. The reserved work file is D.wal.<identity>.pending with the identity interpreted as a little-endian u128 printed as 32 lowercase hex digits. Each log contains one transaction.

| Header offset | Field |
|---|---|
| 0 | eight ASCII bytes STRATWAL |
| 8, 12 | u32 version 1, u32 header length 64 |
| 16 | 16 identity bytes |
| 32, 40 | u64 previous generation, u64 transaction ID |
| 48, 52 | u32 record count including block zero, u32 previous data page count |
| 56 | u64 final file length including block zero |

Exactly 2–4097 records follow, each 4112 bytes. The four u32 fields at offsets 0, 4, 8 and 12 are type 1, length 4112, page number and the checksum copied from image byte 16. Bytes 16..4112 hold the whole sealed image. Page zero comes first. Data IDs strictly increase, fit the final count and cover every new allocation. The first image must equal the reconstructed final header.

The 24-byte trailer has u32 type 2 at 0, u32 length 24 at 4, repeated u64 transaction ID at 8 and u64 FNV-1a at 16 over every preceding byte including the first 16 trailer bytes. The seed is 14695981039346656037 and multiplier 1099511628211 modulo 2^64. No trailing bytes are allowed.

## Commit and restart

1. Finish statement write-back, freeze the overlay under exclusive Rust access and encode the ordered images and commit trailer. Empty transactions need no WAL.
2. Exclusively create pending, write header, images and trailer, then sync and close it. Until rename, no database write is authorized. Even a complete pending file is uncommitted.
3. Publish by rename and complete the directory barrier where available. A publication error can be uncertain. A successful barrier establishes commitment under the stated assumptions.
4. Set final length, overwrite pages at ID × 4096, install count, checksum and generation, sync the database, remove the WAL and complete the directory barrier. Every successful write commit includes this checkpoint. No separate checkpoint command is needed.
5. Publication-path errors block the handle. CommitFailed distinguishes aborted preparation, uncertain publication and committed work requiring checkpoint completion. Close or drop and reopen. Never blindly retry a transfer. An error after removal can leave no WAL because the database has already synced.

Before catalog bootstrap, validate a published log in full. Require a matching identity, previous or final header, or a torn header made of corresponding old and new bytes. Reject valid headers of other generations. File length must be between initial and final sizes. A truncated or malformed published log is an error even if it resembles an interrupted write. Preserve it. Only the private pending name can be discarded. Reapply absolute images, length and header, then use the same sync and checkpoint sequence. Repeated interruption before database sync leaves the published WAL available. Repeated installation yields the same bytes. Ordinary bootstrap then validates heap, catalog and indexes. Lost logs, damaged identity, arbitrary corruption in untouched pages, malicious rewrites and mismatched backups cannot be repaired by this protocol.

## Reproduction

- `cargo test --lib disk::crash` runs injected errors and separate child processes exiting without Rust destructors. The bank transfer builds an audit table and forces index growth in one transaction. The harness checks both balances, count, sum, catalog, tree height and all index references. It interrupts replay twice and exercises truncated, damaged, unrelated and stale logs.
- `cargo test --test transactions` covers the one-frame overlay, rollback of relocation, merges and rebuilding, and a vector model with seed 741.
- `cargo build --bin stratadb`, `python examples/bank.py` and `python tests/sqlite_diff.py` exercise the shell, reopen and the external reference. SQLite seeds 7943, 20261213, 104729 and 881726 each run 916 statements, including 20 explicit transactions. The reference uses its native autocommit mode.
- See [measurements](benchmarks/phase8.md) for the bounded release run.

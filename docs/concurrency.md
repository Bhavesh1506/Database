# Shared sessions • Phase 10

The [design decision](adr/0009-concurrency.md) selects private workers and strict database-wide locking. A SharedDatabase is the only owning handle for a file. Create one or open it after the previous owner has closed. Pass clones into threads and create a SharedSession inside each thread. Session IDs are unique within that owner. No public operation accepts another session's transaction ID.

```rust
use stratadb::{SharedDatabase, sql::SqlResult};
use std::{thread, time::Duration};

fn read(db: SharedDatabase) -> SqlResult<()> {
    let mut session = db.session()?;
    session.set_timeout(Duration::from_secs(2));
    session.execute("BEGIN READ ONLY")?;
    let rows = session.execute("SELECT balance FROM accounts WHERE id=1")?;
    session.commit()?;
    println!("{:?}", rows.rows);
    session.close()?;
    Ok(())
}

fn pair(db: SharedDatabase) -> SqlResult<()> {
    let copy = db.clone();
    let a = thread::spawn(move || read(copy));
    let b = thread::spawn(move || read(db));
    a.join().expect("reader failed")?;
    b.join().expect("reader failed")?;
    Ok(())
}
```

Run `cargo run --bin concurrency_demo -- accounts.strata` with a fresh path. The [demo](../src/bin/concurrency_demo.rs) shows two simultaneous transactions, a queued writer, a timed-out late reader and competing transfers. Each run creates a new database. The existing SQL shell remains a single owner.

## Admission and isolation

| Request when idle | Access held |
|---|---|
| SELECT or EXPLAIN SELECT | Shared through result materialization |
| Standalone DML or DDL | Exclusive through autocommit and checkpoint |
| BEGIN or BEGIN TRANSACTION | Exclusive immediately through transaction end |
| BEGIN READ ONLY or BEGIN TRANSACTION READ ONLY | Shared through transaction end |

Binding, catalog lookup and reads happen under the lease. Parsing can precede it. Explicit transactions retain access across statements and ordinary statement errors. SQL COMMIT and ROLLBACK affect only that session. Rust also exposes begin, begin_read_only, commit, rollback and close. End a read-only transaction before requesting write access. Nested transactions and upgrades fail. There is one isolation policy.

Among supported sessions, this provides serializable execution at transaction granularity. Concurrent readers see a stable committed state. A writer reads its private changes and excludes other readers and writers. No writer can change a previously read value or insert a phantom during a read transaction. To avoid lost updates across read-modify-write sequences, place all steps inside one write transaction. Two separate autocommits leave a gap for another transaction.

## Waiting and ownership

The order is OS file ownership, then a logical lease, then private database operations. The queue mutex protects admission, status and release. Condvar waiting releases that mutex. No queue mutex is held during storage access. FIFO grants allow a run of readers up to the next writer. New readers cannot overtake that writer. Progress requires scheduled threads and eventual release by current holders. A five-second default wait can be changed with set_timeout. Zero tries immediate admission. Timeout removes the request and wakes successors. This bounds queue waiting subject to scheduling, not query execution, file I/O or the duration of another transaction. No forced revocation or asynchronous cancellation.

Do not hold one lease while synchronously waiting for another session to finish conflicting work. This application-level cycle can end in timeout. Avoid unrelated blocking work in a transaction. Release via commit, rollback or close. Dropping a session abandons staged work. Deliberately leaking an active session can strand a lease. Observe locks(), mode(), last_lock_wait(), last_contended() and resident_page_bytes() for diagnostics.

[Owner](../src/disk.rs) retains a duplicate of the initially locked handle through all session lifetimes. Windows limits file sharing to reads. Unix requests a cooperative exclusive file lock. Competing StrataDB opens must fail even through a second name for the same live file. Read workers use separate read-only handles and no log publisher. The sole writer duplicates the owner handle and has exclusive use of its seek position. The raw API requires a different signature and cannot open relational v2 data for page edits. This does not protect against external software editing files, bypassing advisory locks or opening raw file bytes. Cross-process sessions are unsupported. Use a single stable local path. Do not hard-link or rename a working database. After termination, different hard-link names could select different WAL paths. Sidecars must remain with their original file.

## Cache and recovery

Each grant checks identity, generation floor, absence of published redo, header integrity and size and committed generation. Only a successful read can leave a private idle worker, at most one per session and eight per owner. A changed generation replaces all derived state. Writers always bootstrap. See [reader reuse](adr/0010-reader-reuse.md) and [measurements](benchmarks/phase10/).

The owner runs [recovery](wal.md) before sessions are available. Writer access extends through WAL sync, publication, installation, database sync and checkpoint. A publication failure, unwind during publication or worker bootstrap failure blocks future grants. Queued clients receive RecoveryRequired. Drop all sessions and owner clones before reopening. The OS ownership lock spans the blocked interval. Unwinding outside publication discards local staged data on abandonment. Never blindly retry an uncertain commit.

## Verification

- `cargo test --lib shared::tests` pauses two indexed queries inside actual page reads and requires both arrivals before release.
- `cargo test --test concurrency` checks isolation, timeouts, FIFO behavior, aliases, rollback and seeded transfers. Seeds 9001–9006 drive four writers and two readers. A separate integer model applies the committed deltas, which commute across writer schedules.
- `cargo test --lib disk::crash` includes competing process opens, interrupted shared publication and replay, and injected failures while a reader waits. Child deadlines and channel waits are bounded.
- [Ubuntu and Windows CI](release.md#release-checklist) passed these tests. Hard-link creation requires filesystem permission.

Ubuntu observed WouldBlock on [immediate reopen](https://github.com/Bhavesh1506/Database/actions/runs/49853971209/job/153620581120) and [migration](https://github.com/Bhavesh1506/Database/actions/runs/49854493232/job/153622420338). A concurrent Unix child can inherit another test's locked file. Protecting only the spawn call did not eliminate the failure. The unit test harness now separates parent lock probes from the full child lifetime. The competing child still attempts to open the database while its parent owns it. Production opens keep their single nonblocking lock attempt. Linux CI runs the crash suite five additional times per profile with six test threads.

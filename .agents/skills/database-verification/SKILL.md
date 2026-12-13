---
name: database-verification
description: Verify StrataDB changes, audit correctness and database invariants, reproduce defects, run Rust quality checks, differential tests, and controlled crash or corruption tests.
---
# Database verification

1. Read the requested acceptance criteria, applicable instructions and relevant implementation/specifications. Inspect the diff and existing tests. Identify failure modes rather than counting tests alone.
2. Run focused checks, then repository-wide formatting, Clippy and tests as specified in AGENTS.md. Record commands, exit status and real results. Report environmental blockers and coverage gaps; never present skipped tests as passes.
3. Where applicable, add or propose independent tests that would fail on broken behavior. Do not weaken existing assertions to accommodate the implementation. If acting as a read-only reviewer, use a disposable copy or report proposed tests without editing the repository.
4. Match test types to implemented capabilities:
   - Storage: round trips, reopen, full/empty pages, zero/oversized records, malformed metadata, truncated files, invalid IDs, compaction and deterministic randomized sequences against a simple in-memory reference.
   - Index: compare ordered operations to a reference map; verify structural invariants after splits/deletes, range boundaries and reopen. Test the declared duplicate policy.
   - SQL: compare the supported subset with SQLite using equivalent schema/data/types. Normalize unspecified row ordering and compare error semantics only where promised. Include negative and boundary queries.
   - Recovery (once implemented): inject failures at declared write/sync/checkpoint boundaries. Use isolated child processes and temporary files. Reopen, check committed/uncommitted outcomes and replay twice. Clearly distinguish simulated I/O failures, process kills and actual power failures.
   - Concurrency (once implemented): exercise readers/writers, contention and declared isolation invariants with bounded waits; report nondeterminism and test limitations.
5. For suspected bugs, reproduce with the smallest test and identify root cause. Separate confirmed defects, plausible risks and untested hypotheses. Fix only if requested; otherwise report.
6. Handoff: list findings by impact, source locations, reproduction steps, exact results and residual limitations. A green test suite is evidence for tested behavior, not proof of all database guarantees.

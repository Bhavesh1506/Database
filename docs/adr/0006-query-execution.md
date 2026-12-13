# 0006 • Stream scans and retain a residual predicate

Accepted for Phase 6. The existing storage cursors borrow Database and yield owned rows. Use a boxed fallible iterator for each access path and inner join. This keeps the executor independent of concrete cursor types and lets LIMIT stop an unordered scan early. Dynamic dispatch costs one indirection. The public Output owns its rows so the caller can release the session before using them.

## Access decision

[choose](../../src/sql/physical.rs) handles a single source. Inspect AND terms for an indexed column on the left and a compatible literal on the right. Equality or coincident included bounds win, otherwise use the first eligible range in catalog traversal. Later constraints may replace a bound on the same side. Each extracted condition is necessary, so a looser range is safe. Never extract a branch inside OR. IS NULL probes the NULL key and IS NOT NULL starts above it. Ordinary comparisons to NULL supply no bound. Oversized text literals supply no bound either.

Always evaluate the whole filter again. For example, a scan below 90 also reads NULL keys and comparison with NULL yields UNKNOWN. Keep joins and potentially failing filter arithmetic on the heap so narrowing cannot hide arithmetic errors on excluded rows. No cardinality estimates, index intersection or sort elimination. The [measurements](../benchmarks/phase6.md) cover selective probes only. EXPLAIN uses the same decision as execution. Forced heap sessions provide a comparison path.

## Evaluation and ownership

Use checked integers, three-valued predicates and byte comparisons consistent with index ordering. A reduced rational string keeps AVG exact using the current Value variants. It sacrifices numeric ordering and arithmetic on averages. See [SQL semantics](../sql.md).

Materialize each inner relation once for simple nested loops. Hash groups retain contributing rows so expressions can reuse the scalar evaluator. Sort retains keys with projections. These choices avoid disk spill formats and extra page pins at the cost of memory and potentially quadratic join work. Group state has a separate estimated 64 MiB budget from the shared result, sort key and join input budget. Mutation targets have their own estimate. These limits exclude allocator overhead and temporary values.

UPDATE and DELETE finish a heap scan under a shared borrow before taking mutable access. Evaluate assignments against the old row and validate encoded replacements before applying them by generation-checked RowId. This prevents revisiting a moved key. Keep uniqueness and index maintenance in Database. Storage failures and late constraint violations can leave earlier changes applied. No statement rollback or format changes.

# 0011 • Restrict join candidates and ordered results

Accepted for Phase 10. [Measurements](../benchmarks/phase10/) show that building every pair and sorting every projected row dominated these two workloads. Keep the logical plan, binder types and persistent format unchanged.

For an inner join with a direct equality across inputs, build buckets over the already materialized right input. Store indexes into the vector. Link duplicates in reverse construction order so iteration follows scan order. Skip NULL keys and re-evaluate the complete ON condition on each candidate. Eager arithmetic could fail even on an unmatched pair, so retain nested loops for such predicates. Use checked size arithmetic and an estimated 8 MiB auxiliary budget shared across joins (128 bytes per right row plus string key bytes). Fall back on unsupported predicates, excessive estimates or failed hash reservation. EXPLAIN shows eligibility before runtime sizing. This estimate cannot cap process memory.

For ordered queries with 1 ≤ K = LIMIT + OFFSET ≤ 4096, partition at twice K retained rows, discard the suffix and sort the finalists. An input ordinal breaks ties consistently with stable full sorting. A discarded row already has K predecessors, so later input cannot put it back in the result. Still evaluate expressions for every qualifying row. Preserve the existing comparator, NULL placement and final slicing.

The [forced paths](../../tests/optimization.rs) compare results without a second implementation of SQL semantics. Index order alone does not prove equivalent tie order. The measured broad range penalty warrants further planner research but does not justify a universal selectivity cutoff.

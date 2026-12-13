---
name: database-implementation
description: Implement or modify StrataDB storage pages, disk and buffer managers, B+ tree indexes, SQL execution, transactions, recovery, or architectural interfaces using explicit invariants and phased development.
---
# Database implementation

1. Read applicable AGENTS.md, current roadmap, architecture, and relevant format/transaction specifications. Inspect existing source and tests; do not assume planned modules exist.
2. Identify the requested phase, public interfaces, acceptance criteria, invariants and failure modes. Record material design choices in a short ADR when warranted. Keep scope narrow; do not build future layers just to complete a scaffold.
3. Define a small testable design. Add tests for normal behavior, boundary conditions and errors. Use deterministic seeds for randomized cases. Implement incrementally and run targeted tests.
4. Check the applicable layer-specific invariants below. Document any intentionally unsupported behavior. Avoid introducing a dependency solely to implement the core algorithm.
5. Update specifications if behavior or disk format changes. Invoke database-verification; report evidence and limitations. Do not advance phases without a user request.

## Layer invariants (only those relevant to current scope)
- Disk: checked page-ID-to-offset arithmetic, complete reads/writes, explicit sync boundaries, version/length validation and clear handling of partial/truncated input. Page allocation metadata must agree with file layout or fail explicitly.
- Slotted pages: all offsets and lengths in bounds; metadata, free space and live records do not overlap; compaction preserves live IDs and bytes; deletion/reuse policy explicit; failed operations leave valid state.
- Buffer pool: bounded frames; one cached frame per page; pinned frames cannot be evicted; dirty data is not discarded on a failed flush; return a defined error if all frames are pinned; never bypass recovery rules.
- B+ tree: sorted keys, valid child ranges, equal leaf depth, explicit separator convention, occupancy rules with root exceptions, correct leaf links, persistent root metadata. Test split, merge, redistribution, root collapse, duplicates and reopen when supported.
- SQL: tokenizer/parser consumes valid input completely; schema binding rejects invalid columns/types; explicit NULL/ordering/duplicate semantics for supported subset; update indexes consistently with rows; optimizer must preserve results.
- Transactions/recovery: define atomicity and isolation model first. For initial redo-only, no-steal design, stage updates privately; persist valid WAL and commit marker before applying pages; replay committed records idempotently; checkpoint only after required durable writes; reject or safely handle incomplete/corrupt log tails according to spec. Do not infer power-loss safety from process termination tests.
- Concurrency: declare lock ownership and order, shared-state invariants and isolation guarantees; avoid holding locks across unnecessary I/O; test competing operations and failure paths. Do not add MVCC unless requested.

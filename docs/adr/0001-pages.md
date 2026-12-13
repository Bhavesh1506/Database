# 0001 • Use fixed blocks and stable slot numbers

Accepted for format v1, Phases 0–1.

Variable-length records move when holes are reclaimed. An ID containing a byte offset would become stale on compaction. A directory entry costs four bytes and lets a (page ID, slot) pair survive moves. Reusing deleted slots bounds directory growth. A caller must discard deleted IDs because reuse can make them point to unrelated bytes. Generation counters would require more space and a compatibility decision.

Use explicit little-endian fields and a dedicated metadata block so readers can check format and file length without scanning records. This costs one block per file and a header rewrite per allocation. Both are acceptable for this first storage layer.

Use one page of scratch memory for compaction. Building a fresh image avoids overwriting a source record before it is copied. The extra copy is bounded. Revisit only with measurements.

The caller explicitly writes and synchronizes pages so errors can propagate through Result. Transactions and recovery require a separate design before any durability guarantees.

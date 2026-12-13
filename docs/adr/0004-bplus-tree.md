# 0004 • Page-based B+ trees with one entry per live row

Accepted for Phase 4. [Exact layout](../index-format.md) and [tests](../../tests/index.rs).

## Goals and representation

Keep the Phase 3 heap authoritative. Each tree page holds one ordinary SLOT record. The page codec, checksums, replacement policy and file header stay unchanged. The buffer pool is the only path to tree pages. The database keeps descriptor information, a set of page IDs per tree for ownership checks and a vector of reusable IDs. The searchable entries live in nodes on disk. A hash set of IDs cannot answer a key query.

A unique logical key plus a posting list would save space for popular values. Long lists would require overflow management, special deletion rules and another cursor. We chose a single lexicographic pair of encoded key and generation-protected RowId for each live row. Duplicates split like any other entries. The cost is repeated key bytes. A unique index checks non-NULL keys before heap mutation and permits multiple NULLs. Explicit NULL bounds are distinct from open bounds.

Each internal entry gives the exact minimum pair of one child and its page ID. This repeats the leftmost minimum but makes two adjacent children easy to join, split or redistribute. Descend through the last minimum at or below the pair, falling back to the first child. An inclusive lower key bound starts at the last child minimum strictly below that logical key, or the first child. This can read a predecessor leaf but cannot skip the first duplicate. An exclusive bound can skip all equal minima.

## Byte budgets and editing

Variable-length keys rule out simple entry-count splitting. An entry is at most 405 bytes. A non-root needs 1352 of 4058 available bytes. Cutting a combined or overflowing node just after crossing half its encoded size leaves at least 1624 bytes on the smaller side. An underfull sibling pair is merged when it fits, otherwise both halves are repacked. Replacing a minimum can change a branch's size without changing its child count, so both insertion and deletion check every affected ancestor for underflow and overflow. A single remaining child becomes the new root. An empty tree has one empty leaf.

A mutation owns decoded ancestor nodes and positions while descending. They are scratch copies bounded by the height limit, with no persistent cross-page borrows. One guard at a time permits one-frame operation, at the price of rereads on ascent. Reads decode a bounded node before binary search. Iteration retains the current leaf's remaining entries and releases its guard before heap resolution.

## Catalog and failure decisions

Reserve fresh descriptor IDs permanently. Recycle retired node pages within the index layer using explicit free markers. Rebuild creates a second tree from a streaming heap scan, publishes its root under the same descriptor ID, then retires the previous nodes. This needs temporary space but avoids destroying the old tree on ordinary build validation failures. Construction uses repeated insertions. Bulk loading is deferred.

Validate structure and heap correspondence on every open. Extra startup reads, especially random heap fetches, are deliberate until there is a recovery design. Operations touching multiple pages cannot be atomic with the current write-back pool. A failed maintenance operation disables subsequent indexed queries and edits on that handle. Reopen rejects a mismatched database. Neither detection nor rebuild of a healthy tree is crash recovery.

## Future extensions

A future multi-column codec will need unambiguous component boundaries, a key version and a metadata extension for ordered column IDs. Keep the logical encoder separate from RowId ordering. No composite keys, SQL planner or transactional behavior are implemented.

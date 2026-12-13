# 0003 • Catalog bootstrap, typed rows and heap identity

Accepted for Phase 3. See the [byte layout](../relational-format.md).

## File identity and catalog

Choose a distinct relational signature and independent v1 record tags. A marker in a raw record alone could collide with arbitrary binary user data. Keep the physical page codec and all original raw API semantics. Each table gets one descriptor page. Its ID equals that page number, so creating a table needs no separate counter update. Column IDs are persisted one-based ordinals. This spends a page per schema and assumes no page recycling, ALTER or DROP in this phase.

## Organization

A linked heap can follow a root without scanning unrelated tables, but extending a chain changes a predecessor and a new page. It also needs cycle detection and careful pin handling. A separate centralized directory likewise needs multiple page writes and growth rules. Choose a distributed persistent directory instead. Each heap page declares its owner in slot zero. Each live row repeats that owner. Opening the database walks the finite physical page range once, checking descriptors and rows and rebuilding per-table vectors of page IDs and usable space.

This trades startup work and one in-memory entry per page for no pointer chains and no updates to another page when a table grows. Table name lookup is linear, table and page ID lookups use binary search on ascending IDs. Placement searches backward for space including reclaimable holes. A full search costs linear time in table pages. No row ordering is promised beyond physical page and slot order for a given scan.

## Identity, update and space reuse

Never reusing deleted heap slots would avoid stale references, but repeated delete/insert cycles would consume the slot directory even on otherwise empty pages. Use a u64 page-local high-water counter, incremented for each insert, and store the reserved generation with the record. Refuse overflow. The counter remains after deletion. Stale IDs cannot identify new occupants after normal reuse, compaction and reopen. This guarantee assumes one owner, the same file history and successful persistence.

Update the current slot only. Repack variable-size changes in a scratch page and publish it only when everything fits. A growing row can receive Full even if another page has room. Returning a new ID during relocation would complicate failure handling with one frame and could leave duplicates. A future index must store complete row references and explicitly maintain changed keys and deletions. No index maintenance is provided here.

## Representation

Rows carry a count and type tags to detect incompatible shapes. A null bit in each tag distinguishes absent values from empty text and false. Small per-value overhead buys simple validation. The catalog supplies column names, order and required fields. Identical column types alone do not establish table identity, so heap ownership is checked separately.

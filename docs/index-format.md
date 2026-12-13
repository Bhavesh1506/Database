# Index records v1

[Relational v1](relational-format.md) keeps the STRATARE file header and 4096-byte SLOT pages. Each index page uses exactly one live slot, slot 0. The four-byte record tags below include their version. Unknown tags, extra fields, invalid lengths and unsupported key versions are errors. All integers are unsigned little-endian unless specified. All offsets start at zero within the slot payload.

## Descriptor IDX1

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 4 | ASCII IDX1 |
| 4 | 4 | Index ID equal to the descriptor page number |
| 8 | 4 | Earlier owning table descriptor ID |
| 12 | 2 | One-based column ID in that schema |
| 14 | 1 | Unique flag, 0 or 1 |
| 15 | 1 | Key codec version, 1 |
| 16 | 4 | Root node page ID, nonzero |
| 20 | 1 | Index name length N in bytes |
| 21 | N | UTF-8 name, same rules as table names, globally unique among indexes |

The column supplies type and nullability. IXD1 alone marks an unpublished or dropped descriptor. That ID is never reassigned. IXF1 alone marks a free node page. Reopen gathers these pages and future tree allocations consume free IDs before appending. Reuse can put a node physically before its descriptor. A dropped index releases its nodes but leaves a tombstone. No file truncation.

## Node header

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 4 | IXL1 leaf or IXB1 internal |
| 4 | 4 | Owner index ID |
| 8 | 4 | Next leaf page ID, 0 at end or in any internal node |
| 12 | 2 | Number of entries |
| 14 | variable | Consecutive entries with no padding |

A page has 4096 − 20 header − 4 slot − 14 node header = 4058 entry bytes. A non-root page must use at least 1352 entry bytes. A root leaf may be empty. A branch has at least two children. Trees are limited to 32 levels, well beyond the fanout required by the u32 page space.

## Entry

| Relative offset | Bytes | Field |
|---:|---:|---|
| 0 | 2 | Key byte length K including tag |
| 2 | K | Encoded logical value |
| 2 + K | 4 | Heap page ID |
| 6 + K | 2 | Heap slot, nonzero |
| 8 + K | 8 | Heap generation, nonzero |
| 16 + K | 4 | Internal nodes only, child page ID |

The table ID is implicit in the descriptor. Sort by key bytes first, then numeric page ID, slot and generation. No two pairs may be equal. Every internal entry repeats exactly the smallest pair in the referenced subtree. Internal entries include the first child's minimum. All leaves are at the same depth and the forward chain must match the left-to-right traversal exactly. No child page may be visited twice. Every owned page must be reachable.

## Key bytes

| Tag | Payload | Order |
|---|---|---|
| 00 | None | NULL first, stored only for nullable columns |
| 01 | 8 bytes, signed i64 sign bit flipped, big-endian | Numeric ascending, including negatives |
| 02 | 0–384 bytes of valid UTF-8 | Unsigned lexicographic bytes, case sensitive, shorter prefix first, no locale rules or normalization |
| 03 | One byte, 0 or 1 | False before true |

A non-NULL key must match the column type. K is at most 385. Length fields are excluded from comparisons. For integers the payloads for the smallest value, −1, 0 and the largest value start with 00, 7F, 80 and FF respectively. Text limits apply to UTF-8 bytes, including query bounds. Longer values remain legal in unindexed columns subject to the row limit.

Queries use Rust Bound values. Included accepts all ties, Excluded skips all ties and Unbounded imposes no limit. Reversed and empty intervals yield no rows. Exact lookup uses the same key included at both ends. A NULL lookup finds NULL entries. Unique constraints allow repeated NULLs. No SQL equality semantics are implied.

## Validation

Bootstrap collects descriptor, node and free IDs in one pass. It then checks every tree structurally and verifies its rows. Structural checks include the page checksum and physical ID, record shape, membership, ownership, ordering, occupancy, exact minima, leaf depth and adjacency, global uniqueness and full reachability. Validation bounds recursion and tracks visited page IDs. Cursors bound descent depth and forward hops.

Full verification compares heap and index counts and resolves every entry through the heap, checking generation and re-encoded key. Strict pair order excludes duplicates of the same key and ID. Since a live row has exactly one valid key for this index, these checks also detect omitted rows. Coordinated replacement of valid data, including reverting an entire file, remains outside the detection guarantee.

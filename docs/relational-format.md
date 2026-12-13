# Relational format v1

All offsets are zero-based in bytes. Integers are little-endian, unsigned except for signed row integers. Sortable index keys have a separate [versioned encoding](index-format.md). Strings are exact UTF-8 bytes. A record must end immediately after the last specified field.

## File and bootstrap

Block 0 follows [the raw layout](format.md) with magic `STRATARE` at bytes 0–7, version 1 at 8, page size 4096 at 10, data page count N at 12, the same checksum at 16 and zeros from 20 onward. Database opens this file kind. DiskManager's public raw API still requires `STRATADB` version 1. Both reject the other kind. No implicit upgrade or conversion exists.

Data blocks retain the complete SLOT v1 header, checksum, directory and compaction rules. Bootstrap examines exactly pages 1 through N in ascending order through the buffer pool. Each must have a live slot 0. Its first four bytes identify a table descriptor, heap page, or [index record](index-format.md). The empty database has N = 0.

Phase 4 adds IDX1 descriptors, IXB1 branches, IXL1 leaves, IXF1 reusable nodes and IXD1 reserved descriptor IDs. Existing Phase 3 files open directly. Adding an index, even a failed build leaving a reservation, can introduce records that Phase 3 rejects. Dropping all indexes does not remove the extension records. Keep a pre-index copy for use with older readers. Raw files, heap records, table descriptors and row codec bytes remain unchanged.

## Table descriptor

The only slot on a table descriptor page is slot 0.

| Offset | Width | Meaning |
|---:|---:|---|
| 0 | 4 | ASCII TAB1 |
| 4 | 4 | Table ID, exactly the descriptor page ID |
| 8 | 1 | Table name length L |
| 9 | L | Table name |
| 9 + L | 2 | Column count C, 1 through 256 |
| 11 + L | variable | C consecutive column definitions |

Each definition starts with a u16 column ID (one-based ordinal), u8 type code, u8 nullability (0 required or 1 nullable), u8 name length K, then K bytes of column name. Types are 1 for integer, 2 for text and 3 for boolean. Names are case sensitive, 1 through 255 bytes, nonblank, without NUL. No Unicode normalization is performed. Table names are unique within the file and column names within a schema. A descriptor must fit in 4072 bytes.

## Heap page

Slot 0 always has exactly 16 bytes. The owner ID references an earlier descriptor. A table may own zero or more interleaved heap pages. Together their headers form the persistent page directory. There is at least one additional slot per heap page, possibly deleted.

| Offset | Width | Meaning |
|---:|---:|---|
| 0 | 4 | ASCII HEP1 |
| 4 | 4 | Owner table ID |
| 8 | 8 | Highest generation reserved on this page, initially 1 |

Slots 1 onward contain either deleted entries per SLOT v1 or live records. Each live record begins with a u32 owner at offset 0 and u64 generation at offset 4. The encoded row begins at 12. The owner must match the header. Live generations are nonzero, unique within this page and at most the high-water value. The row reference combines table ID, physical page ID, slot and generation. IDs have meaning only within the originating file.

## Row v1

| Offset | Width | Meaning |
|---:|---:|---|
| 0 | 1 | Codec version 1 |
| 1 | 2 | Exact schema column count |
| 3 | variable | One tagged value per column in schema order |

Each value starts with a u8 tag. Bits 0–6 must match the declared type code. Bit 7 indicates NULL, allowed only on nullable columns. NULL consumes no additional bytes. Otherwise integer uses eight signed two's-complement bytes, text uses a u16 byte length followed by that many valid UTF-8 bytes, and boolean uses one byte, 0 or 1. No padding. Even a NULL retains its type.

An empty heap page has room for 4096 − 20 (header) − 8 (two slots) − 16 (heap metadata) − 12 (record prefix) = **4040 encoded row bytes**. Larger rows are refused. An update may have less room because other live rows and existing slots must remain. No overflow pages or forwarding records exist.

Readers reject unrecognized versions, malformed lengths, invalid tags or booleans, missing owners, inconsistent IDs, malformed rows and extra bytes. Checksums detect many accidental errors. Coordinated edits that preserve all structural constraints or restore an older valid image cannot be detected reliably.

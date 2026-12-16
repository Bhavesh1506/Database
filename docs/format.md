# StrataDB file format v1

This document describes the original raw format. [Relational v2](relational-format.md) uses a distinct file magic and versioned records with the same physical blocks. Neither API converts the other format.

All integers are unsigned little-endian. Offsets are zero-based within a 4096-byte block. Ranges exclude their upper endpoint. No Rust struct layout is serialized.

## Block 0, database metadata

| Offset | Bytes | Value |
|---:|---:|---|
| 0 | 8 | ASCII `STRATADB` |
| 8 | 2 | Version 1 |
| 10 | 2 | Page size 4096 |
| 12 | 4 | Number N of allocated data pages |
| 16 | 4 | Checksum |
| 20 | 4076 | Reserved, all zero |

The file is exactly (N + 1) × 4096 bytes. Page IDs run from 1 through N. Page p starts at p × 4096, calculated in u64. A new file contains only block 0.

## Data page

| Offset | Bytes | Value |
|---:|---:|---|
| 0 | 4 | ASCII `SLOT` |
| 4 | 2 | Version 1 |
| 6 | 2 | Page type 1, slotted records |
| 8 | 4 | Page ID matching block position |
| 12 | 2 | Slot count S including deleted entries |
| 14 | 2 | Payload frontier F, initially 4096 |
| 16 | 4 | Checksum |
| 20 | 4 × S | Slot directory |
| 20 + 4 × S | F − (20 + 4 × S) | Contiguous free space |
| F | 4096 − F | Payloads and holes |

Slot i starts at 20 + 4i. Its first u16 is a page-relative byte offset, its second u16 the length. (0, 0) means deleted. A live slot requires F ≤ offset ≤ offset + length ≤ 4096. Empty records have nonzero offsets. Live byte ranges must be disjoint. The directory must end at or before F. Free bytes and holes carry no record meaning.

The first record can hold up to 4072 bytes. At most 1019 empty records fit. Insertion uses the lowest deleted slot or appends a slot, then places bytes immediately below F. Deletion clears the payload and slot, leaving F and S unchanged. Compaction packs records in slot order from the end downward, updating offsets and F. It leaves S and all live IDs unchanged. Insert compacts automatically when necessary and sufficient total space exists. No overflow pages.

## Integrity and compatibility

Both block types store a 32-bit FNV-1a checksum over bytes [0,16) followed by [20,4096). Start at 2166136261. For each byte XOR it into the hash, then multiply by 16777619 modulo 2^32. Store the result at 16 in little-endian order. This detects many accidental changes. Collisions are possible and there is no authentication or repair.

Open verifies metadata and size. Reading a data page checks its checksum, version, identity and layout before exposing it. A short read returns an I/O error. Unsupported versions are refused. Future incompatible layouts require an explicit version and migration decision.

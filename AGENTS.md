# StrataDB — repository instructions

## Mission and scope
Build an educational, disk-backed embedded relational database in stable Rust (edition 2024). Implement the engine itself: page storage, buffer pool, persistent B+ tree, SQL execution, transactions and recovery. Use SQLite only as an external correctness/performance reference. The owner is new to Rust; make the system understandable, not just functional.

Work only on the phase or task explicitly requested. Initial scope is Phase 0–1 (setup and disk storage). Consult `docs/roadmap.md` and `docs/architecture.md` once created; treat unimplemented features as planned, not present. Do not silently change requirements, invent missing guarantees, or begin a later phase.

## Engineering rules
- Forbid unsafe code in the engine initially (`#![forbid(unsafe_code)]`). Prefer explicit, idiomatic safe Rust; justify dependencies and keep core algorithms original. Do not wrap another storage engine or use `BTreeMap` as the actual B+ tree.
- Preserve user changes. Inspect repository status before edits; never reset, force-push, delete user data, or edit outside the workspace without permission. Use temporary database files for experiments. Do not install system-wide tools or deploy anything without approval.
- Keep modules cohesive and dependencies directed: SQL/execution -> catalog/index/heap -> buffer -> disk; transaction/recovery coordinates these layers through explicit interfaces. Avoid circular dependencies and speculative abstractions.
- Use explicit `Result` errors for I/O, corrupt input, invalid IDs and capacity limits. No unchecked parsing or panic on user-controlled data. Validate offsets, lengths, overflow, page types and format versions before use. Avoid unnecessary cloning and unbounded allocation.
- Use a documented 4096-byte page format with explicit endianness, version and magic. Maintain stable IDs for live records across compaction; document deleted-slot reuse semantics. Treat format changes as explicit compatibility decisions, not incidental refactors.
- Do not claim atomicity, isolation or power-loss durability until the relevant mechanism and tests exist. Distinguish process crashes, OS crashes and hardware power loss. Do not allow uncommitted pages to reach the main file under a redo-only recovery design.
- No artificial benchmark claims, hidden test weakening, placeholder success paths or ignored failures. Prefer small, reviewable diffs. Ask only when a consequential decision or genuine blocker cannot be resolved safely.

## Workflow and required skills
- For core implementation or changes to storage, indexes, SQL, transactions or architecture, use `$database-implementation`.
- For changes to Rust source, tests, dependencies or build behavior, use `$database-verification` before handoff. Use it for independent audits too.
- For performance claims, benchmark requests or optimization, use `$performance-engineering`.
- For learning requests and phase-end explanations, use `$rust-mentor`. Keep explanations proportional to the change.
- If skill discovery is unavailable, read the corresponding `.agents/skills/<name>/SKILL.md` directly.

Before changing behavior, inspect relevant code and tests; state acceptance criteria and invariants; add targeted tests that would detect the defect or missing feature. After implementing, run relevant tests and then the applicable repository checks. Never change tests merely to hide a failure.

## Verification commands
From the Cargo workspace root, once initialized:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
```

Run `cargo fmt --all` to fix formatting before checking. Use the repo's actual documented commands if they intentionally supersede these. Prefer offline/local checks where possible; report missing tools, dependencies and environment restrictions. CI should cover Windows and Linux; never claim a platform was tested if only local checks ran.

## Documentation and handoff
Maintain `docs/roadmap.md`, `docs/architecture.md`, format specifications and ADRs as relevant. Update docs when interfaces, invariants, compatibility or recovery semantics change. Record current phase, implemented versus planned features, and known limitations. Keep docs factual and focused.

For every completed task report: (1) changes and important files; (2) invariants/decisions; (3) actual verification commands and outcomes, including failures/skips; (4) limitations or remaining risks; (5) next suggested step, without starting it. For a phase milestone include a short Rust/source walkthrough and exercises. Do not claim tests ran unless they did. Do not commit automatically unless asked.

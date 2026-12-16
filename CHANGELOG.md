# Changelog

## 0.1.0 • Proposed educational release

- Built a standard-library Rust engine with checksummed pages, pinned LRU frames, typed heaps, a persistent catalog and single-column B+ trees.
- Added a SQL shell, typed binding, plans, joins, grouping, ordered results and transactional writes.
- Added statement rollback, full-page redo, process recovery and FIFO shared sessions with exclusive writes.
- Reused validated readers and added bounded hash joins, Top-K selection, optional profiling and forced reference paths.
- Preserved primary commit diagnostics on CLI shutdown and expanded corruption and differential coverage.

See [release notes](docs/release.md) for compatibility and verification scope.

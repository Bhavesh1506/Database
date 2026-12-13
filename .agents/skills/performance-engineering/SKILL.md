---
name: performance-engineering
description: Benchmark or profile StrataDB, compare indexes and scans, evaluate buffer pools, investigate latency or throughput regressions, and support reproducible performance claims.
---
# Performance engineering

1. Define a question and metric before modifying code. Establish correctness first and record baseline commit, toolchain, OS, hardware (when available), build profile, dataset, seed, cache state, transaction/durability settings and workload.
2. Use release builds and a reproducible benchmark harness. Separate setup/data generation from timed operations unless measuring end-to-end behavior. Use identical inputs and comparable semantics for comparisons. Do not benchmark debug builds as production performance.
3. Select relevant workloads: sequential/random insert and lookup; range scans; indexed versus unindexed reads; cold/warm cache; cache sizes; mixed read/write; dataset scale. Begin small and grow within available time, RAM and disk; never exhaust the host deliberately.
4. Repeat measurements, document warmups and sample counts, report throughput and suitable latency distributions (e.g. median and p95 when samples support it). Collect page reads/writes and hit/miss counts where instrumented. Keep raw results and reproducible commands. Do not describe OS cache as cold unless controlled; call it a cold engine cache otherwise.
5. Compare SQLite only with compatible semantics, transaction batching and durability settings; report differences and configuration. Do not claim superiority from one workload or hardware configuration.
6. Profile or instrument before optimization. Make one material change at a time where practical, verify invariants/tests, rerun the same workloads and discuss trade-offs. Distinguish measured improvement from noise or speculation.
7. Output a compact report: question, method, environment, baseline/current measurements, correctness status, interpretation, limitations and reproduction instructions. Store actual benchmark results in a documented repo location if requested. Never fabricate measurements or claim unrun workloads.

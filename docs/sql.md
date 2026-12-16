# SQL reference • Phase 10

## Running the shell

Choose a new path for the [school script](../examples/school.sql). The second command opens the same relational file interactively.

```sh
cargo run --bin stratadb -- school.strata examples/school.sql
cargo run --bin stratadb -- school.strata
```

End a statement with a semicolon. Multiline SQL, several statements per line, line comments with `--` and block comments with `/* ... */` work. Semicolons in quotes and comments are data. Put a dot command alone on a line between statements. Use `.tables`, `.schema`, `.indexes`, `.stats`, `.help`, `.sync` and `.exit`. The shell opens existing files or creates absent ones with 32 frames. Scripts stop on error. Interactive errors return to the prompt. Normal shutdown closes the database and attempts synchronization even after a script error. Use a single owner.

## Supported forms

```sql
CREATE TABLE items (id INTEGER NOT NULL, label TEXT, active BOOLEAN);
CREATE UNIQUE INDEX item_id ON items(id);
CREATE INDEX item_label ON items(label);
INSERT INTO items(id,label) VALUES (1,'O''Neil'),(2,NULL);
UPDATE items SET active = TRUE, id = id + 10 WHERE label IS NOT NULL;
EXPLAIN SELECT * FROM items WHERE id >= 2 ORDER BY id DESC LIMIT 5 OFFSET 0;
SELECT a.label AS tag, COUNT(*) AS n, COUNT(a.label), SUM(a.id),
       MIN(a.id), MAX(a.id), AVG(a.id)
FROM items a INNER JOIN items b ON a.id = b.id
GROUP BY a.label HAVING COUNT(*) > 0 ORDER BY n DESC, tag ASC;
DELETE FROM items WHERE active IS NULL;
DROP INDEX item_label;
```

- Keywords ignore ASCII case. Bare identifiers fold ASCII letters to lowercase. Double quotes preserve identifier case and allow spaces. Double a quote to escape it. Text uses single quotes and UTF-8.
- Columns default to nullable. INT and BOOL abbreviate INTEGER and BOOLEAN. Omitted INSERT columns receive NULL. Required columns must be supplied. UPDATE assignments read the same old row. Omit WHERE to affect every row.
- Indexes cover one column. Multiple NULL keys are allowed even for unique indexes. Indexed text is limited to 384 bytes. Existing [row](relational-format.md) and [index](index-format.md) restrictions apply.
- SELECT supports expressions without FROM, unqualified star, qualified columns, optional AS for table and column aliases, JOIN or INNER JOIN with ON, and nonnegative literal LIMIT and OFFSET. ORDER BY accepts expressions and unambiguous output names. Use an explicit unique tie breaker for repeatable results. Without ORDER BY, row order can change with the chosen plan.
- GROUP BY accepts expressions. Nonaggregate column references must be covered by group keys. HAVING requires grouping or aggregation. Nested aggregates are rejected. EXPLAIN SELECT returns logical and physical plans without running the query.

## Values and predicates

INTEGER is signed 64-bit. Arithmetic uses checked unary signs and binary `+ - * / %`. Division truncates toward zero. Overflow and division or remainder by zero return errors. Comparisons use `= <> != < <= > >=` on matching types. Text compares by UTF-8 bytes, FALSE precedes TRUE and NULL sorts first ascending, last descending. See [precedence](adr/0005-sql-frontend.md).

Ordinary comparisons with NULL yield UNKNOWN, including NULL = NULL. Use IS NULL or IS NOT NULL to test missing data. NOT UNKNOWN stays UNKNOWN. FALSE AND UNKNOWN is FALSE and TRUE OR UNKNOWN is TRUE. Other AND or OR combinations with UNKNOWN yield UNKNOWN. Both operands are evaluated. WHERE, ON and HAVING retain only TRUE. NULL group keys belong together.

COUNT(*) counts rows. Expression aggregates skip NULL. An empty global aggregate returns one row with zero counts and NULL for the other aggregates. An empty grouped input has no groups. SUM accumulates in i128 and checks the final i64 result. AVG of integers returns **TEXT** as a reduced exact fraction, including `90/1`. Ordering that result uses text order. This differs from SQLite's floating average. StrataDB also requires boolean predicates, rejects implicit type conversion and reports arithmetic errors instead of promoting overflowing integers or returning NULL for division by zero.

## Rust API and errors

```rust
use stratadb::{Database, sql::{Session, SqlResult}};

fn compare(db: &mut Database) -> SqlResult<()> {
    let query = "SELECT name FROM students WHERE score >= 90 ORDER BY name, id";
    let normal = db.execute_sql(query)?;
    let heap = Session::new(db).force_heap(true).execute(query)?;
    assert_eq!(normal.rows, heap.rows);
    Ok(())
}
```

Pass one statement with an optional final semicolon. Output carries column names and owned rows for queries, or an affected count for writes. Syntax errors report a zero-based byte position in the statement. Binding errors cover names and types. Execution errors include checked arithmetic and materialization limits. Storage errors retain the original engine error.

## Transactions

`BEGIN READ ONLY` and `BEGIN TRANSACTION READ ONLY` permit queries and reject mutations until COMMIT or ROLLBACK. With [shared sessions](concurrency.md), they hold a shared lock. Plain BEGIN immediately acquires exclusive access, including for an initial SELECT. Upgrades are rejected. Standalone SELECT and EXPLAIN SELECT use a shared lock. A timeout while waiting leaves the session idle. A statement error within a transaction leaves its lock held.

```sql
BEGIN TRANSACTION;
UPDATE accounts SET balance = balance - 10 WHERE id = 1;
UPDATE accounts SET balance = balance + 10 WHERE id = 2;
COMMIT;
BEGIN;
DELETE FROM accounts;
ROLLBACK;
```

BEGIN and BEGIN TRANSACTION are equivalent. Nested BEGIN and idle COMMIT or ROLLBACK fail. DDL and DML autocommit outside explicit transactions. Each failed statement restores its own changes and leaves the transaction usable. Uncommitted reads on this handle include prior successful statements. A SQL UPDATE may relocate a growing row. The shell shows state with `.stats`. Sync never commits. Exit or EOF rolls active work back. Each successful write commit checkpoints automatically. Publication errors block access until reopen and can indicate committed or uncertain outcomes. See the [contract](wal.md) before retrying.

## Limits and verification

Inputs have [parser limits](adr/0005-sql-frontend.md). Queries allow eight joins, 1,024 projected fields and 32 expressions each for grouping and ordering. [Materialization budgets](adr/0006-query-execution.md) limit large results. No disk spill, outer joins, DISTINCT, subqueries, CTEs, windows, views, triggers, floating types or general-purpose functions.

Run `cargo build --bin stratadb` then `python tests/sqlite_diff.py` with Python 3 and its sqlite3 module. The [external oracle](../tests/sqlite_diff.py) compares ordered results, NULLs, aggregates, joins and mutations and explicit transactions, restarting the shell after statement 500. SQLite 3.50.4 matched 916 statements each for seeds 7943, 20261213, 104729 and 881726 on Windows. An initial temporary-directory permission failure was resolved by using target for test data. No result mismatches remained. Exact AVG, strict types and error behavior are tested separately in [Rust](../tests/sql.rs). SQLite is absent from the engine.

## Physical alternatives

EXPLAIN shows a bounded hash join for eligible cross-input equality. Runtime sizing can select nested loops. Small ordered limits can use Top-K. See [ADR 0011](adr/0011-operators.md). In Rust, Session::force_heap(true), force_nested(true) and force_full_sort(true) enable reference execution. The [operator tests](../tests/optimization.rs) compare both paths.

"""External read reference for the 100k release_bench fixture."""
import sqlite3
from tempfile import TemporaryDirectory
from time import perf_counter_ns
from pathlib import Path

Path("target").mkdir(exist_ok=True)
with TemporaryDirectory(dir="target") as folder:
    db = sqlite3.connect(Path(folder) / "reference.db", cached_statements=0)
    db.execute("PRAGMA page_size=4096")
    if db.execute("PRAGMA journal_mode=WAL").fetchone()[0] != "wal":
        raise RuntimeError("WAL unavailable")
    db.execute("PRAGMA synchronous=FULL")
    db.execute("PRAGMA cache_size=128")
    db.executescript("CREATE TABLE a(id INT,r INT,k INT); CREATE TABLE b(k INT);")
    with db:
        db.executemany("INSERT INTO b VALUES(?)", ((i,) for i in range(32)))
        db.executemany("INSERT INTO a VALUES(?,?,?)",
                       ((i, i*7919 % 100000, i % 32) for i in range(100000)))
        for col in ("id", "r", "k"):
            db.execute(f"CREATE INDEX by_{col} ON a({col})")
    print("sqlite,case,round,ns,rows")
    for rep in range(4):
        for name, query, size in [
            ("point", "SELECT id FROM a WHERE id=50000", 1),
            ("ordered_range", "SELECT id FROM a WHERE id<1000", 1000),
            ("sort", "SELECT id FROM a ORDER BY r,id LIMIT 25 OFFSET 10", 25),
            ("join", "SELECT a.id FROM a JOIN b ON a.k=b.k", 100000),
        ]:
            start = perf_counter_ns()
            rows = db.execute(query).fetchall()
            elapsed = perf_counter_ns() - start
            if len(rows) != size:
                raise RuntimeError(name)
            print(sqlite3.sqlite_version, name, rep, elapsed, size, sep=",")
            del rows
    db.close()

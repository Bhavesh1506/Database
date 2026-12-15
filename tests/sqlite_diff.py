"""External oracle. Run after cargo build --bin stratadb."""
import json
import pathlib
import random
import sqlite3
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
BIN = ROOT / "target" / "debug" / ("stratadb.exe" if sys.platform == "win32" else "stratadb")


def literal(value):
    if value is None:
        return "NULL"
    if isinstance(value, str):
        return "'" + value.replace("'", "''") + "'"
    return str(value)


def field(value):
    if value is None:
        return "NULL"
    return json.dumps(value, ensure_ascii=False)


def run(seed):
    rng = random.Random(seed)
    oracle = sqlite3.connect(":memory:", isolation_level=None)
    queries = [
        "CREATE TABLE data(id INTEGER NOT NULL, k INTEGER, label TEXT)",
        "CREATE TABLE tags(k INTEGER, title TEXT)",
        "INSERT INTO tags VALUES (0,'zero'),(1,'one'),(1,'again'),(NULL,'missing')",
    ]
    for i in range(300):
        values = [i, rng.choice([None, rng.randrange(-15, 16)]),
                  rng.choice([None, "", "zero", "O'Neil; x", "雪", "rust"])]
        queries.append("INSERT INTO data VALUES (" + ",".join(map(literal, values)) + ")")
    queries += ["CREATE UNIQUE INDEX ids ON data(id)", "CREATE INDEX by_k ON data(k)",
                "CREATE INDEX labels ON data(label)"]
    for step in range(100):
        low = rng.randrange(-20, 20)
        high = low + rng.randrange(1, 15)
        queries += [
            f"SELECT id,k,label FROM data WHERE k >= {low} AND k < {high} ORDER BY k DESC,id LIMIT 17 OFFSET 2",
            f"SELECT id,label FROM data WHERE k={low} OR (k IS NULL AND label IS NOT NULL) ORDER BY id",
            f"SELECT label,count(*),count(k),sum(k),min(k),max(k) FROM data WHERE k<{high} GROUP BY label HAVING count(*)>1 ORDER BY label",
            f"SELECT count(*),sum(k),min(k),max(k) FROM data WHERE k={low}",
        ]
        if step % 10 == 0:
            queries += [
                f"UPDATE data SET k=k+1 WHERE k={low}",
                f"DELETE FROM data WHERE k={high} AND id%3=0",
                "SELECT d.id,t.title FROM data d JOIN tags t ON t.k=d.k ORDER BY d.id,t.title",
                "SELECT d.id,t.title FROM data d JOIN tags t ON d.k=t.k AND d.label<>t.title ORDER BY d.id,t.title LIMIT 9 OFFSET 2",
                "SELECT id,k FROM data ORDER BY k DESC,id LIMIT 13 OFFSET 23",
                "SELECT id,label FROM data WHERE label IS NULL ORDER BY id",
                "SELECT id,k,label FROM data ORDER BY id",
            ]
    for cycle in range(20):
        key = rng.randrange(-15, 16)
        queries += [
            "BEGIN TRANSACTION",
            f"UPDATE data SET k=k+1 WHERE k={key}",
            f"INSERT INTO data VALUES ({500+cycle},NULL,'transaction')",
            f"DELETE FROM data WHERE k={key+1} AND id%2=0",
            "SELECT id,k,label FROM data ORDER BY id",
            "COMMIT" if cycle % 2 else "ROLLBACK",
            "SELECT id,k,label FROM data ORDER BY id",
        ]
    expected = []
    for q in queries:
        cursor = oracle.execute(q)
        if cursor.description:
            expected.append(["\t".join(map(field, row)) for row in cursor] + ["@end"])
        else:
            expected.append(["@" + str(max(0, cursor.rowcount))])
    oracle.close()
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        db = pathlib.Path(tmp) / "diff.strata"
        # Restart the shell mid-workload so index verification runs on reopen.
        for begin, end in [(0, 500), (500, len(queries))]:
            process = subprocess.run([BIN, db, "--batch"], encoding="utf-8",
                                     input=";\n".join(queries[begin:end]) + ";\n",
                                     capture_output=True, timeout=120, check=False)
            if process.returncode:
                raise RuntimeError(f"seed {seed}: {process.stderr}")
            output = iter(process.stdout.splitlines())
            for i in range(begin, end):
                want = expected[i]
                got = [next(output, None) for _ in want]
                if want != got:
                    raise AssertionError((seed, i, queries[i], want, got))
            if next(output, None) is not None:
                raise AssertionError("unexpected additional output")
    print(f"SQLite {sqlite3.sqlite_version} seed {seed}: {len(queries)} statements matched")


if __name__ == "__main__":
    for selected_seed in (7943, 20261213, 104729, 881726):
        run(selected_seed)

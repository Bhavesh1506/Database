"""Run after cargo build --bin stratadb. Uses only a fresh, disposable database."""
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parents[1]
binary = root / "target" / "debug" / ("stratadb.exe" if sys.platform == "win32" else "stratadb")
with tempfile.TemporaryDirectory(dir=root / "target") as folder:
    db = pathlib.Path(folder) / "bank.strata"
    subprocess.run([binary, db, root / "examples" / "bank.sql"], check=True)
    failure = subprocess.run([binary, db], text=True, capture_output=True,
                             input="INSERT INTO accounts VALUES (3,20),(2,90);\n")
    if not failure.returncode or "duplicate key" not in failure.stderr:
        raise RuntimeError(failure)
    print("Expected rejection", failure.stderr.strip())
    result = subprocess.run([binary, db, "--batch"], text=True, capture_output=True, check=True,
                            input="SELECT id,balance FROM accounts WHERE id>=1 ORDER BY id;\n")
    if result.stdout.splitlines() != ["1\t40", "2\t60", "@end"]:
        raise RuntimeError(result)
    print("Reopened with 40 and 60. No partial insert. Running abrupt exit and replay checks.")
    subprocess.run(["cargo", "test", "--lib", "disk::crash::process_exits"], cwd=root, check=True)

"""Run from the repository root with Python 3 and stable Cargo."""
from pathlib import Path
import os
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
os.chdir(root)
subprocess.run(["cargo", "build", "--bin", "stratadb", "--bin", "concurrency_demo"], check=True)
bin_dir = root / "target/debug"
shell = bin_dir / "stratadb"
with tempfile.TemporaryDirectory(dir=root / "target") as directory:
    db = Path(directory) / "league.strata"
    subprocess.run([shell, db, "examples/portfolio.sql"], check=True)
    check = subprocess.run([shell, db, "--batch"], check=True, capture_output=True,
                           input="SELECT id,points FROM scores ORDER BY id;\n", text=True)
    if check.stdout.splitlines() != ["1\t20", "2\t35", "3\t25", "4\tNULL", "@end"]:
        raise RuntimeError(check.stdout)
    print("Verified rollback after reopening.", flush=True)
    subprocess.run([bin_dir / "concurrency_demo", Path(directory) / "accounts.strata"], check=True)

#!/usr/bin/env python3
import re
import subprocess
import sys
import tomllib
from pathlib import Path

root = Path(__file__).resolve().parent.parent
failures = []

testing = (root / "TESTING.md").read_text(encoding="utf-8")
m = re.search(r"產品倉測試共 (\d+) 條", testing)
declared = int(m.group(1)) if m else -1
actual = 0
for base in ["src", "tests"]:
    for f in (root / base).rglob("*.rs"):
        if "target" not in f.parts:
            actual += f.read_text(encoding="utf-8", errors="surrogateescape").count("#[test]")
if declared != actual:
    failures.append(f"TESTING.md declares {declared} tests, tree has {actual}")
else:
    print(f"PASS test count {actual}")

r = subprocess.run(["git", "ls-files"], cwd=root, capture_output=True, text=True)
tracked = r.stdout.splitlines() if r.returncode == 0 else []
junk = [p for p in tracked if re.search(r"secret|\.devenv/|(^|/)target/|__pycache__|JJ-CONFLICT", p)]
if junk:
    failures.append(f"tracked junk: {junk[:5]}")
else:
    print("PASS tracked files clean")

conv = re.compile(r"^(feat|fix|refactor|perf|build|ci|test|docs|chore|formal|storage)(\([a-z]+\))?: [a-z]")
plan = tomllib.loads((root / "release/pr-plan.toml").read_text(encoding="utf-8"))["pr"]
bad = [p["n"] for p in plan if not conv.match(p["title"])]
if bad:
    failures.append(f"non-conventional plan titles: {bad}")
else:
    print(f"PASS plan titles ({len(plan)} prs)")

if failures:
    for f in failures:
        print("FAIL", f)
    sys.exit(1)
print("DISCIPLINE OK")

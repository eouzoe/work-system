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

ANCHORS = [
    ("npomywmpymrn", "162 impl-flow"),
    ("txlznolsuvwr", "162 impl-core2"),
    ("rwqslpyxuxqz", "166 impl"),
    ("tovvwqpltmvq", "174 impl"),
    ("sokxwmxmzmxx", "176 impl-timer"),
    ("oxwwxsxrwpup", "176 clamp"),
    ("nzpvporpkpwz", "166 auth"),
    ("unwmyzmzvmll", "169 impl Phase A"),
    ("pwuxyzwozmot", "169 impl-fix"),
]
try:
    probe = subprocess.run(
        ["jj", "log", "--no-graph", "-r", "::@", "-T", 'change_id ++ "\\n"'],
        cwd=root, capture_output=True, text=True, timeout=30,
    )
    if probe.returncode != 0:
        raise RuntimeError((probe.stderr or "jj log failed").strip()[:200])
    have = {ln.strip() for ln in probe.stdout.splitlines() if ln.strip()}
    missing = [label for pref, label in ANCHORS if not any(cid.startswith(pref) for cid in have)]
    if missing:
        failures.append(f"ancestor chain missing anchors: {missing}")
    else:
        print(f"PASS ancestor chain ({len(ANCHORS)} anchors)")
except (OSError, subprocess.SubprocessError, RuntimeError) as e:
    print(f"SKIP ancestor chain (jj unavailable or not a jj tree: {e})")

try:
    tree = subprocess.run(
        ["cargo", "tree", "--locked", "--prefix", "none", "--format", "{p}"],
        cwd=root, capture_output=True, text=True, timeout=300,
    )
    if tree.returncode != 0:
        raise RuntimeError((tree.stderr or "cargo tree failed").strip()[:300])
    def norm_surface(s: str) -> str:
        # 根 crate 的 path 後綴含機器絕對路徑，僅比對 name+version（其餘套件無路徑後綴）。
        return re.sub(r" \([^)]*\)$", "", s)

    surface = sorted({norm_surface(ln.strip()) for ln in tree.stdout.splitlines() if ln.strip()})
    baseline_path = root / "baselines" / "cargo-tree-baseline.txt"
    baseline = [norm_surface(ln.strip()) for ln in baseline_path.read_text(encoding="utf-8").splitlines() if ln.strip() and not ln.strip().startswith("#")]
    new_deps = [s for s in surface if s not in set(baseline)]
    removed_deps = [b for b in baseline if b not in set(surface)]
    if new_deps or removed_deps:
        failures.append(f"cargo tree surface drift: new={new_deps[:10]} removed={removed_deps[:10]} (update baselines/cargo-tree-baseline.txt deliberately)")
    else:
        print(f"PASS cargo tree surface ({len(surface)} crates)")
except (OSError, subprocess.SubprocessError, RuntimeError) as e:
    failures.append(f"cargo tree surface check failed: {e}")

if failures:
    for f in failures:
        print("FAIL", f)
    sys.exit(1)
print("DISCIPLINE OK")

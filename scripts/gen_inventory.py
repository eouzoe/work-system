import json, os, re, subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SKIP = {"target", ".git", ".jj", ".devenv", "node_modules", "__pycache__", "_apalache-out"}
TEXT_SUFFIX = {".rs", ".py", ".toml", ".md", ".yml", ".yaml", ".qnt", ".ts", ".js", ".nix", ".sh", ".txt", ".json"}

def dir_stats(p: Path):
    files = 0; total = 0; lines = 0
    for dp, dns, fns in os.walk(p):
        dns[:] = [d for d in dns if d not in SKIP]
        for fn in fns:
            fp = Path(dp) / fn
            files += 1
            try:
                b = fp.read_bytes()
            except OSError:
                continue
            total += len(b)
            if fp.suffix in TEXT_SUFFIX:
                lines += b.count(b"\n")
    return {"files": files, "bytes": total, "lines": lines}

out = {}
tops = sorted(d for d in ROOT.iterdir() if d.name not in SKIP)
out["top"] = {}
for d in tops:
    out["top"][d.name] = dir_stats(d) if d.is_dir() else {"file_bytes": d.stat().st_size}

# dev-archive breakdown
da = ROOT / "dev-archive"
out["dev_archive"] = {}
for d in sorted(da.iterdir()) if da.exists() else []:
    if d.is_dir():
        md = sorted(x.name for x in d.rglob("*.md"))
        out["dev_archive"][d.name] = {"stats": dir_stats(d), "md_count": len(md), "md": md[:400]}
    else:
        out["dev_archive"][d.name] = {"file_bytes": d.stat().st_size}

# src file lines
src_lines = {}
for f in sorted((ROOT / "src").rglob("*.rs")):
    src_lines[str(f.relative_to(ROOT))] = f.read_bytes().count(b"\n")
out["src_lines"] = src_lines
out["src_total_lines"] = sum(src_lines.values())

# test counts
test_count = 0
for f in (ROOT / "src").rglob("*.rs"):
    test_count += f.read_text(errors="ignore").count("#[test]")
for f in (ROOT / "tests").rglob("*.rs"):
    test_count += f.read_text(errors="ignore").count("#[test]")
out["test_attr_count"] = test_count

# 抑制普查（201 §5）：#[allow( 出現次數計入趨勢列；新增抑制須附理由（181 附記）
allow_by_file = {}
for f in sorted((ROOT / "src").rglob("*.rs")) + sorted((ROOT / "tests").rglob("*.rs")):
    n = f.read_text(errors="ignore").count("#[allow(")
    if n:
        allow_by_file[str(f.relative_to(ROOT))] = n
out["allow_suppressions"] = {"total": sum(allow_by_file.values()), "by_file": allow_by_file}
out["tests_files"] = sorted(str(f.relative_to(ROOT)) for f in (ROOT / "tests").rglob("*.rs"))

# formal specs + CI jobs
out["formal"] = sorted(str(f.relative_to(ROOT)) for f in (ROOT / "formal").rglob("*") if f.is_file())
wf = ROOT / ".github/workflows"
jobs = []
if wf.exists():
    for f in wf.rglob("*.yml"):
        txt = f.read_text(errors="ignore")
        for m in re.finditer(r"^  ([\w-]+):\s*$", txt, re.M):
            jobs.append(f"{f.name}:{m.group(1)}")
out["ci_jobs"] = jobs

# scripts / baselines / skills
out["scripts"] = sorted(str(f.relative_to(ROOT)) for f in (ROOT / "scripts").rglob("*") if f.is_file())
out["skills"] = sorted(str(f.relative_to(ROOT)) for f in (ROOT / "skills").rglob("*") if f.is_file()) if (ROOT / "skills").exists() else []
bl = ROOT / "baselines"
out["baselines"] = {f.name: f.read_bytes().count(b"\n") for f in bl.iterdir() if f.is_file()} if bl.exists() else {}

# nix + toolchain files
nixfiles = {}
for name in ["devenv.nix", "devenv.yaml", "devenv.lock", "rust-toolchain.toml", ".envrc", "flake.nix", "flake.lock", "Cargo.toml", "Cargo.lock"]:
    p = ROOT / name
    if p.exists():
        nixfiles[name] = {"bytes": p.stat().st_size, "lines": p.read_bytes().count(b"\n")}
out["nix"] = nixfiles

# target size + ignored artifacts (top-level summary only)
t = subprocess.run(["du", "-sb", str(ROOT / "target")], capture_output=True, text=True)
out["target_bytes"] = int(t.stdout.split()[0]) if t.stdout.strip() else None
ig = subprocess.run(["git", "status", "--porcelain", "--ignored=matching"], cwd=ROOT, capture_output=True, text=True)
ig_lines = ig.stdout.splitlines()
out["git_ignored_count"] = len(ig_lines)
out["git_ignored_sample"] = ig_lines[:60]
st = subprocess.run(["git", "status", "--short"], cwd=ROOT, capture_output=True, text=True)
out["git_dirty"] = st.stdout.splitlines()[:40]

# reference counts for research reports: search filename stem and 報告 N tokens across text files (excluding target/.jj/.git/.devenv)
corpus = {}
for dp, dns, fns in os.walk(ROOT):
    dns[:] = [d for d in dns if d not in SKIP]
    for fn in fns:
        fp = Path(dp) / fn
        if fp.suffix not in TEXT_SUFFIX:
            continue
        try:
            corpus[str(fp.relative_to(ROOT))] = fp.read_text(errors="ignore")
        except OSError:
            pass
research = []
rdir = ROOT / "dev-archive/research"
for f in sorted(rdir.glob("*.md")) if rdir.exists() else []:
    m = re.match(r"(\d+)-", f.name)
    num = m.group(1) if m else "?"
    refs = 0
    ref_files = []
    for rel, txt in corpus.items():
        if rel == str(f.relative_to(ROOT)):
            continue
        hits = txt.count(f.name) + (txt.count(f"報告 {num}") + txt.count(f"报告 {num}") if num != "?" else 0)
        if hits:
            refs += hits
            ref_files.append(rel)
    research.append({"file": f.name, "num": num, "bytes": f.stat().st_size,
                     "lines": f.read_bytes().count(b"\n"), "repo_refs": refs, "ref_files": ref_files[:8]})
out["research"] = research

Path(ROOT / "dev-archive/INVENTORY.json").write_text(json.dumps(out, ensure_ascii=False, indent=1))
print("OK reports:", len(research), "src_lines:", out["src_total_lines"], "tests:", test_count, "target_GiB:", round((out["target_bytes"] or 0) / 2**30, 2), "ignored:", out["git_ignored_count"], "dirty:", len(out["git_dirty"]))

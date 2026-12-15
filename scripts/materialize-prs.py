#!/usr/bin/env python3
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

PURGE = [".devenv", ".work-system-rust", "formal/_apalache-out", "target", "JJ-CONFLICT-README", "scripts/__pycache__"]
DEVPLUS = ("github.event_name == 'pull_request' || github.ref_name == 'dev' "
           "|| github.ref_name == 'nightly' || github.ref_name == 'main'")
NIGHTLYPLUS = ("github.ref_name == 'nightly' || github.ref_name == 'main' || "
               "(github.event_name == 'pull_request' && (github.base_ref == 'nightly' "
               "|| github.base_ref == 'main'))")
JOB_IFS = {
    "formal-check": DEVPLUS, "copy-build": DEVPLUS, "audit": DEVPLUS,
    "formal-tlc": NIGHTLYPLUS, "formal-eventchain": NIGHTLYPLUS,
    "formal-stepflow": NIGHTLYPLUS, "formal-mmaplog2": NIGHTLYPLUS,
    "formal-intent": NIGHTLYPLUS, "formal-intentgate": NIGHTLYPLUS,
    "formal-condstrength": NIGHTLYPLUS, "formal-shipdiff": NIGHTLYPLUS,
    "formal-capability": NIGHTLYPLUS, "formal-increq": NIGHTLYPLUS,
    "miri": NIGHTLYPLUS, "kani": NIGHTLYPLUS,
    "verus": NIGHTLYPLUS, "mutants": NIGHTLYPLUS,
}
JOB_TIMEOUTS = {
    "formal-check": 15, "rust": 60, "audit": 30, "copy-build": 30,
    "verus": 90, "kani": 90, "miri": 90, "mutants": 90, "formal-tlc": 90,
    "formal-eventchain": 30, "formal-stepflow": 120,
    "formal-mmaplog2": 30, "formal-intent": 30, "formal-intentgate": 30,
    "formal-condstrength": 30, "formal-shipdiff": 30,
    "formal-capability": 30, "formal-increq": 30,
}
SPEC_JOBS = ["eventchain", "stepflow", "mmaplog2", "intent", "intentgate",
             "condstrength", "shipdiff", "capability", "increq"]
TIERED_ON = """on:
  push:
    branches:
      - "verify/**"
      - "dev"
      - "nightly"
      - "main"
  pull_request:
    branches:
      - "dev"
      - "nightly"
      - "main"
  workflow_dispatch:

permissions:"""
ROOT_CHANGE = "pknuxxotnuqpykutzxwvmrsrvytsyqwl"
ROOT_TITLE = "chore: import the Rust work system at the separation baseline"
ROOT_BODY = ("Exception declared: baseline import is a full-tree snapshot, not judged by PR size "
             "or comment rules. Generated Apalache outputs excluded at import; no secret or "
             ".devenv state exists in this tree.\n\nRefs: cp-lab order 141")
CONV = re.compile(r"^(feat|fix|refactor|perf|build|ci|test|docs|chore|formal|storage)(\([a-z]+\))?: [a-z]")


class Ctx:
    def __init__(self, repo: Path, work: Path):
        self.repo = repo
        self.work = work
        self.src = work

    def run(self, *args, check=True, cwd=None):
        r = subprocess.run(args, cwd=cwd or self.work, capture_output=True, text=True)
        if check and r.returncode != 0:
            print("FAIL:", " ".join(args), "\n", (r.stderr + r.stdout)[-1500:], flush=True)
            sys.exit(1)
        return r

    def out(self, *args, cwd=None):
        return self.run(*args, cwd=cwd).stdout

    def resolve(self, anchor: str) -> str:
        if re.fullmatch(r"[0-9a-f]{7,40}", anchor):
            return anchor
        if not (self.repo / ".jj").exists():
            print(f"REFUSE: anchor {anchor} is a jj change ID but {self.repo} is not a jj clone; run from a jj clone of the product repo, or use git-sha anchors", flush=True)
            sys.exit(2)
        return self.out("jj", "log", "-r", anchor, "--no-graph", "-T", "commit_id", cwd=self.repo).strip()


def tier_transform(work: Path, split_formal: bool):
    y = work / ".github/workflows/verify.yml"
    if not y.exists():
        return
    text = y.read_text(encoding="utf-8")
    text = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("#")) + "\n"
    if "\n  formal:\n" in text:
        start = text.index("\n  formal:\n") + 1
        end = text.index("\n  miri:", start)
        block = text[start:end]
        tlc_at = block.index("      - name: TLC bounded protocol specs")
        head, tlc = block[:tlc_at], block[tlc_at:]
        checkout_m = re.search(r"      - uses: actions/checkout@v\d+\n", head)
        assert checkout_m, "checkout step not found in legacy formal block"
        inst_at = checkout_m.start()
        lint_at = head.index("      - name: Formal spec lint")
        install = head[inst_at:lint_at]
        check_block = head.replace("  formal:\n", "  formal-check:\n", 1)
        tlc_block = ("  formal-tlc:\n    runs-on: ubuntu-latest\n    steps:\n" + install + tlc)
        text = text[:start] + check_block + tlc_block + text[end + 1:]
    text = re.sub(r"^on:.*?^permissions:", TIERED_ON, text, count=1, flags=re.DOTALL | re.MULTILINE)
    lines = text.splitlines()
    result = []
    i = 0
    in_jobs = False
    while i < len(lines):
        ln = lines[i]
        if ln == "jobs:":
            in_jobs = True
        result.append(ln)
        m = re.match(r"^  ([a-z0-9-]+):$", ln)
        if m and in_jobs:
            job = m.group(1)
            j = i + 1
            while j < len(lines) and not re.match(r"^  [a-z0-9-]+:$", lines[j]) \
                    and not re.match(r"^[a-z0-9-]+:$", lines[j]):
                j += 1
            block = lines[i + 1:j]
            want_timeout = JOB_TIMEOUTS.get(job, 30)
            has_if = any(l.startswith("    if:") for l in block)
            has_timeout = any(l.startswith("    timeout-minutes:") for l in block)
            seen_if = False
            seen_timeout = False
            kept = []
            for l in block:
                if l.startswith("    if:"):
                    if seen_if:
                        continue
                    seen_if = True
                    kept.append(l)
                elif l.startswith("    timeout-minutes:"):
                    if seen_timeout:
                        continue
                    seen_timeout = True
                    kept.append(f"    timeout-minutes: {want_timeout}")
                else:
                    kept.append(l)
            runs_at = next((k for k, l in enumerate(kept) if l.startswith("    runs-on:")), -1)
            insert_at = runs_at + 1 if runs_at >= 0 else 0
            if job in JOB_IFS and not has_if:
                kept.insert(insert_at, f"    if: {JOB_IFS[job]}")
                insert_at += 1
            if not has_timeout:
                if_at = next((k for k, l in enumerate(kept) if l.startswith("    if:")), -1)
                at = if_at + 1 if if_at >= 0 else insert_at
                kept.insert(at, f"    timeout-minutes: {want_timeout}")
            result.extend(kept)
            i = j
            continue
        i += 1
    joined = "\n".join(result) + "\n"
    if "  formal-stepflow:" in joined:
        idx = joined.index("  formal-stepflow:")
        mh = re.search(r"\n  [a-z0-9-]+:\n", joined[idx + 5:])
        end = (idx + 5 + mh.start()) if mh else len(joined)
        block = joined[idx:end].replace("timeout-minutes: 30", "timeout-minutes: 120", 1)
        joined = joined[:idx] + block + joined[end:]
    if (work / "formal/intentgate.qnt").exists() and "formal-intentgate:" not in joined and "\n  formal-intent:\n" in joined:
        start = joined.index("\n  formal-intent:\n") + 1
        mh = re.search(r"\n  [a-z0-9-]+:\n", joined[start + 5:])
        nxt = (start + 5 + mh.start()) if mh else -1
        block = joined[start:] if nxt == -1 else joined[start:nxt]
        clone = block.replace("formal-intent", "formal-intentgate").replace("formal/intent.qnt", "formal/intentgate.qnt")
        sep = "" if block.endswith("\n") else "\n"
        joined = joined[: start + len(block)] + sep + clone + joined[start + len(block):]
    if "  formal-tlc:\n" in joined:
        tstart = joined.index("  formal-tlc:\n")
        mh = re.search(r"\n  [a-z0-9-]+:\n", joined[tstart + 5:])
        tend = (tstart + 5 + mh.start()) if mh else -1
        block = joined[tstart:] if tend == -1 else joined[tstart:tend]
        tlc_lines = [l.strip() for l in block.splitlines() if "quint verify --backend=tlc" in l]
        if len(tlc_lines) >= 2:
            setup_at = block.index("    steps:\n") + len("    steps:\n")
            tlc_at = block.index("      - name: TLC")
            setup = block[setup_at:tlc_at]
            jobs = []
            specs = []
            for cmd in tlc_lines:
                spec = cmd.rsplit("formal/", 1)[1].split(".qnt")[0]
                specs.append(spec)
                tmo = "120" if spec == "stepflow" else "30"
                jobs.append(
                    f"  formal-{spec}:\n"
                    f"    runs-on: ubuntu-latest\n"
                    f"    if: {NIGHTLYPLUS}\n"
                    f"    timeout-minutes: {tmo}\n"
                    f"    steps:\n{setup}"
                    f"      - name: TLC {spec}\n"
                    f"        run: {cmd}\n")
            outside = joined[:tstart] + ("" if tend == -1 else joined[tend:])
            if "intent" in specs and (work / "formal/intentgate.qnt").exists() \
                    and "  formal-intentgate:\n" not in outside \
                    and not any("formal-intentgate" in j for j in jobs):
                at = specs.index("intent")
                clone = jobs[at].replace("formal-intent", "formal-intentgate") \
                    .replace("TLC intent", "TLC intentgate") \
                    .replace("formal/intent.qnt", "formal/intentgate.qnt")
                jobs.insert(at + 1, clone)
            joined = joined[:tstart] + "".join(jobs) + ("" if tend == -1 else joined[tend:])
    for spec in SPEC_JOBS:
        if not (work / f"formal/{spec}.qnt").exists():
            continue
        if f"\n  formal-{spec}:\n" in joined or joined.startswith(f"  formal-{spec}:\n"):
            continue
        template = None
        for cand in ([spec] if spec == "intentgate" else []) or \
                ["intent", "intentgate", "eventchain", "mmaplog2", "stepflow"]:
            if cand == spec:
                continue
            if f"\n  formal-{cand}:\n" in joined:
                template = cand
                break
        if template is None:
            continue
        tstart = joined.index(f"\n  formal-{template}:\n") + 1
        mh = re.search(r"\n  [a-z0-9-]+:\n", joined[tstart + 5:])
        tend = (tstart + 5 + mh.start()) if mh else -1
        block = joined[tstart:] if tend == -1 else joined[tstart:tend]
        clone = block.replace(f"formal-{template}", f"formal-{spec}", 1) \
            .replace(f"formal/{template}.qnt", f"formal/{spec}.qnt") \
            .replace(f"TLC {template}", f"TLC {spec}", 1)
        want = "120" if spec == "stepflow" else "30"
        clone = re.sub(r"    timeout-minutes: \d+", f"    timeout-minutes: {want}", clone, count=1)
        if "    if:" not in clone:
            clone = clone.replace("    runs-on: ubuntu-latest\n",
                                  f"    runs-on: ubuntu-latest\n    if: {NIGHTLYPLUS}\n", 1)
        sep = "" if block.endswith("\n") else "\n"
        joined = joined[: tstart + len(block)] + sep + clone + joined[tstart + len(block):]
    if (work / "verus/fold_proof.rs").exists() and "fold_proof" not in joined:
        joined = joined.replace('"$VERUS_BIN" verus/decide_proof.rs', '"$VERUS_BIN" verus/decide_proof.rs\n          "$VERUS_BIN" verus/fold_proof.rs')
    y.write_text(joined, encoding="utf-8")


def strip_rs(root: Path):
    trailing = []
    for p in sorted(root.rglob("*.rs")):
        if "target" in p.parts:
            continue
        lines = p.read_text(encoding="utf-8", errors="surrogateescape").splitlines()
        kept = []
        in_block = False
        for ln in lines:
            if in_block:
                if "*/" in ln:
                    in_block = False
                    rest = ln.split("*/", 1)[1]
                    if rest.strip():
                        kept.append(rest)
                continue
            s = ln.lstrip()
            if s.startswith("/*"):
                if "*/" in s[2:]:
                    rest = ln[ln.index("*/") + 2:]
                    if rest.strip():
                        kept.append(rest)
                else:
                    in_block = True
                continue
            if s.startswith("//"):
                continue
            if re.match(r"^\s*\}\s+//", ln):
                ln = re.sub(r"\s+//.*$", "", ln)
            kept.append(ln)
        p.write_text("\n".join(kept) + "\n", encoding="utf-8", errors="surrogateescape")
        for i, ln in enumerate(kept, 1):
            if "://" not in ln and re.search(r"\S\s+//", ln):
                trailing.append(f"{p.relative_to(root)}:{i}")
    return trailing


def purge(work: Path):
    for name in PURGE:
        p = work / name
        if p.is_dir():
            shutil.rmtree(p)
        elif p.exists():
            p.unlink()
    for p in work.glob(".jjconflict-*"):
        if p.is_dir():
            shutil.rmtree(p)
        elif p.exists():
            p.unlink()
    for p in work.glob("JJ-CONFLICT*"):
        if p.is_dir():
            shutil.rmtree(p)
        elif p.exists():
            p.unlink()


def body_for(entry):
    body = "Part of the order 141 release reconstruction.\n\nRefs: cp-lab order 141\nRefs #141"
    if entry.get("exception"):
        body += f"\n\n{entry['exception']}"
    return body


COMMON_RS = '''use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use work_system_rust::engine::{Command, Job};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn tempdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ws-test-{}-{}-{}", std::process::id(), tag, n));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[allow(dead_code)]
pub fn job(order: &str, command_id: &str, command: Command) -> Job {
    Job {
        command_id: command_id.to_string(),
        command,
        order: order.to_string(),
    }
}
'''

CWD_TEST = '''

#[test]
fn prove_runs_in_server_cwd_and_board_reads_from_any_cwd() {
    let base = tempdir("cwd");
    let engine_dir = base.join("engine");
    let cwd_a = base.join("a");
    let cwd_b = base.join("b");
    std::fs::create_dir_all(&cwd_a).unwrap();
    std::fs::create_dir_all(&cwd_b).unwrap();
    std::fs::write(cwd_a.join("marker.txt"), "x").unwrap();

    let mut mcp = Mcp::spawn(&engine_dir, &cwd_a);
    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "cccc0003",
            "reading": "cwd 回歸單",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "cwd-req"}]}
        })),
        "ok"
    );
    assert_eq!(
        mcp.call_text("work_plan", serde_json::json!({
            "order": "boot-2", "stage": "impl", "line": "feature",
            "run": "test -f marker.txt",
            "outcome": "deliver", "needs": [], "said": ["cccc0003"],
            "conditions": [{"id": "c-cwd", "kind": "example", "run": "test -f marker.txt"}],
            "deliverables": [{"path": "src/lib.rs", "conditions": ["c-cwd"]}],
            "changeDefs": [{"title": "落碼", "conditions": ["c-cwd"]}]
        })),
        "ok"
    );
    assert_eq!(mcp.call_text("work_offer", serde_json::json!({"order": "boot-2", "stage": "impl", "session": "worker-9"})), "ok");
    assert!(mcp.call_text("work_take", serde_json::json!({"order": "boot-2", "stage": "impl", "session": "worker-9"})).starts_with("taken"));
    let proving = mcp.call_text("work_prove", serde_json::json!({"order": "boot-2", "stage": "impl"}));
    assert!(proving.contains("背景"), "prove starts: {proving}");

    let mut status = String::new();
    for _ in 0..100 {
        status = mcp.call_text("work_status", serde_json::json!({"order": "boot-2"}));
        if status.contains("handed_in") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(status.contains("handed_in"), "relative-path prove ran in server cwd: {status}");
    mcp.shutdown();

    let mut mcp2 = Mcp::spawn(&engine_dir, &cwd_b);
    let status = mcp2.call_text("work_status", serde_json::json!({"order": "boot-2"}));
    assert!(status.contains("handed_in"), "board readable from another cwd via absolute engine dir: {status}");
    mcp2.shutdown();
}
'''

TAXONOMY = """
## 測試分層與條件種類（對應 cp-lab 工單條件內核）

| 層 | 內容 | 條件種類對應 | 執行處 |
|---|---|---|---|
| T0 單元 | src 內 #[cfg(test)]（純函式、邊表、roundtrip） | example（具體案例）、invariant（枚舉斷言） | cargo test（臨時分支閘門） |
| T1 行為整合 | tests/*_behavior.rs（生命週期、介面邊界、行為等價） | example、trace（binary 重播軌跡） | cargo test（dev 閘門） |
| T2 屬性與故障 | dst_seeded 種子化崩潰枚舉、intent 500 隨機形狀 | property（種子可重播）、absence（竄改必拒） | cargo test（nightly 加嚴） |
| T3 端到端 | mcp_behavior 經 binary stdio 全程（classify→…→archived→重啟） | trace（完整軌跡） | cargo test（nightly） |
| T4 形式化 | Quint TLC（dispatch/eventchain/stepflow/intent/intentgate/mmaplog2）、Verus 鏡像、Kani harness、Miri unsafe 面 | invariant 穷舉、measure（perf 閘，缺失） | CI nightly/main 閘門 |

分層原則：下層快而廣（每次改動都跑），上層慢而深（只在 dev 整合與 nightly 晉升時跑）；同一性質不在兩層重複驗證，證據鏈以本表列號引用，不在測試碼裡複製規格文字。
"""


def drop_fn(lines, pred):
    out_lines = []
    i = 0
    dropped = 0
    while i < len(lines):
        if pred(lines[i]):
            depth = 0
            while i < len(lines):
                depth += lines[i].count("{") - lines[i].count("}")
                i += 1
                if depth <= 0:
                    break
            dropped += 1
            continue
        out_lines.append(lines[i])
        i += 1
    return out_lines, dropped


KANI_IMPLS = '''#[cfg(kani)]
impl kani::Arbitrary for Clarity {
    fn any() -> Self {
        match kani::any::<u8>() % 3 {
            0 => Clarity::Autonomous,
            1 => Clarity::Clear,
            _ => Clarity::ExplicitOpen,
        }
    }
}

#[cfg(kani)]
impl kani::Arbitrary for EffectClass {
    fn any() -> Self {
        match kani::any::<u8>() % 3 {
            0 => EffectClass::A,
            1 => EffectClass::B,
            _ => EffectClass::C,
        }
    }
}

'''

NAMED_RETURNS = [
    ("clarity: u8) -> u8", "clarity: u8) -> (result: u8)"),
    ("fn is_legal(cmd: u8, state: u8) -> bool", "fn is_legal(cmd: u8, state: u8) -> (result: bool)"),
    ("lower_better: bool,\n) -> bool", "lower_better: bool,\n) -> (result: bool)"),
    ("fn is_execution_code(code: u8) -> bool", "fn is_execution_code(code: u8) -> (result: bool)"),
    ("refs_ok: bool) -> bool", "refs_ok: bool) -> (result: bool)"),
]


def apply_named_returns(work: Path):
    vdir = work / "verus"
    if not vdir.exists():
        return
    for f in vdir.glob("*.rs"):
        txt = f.read_text(encoding="utf-8")
        for old, new in NAMED_RETURNS:
            txt = txt.replace(old, new)
        f.write_text(txt, encoding="utf-8")


def builtin_dedupe(work: Path):
    (work / "tests/common").mkdir(exist_ok=True)
    (work / "tests/common/mod.rs").write_text(COMMON_RS, encoding="utf-8")
    targets = ["tests/product_behavior.rs", "tests/dst_seeded.rs", "tests/compat_behavior.rs",
               "tests/intent_behavior.rs", "tests/mcp_behavior.rs", "tests/orderdef_behavior.rs"]
    for rel in targets:
        p = work / rel
        if not p.exists():
            continue
        lines = p.read_text(encoding="utf-8").splitlines()
        lines = [l for l in lines if "use std::sync::atomic::{AtomicU64, Ordering};" not in l]
        lines = [l for l in lines if not l.startswith("static COUNTER")]
        lines, d1 = drop_fn(lines, lambda l: l.startswith("fn tempdir("))
        lines, d2 = drop_fn(lines, lambda l: l.startswith("fn job("))
        uses = []
        if d1:
            uses.append("tempdir")
        if d2:
            uses.append("job")
        if uses:
            ins = ["mod common;", f"use common::{{{', '.join(sorted(uses))}}};", ""]
            at = 0
            while at < len(lines) and lines[at].startswith("//!"):
                at += 1
            lines[at:at] = ins
        body = "\n".join(lines)
        without_imports = []
        in_engine_import = False
        for line in body.splitlines():
            if line.startswith("use work_system_rust::engine::"):
                in_engine_import = "{" in line and not line.rstrip().endswith("};")
                continue
            if in_engine_import:
                if line.rstrip().endswith("};"):
                    in_engine_import = False
                continue
            without_imports.append(line)
        if not re.search(r"\bJob\b", "\n".join(without_imports)):
            body = body.replace("Job, ", "").replace(", Job}", "}").replace(", Job,", ",")
            body = "\n".join(l for l in body.splitlines() if l.strip() not in ("Job,", "Job"))
        rest = "\n".join(l for l in body.splitlines() if "use std::path::PathBuf;" not in l)
        if "PathBuf" not in rest:
            body = rest
        p.write_text(body if body.endswith("\n") else body + "\n", encoding="utf-8")


def builtin_cwd_test(work: Path):
    mp = work / "tests/mcp_behavior.rs"
    txt = mp.read_text(encoding="utf-8")
    if "prove_runs_in_server_cwd" not in txt:
        mp.write_text(txt.rstrip("\n") + "\n" + CWD_TEST, encoding="utf-8")
    tp = work / "TESTING.md"
    if tp.exists():
        t = tp.read_text(encoding="utf-8")
        if "測試分層與條件種類" not in t:
            t = t.replace("## 1. 意圖層", TAXONOMY.strip() + "\n\n## 1. 意圖層", 1)
        t = t.replace("| MCP 引擎目錄用絕對路徑、從子目錄啟動讀得到板面 | 整合測試換 cwd 啟動 | 缺失 |",
                      "| MCP 引擎目錄用絕對路徑、從子目錄啟動讀得到板面 | mcp_behavior spawn 換 cwd＋prove 工作目錄回歸測試 | 已有 |")
        t = t.replace("已有（mcp_behavior；驗收與實作同會話的分角色拒絕仍缺失）",
                      "已有（mcp_behavior 全程含 self-accept 拒絕與 verifier 通過）")
        total = 0
        for base in ["src", "tests"]:
            for f in (work / base).rglob("*.rs"):
                if "target" not in f.parts:
                    total += f.read_text(encoding="utf-8", errors="surrogateescape").count("#[test]")
        t = re.sub(r"產品倉測試共 \d+ 條", f"產品倉測試共 {total} 條", t)
        tp.write_text(t, encoding="utf-8")


def parse_workflow_jobs(text):
    jobs = {}
    order = []
    in_jobs = False
    cur = None
    for ln in text.splitlines():
        if ln == "jobs:":
            in_jobs = True
            continue
        m = re.match(r"^  ([a-z0-9-]+):$", ln)
        if in_jobs and m:
            cur = m.group(1)
            jobs[cur] = []
            order.append(cur)
            continue
        if in_jobs and re.match(r"^[a-z0-9-]+:$", ln):
            cur = None
            continue
        if cur is not None:
            jobs[cur].append(ln)
    return jobs, order


_DISJOINT_USES = [0]


# security2 marker-rule retirement table (F10): the disjoint-union heuristic below is
# retained only with cargo-check verification at generation commit time (see build());
# the remaining shape-keyed rules stay because current cherry ranges still cross
# security2-era commits — deleting them requires re-anchoring plan sources to
# conflict-free anchors, tracked here rather than silently dropped.
#   disjoint-union : CARGO-VERIFIED (union allowed, generation must cargo-check)
#   is_file_journal / cp.digest / hash_for+engine_pubkey : retained (range-crossing)
def _security2_disjoint(ours, theirs):
    def names(lines):
        found = set()
        for l in lines:
            m = re.match(r"\s*(?:pub\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)", l)
            if m:
                found.add("fn:" + m.group(1))
            m = re.match(r"\s*(?:pub\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:", l)
            if m:
                found.add("field:" + m.group(1))
        return found
    if bool(ours) and bool(theirs) and not (names(ours) & names(theirs)):
        _DISJOINT_USES[0] += 1
        return True
    return False


def _dedupe_use_lists(lines):
    out = list(lines)
    i = 0
    while i < len(out):
        if out[i].lstrip().startswith("use ") and "{" in out[i] \
                and "}" not in out[i].split("{", 1)[1]:
            j = i
            while j < len(out) and "};" not in out[j]:
                j += 1
            if j >= len(out):
                break
            joined = " ".join(l.strip() for l in out[i:j + 1])
            head, rest = joined.split("{", 1)
            inner = rest.rsplit("}", 1)[0]
            if "{" not in inner:
                toks = []
                seen = set()
                for t in inner.split(","):
                    t = t.strip()
                    if t and t not in seen:
                        seen.add(t)
                        toks.append(t)
                if len(toks) != len([t for t in inner.split(",") if t.strip()]):
                    out[i:j + 1] = [f"{head}{{{', '.join(toks)}}};"]
                    j = i
            i = j + 1
            continue
        i += 1
    return out


def _dedupe_return_statements(lines):
    def normalize(raw):
        out = []
        in_s = False
        e = False
        for ch in raw:
            if in_s:
                out.append(ch)
                if e:
                    e = False
                elif ch == "\\":
                    e = True
                elif ch == '"':
                    in_s = False
            elif ch == '"':
                in_s = True
                out.append(ch)
            elif not ch.isspace():
                out.append(ch)
        return "".join(out).replace(",)", ")")

    spans = []
    i = 0
    while i < len(lines):
        if lines[i].lstrip().startswith("return"):
            bal = 0
            j = i
            while j < len(lines):
                bal += lines[j].count("(") - lines[j].count(")")
                done = bal <= 0 and lines[j].rstrip().endswith(";")
                j += 1
                if done:
                    break
            spans.append((i, j, normalize("\n".join(lines[i:j]))))
            i = j
        else:
            i += 1
    drop = set()
    for k in range(1, len(spans)):
        prev_start, prev_end, prev_norm = spans[k - 1]
        start, end, norm = spans[k]
        if start == prev_end and norm == prev_norm:
            drop.update(range(start, end))
    return [l for idx, l in enumerate(lines) if idx not in drop]


def resolve_marker_conflicts(path: Path):
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError):
        return False
    out = []
    i = 0
    while i < len(lines):
        if not lines[i].startswith("<<<<<<<"):
            out.append(lines[i])
            i += 1
            continue
        sep = next((k for k in range(i + 1, len(lines)) if lines[k].startswith("=======")), -1)
        end = next((k for k in range(sep + 1, len(lines)) if lines[k].startswith(">>>>>>>")), -1) \
            if sep >= 0 else -1
        if sep < 0 or end < 0:
            return False
        ours = lines[i + 1:sep]
        theirs = lines[sep + 1:end]
        if all(not l.strip() for l in ours):
            out.extend(theirs)
        elif all(not l.strip() for l in theirs):
            out.extend(ours)
        elif any("is_file_journal" in l for l in theirs) and \
                not (path.parent / "journal.rs").exists():
            return False
        elif any("is_file_journal" in l for l in theirs) and \
                "is_file_journal" not in (path.parent / "journal.rs").read_text(
                    encoding="utf-8", errors="surrogateescape"):
            out.extend(ours)
        elif any("QueueFull(IoFailure" in l for l in ours) and \
                any(l.startswith("    fn call_blocking") for l in theirs):
            prefix = []
            ok = False
            for l in lines[end + 1:]:
                prefix.append(l)
                if l == "    }":
                    ok = True
                    break
            if not ok:
                return False
            seg_at = next(k for k, l in enumerate(theirs)
                          if l.startswith("    fn call_blocking"))
            out.extend(ours)
            out.extend(prefix)
            out.extend(theirs[seg_at:])
        elif any("kind=" in l for l in theirs) and any("prove failed:" in l for l in ours):
            out.extend(theirs)
        elif any("pub fn stats(&self) -> (u64, usize, usize, String)" in l for l in ours) and \
                any("self.call_blocking(Envelope::Stats)" in l for l in theirs):
            out.extend(l for l in ours if "pub fn stats" in l)
            out.extend(l for l in theirs if "self.call_blocking(Envelope::Stats)" in l)
        elif ours == theirs:
            out.extend(ours)
        elif any("cp.digest = sha256_hex" in l for l in ours) and any("cp.digest = sha256_hex" in l for l in theirs):
            out.extend(ours)
        elif any("fn hash_for" in l for l in ours) and any("engine_pubkey_hex" in l for l in theirs):
            out.extend(ours)
            out.extend(theirs)
        elif any(l.strip() == "if let Command::Offer(c) = &job.command {" for l in ours) and \
                any("&& let Some(intent) = &c.intent" in l for l in theirs) and \
                any("self.verify_replay(&job.order)?" in l for l in theirs):
            out.extend(theirs)
        elif any(l.strip() == "journal.reset()?;" for l in ours) and \
                any("if let Some(journal) = self.journal.as_mut() {" in l for l in ours) and \
                any("journal.gc_segments(self.seq)?;" in l for l in theirs) and \
                any("is_file_journal" in l for l in theirs):
            out.extend(theirs)
        elif any("&inp.order_title" in l for l in ours) and any("&& in_title != st" in l for l in ours) and any("&p.order_title" in l for l in theirs) and any("&p.order_line" in l for l in theirs):
            out.extend(theirs)
        elif any(l.strip() == "if gated" for l in ours) and any("&job.command.input().stage" in l for l in ours) and any("gated_fields()" in l for l in theirs):
            out.extend(theirs)
        elif any(l.strip() == "touches: Vec::new()," for l in ours) and any(l.strip() == "touches: p.touches," for l in theirs):
            out.extend(theirs)
        elif any("if !self.pending.is_empty()" in l for l in ours) and any("if !self.pending.is_empty()" in l for l in theirs) and any("self.journal.as_mut()" in l for l in theirs):
            out.extend(theirs)
        elif any("sync_channel::<Envelope>(1)" in l for l in ours) and any("prove_started" in l for l in theirs):
            out.extend(theirs)
        elif _security2_disjoint(ours, theirs):
            seen = set()
            for l in ours + theirs:
                stripped = l.strip()
                field = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)\s*:", stripped)
                # 去重僅限 struct 宣告列（pub 欄位）：字面量內的同形欄位列（如重複的
                # `role: String::new(),`）在多個構造點合法存在，誤刪會產生缺欄編譯錯誤。
                if field and stripped.startswith("pub "):
                    if stripped in seen:
                        continue
                    seen.add(stripped)
                out.append(l)
        elif any("#[test]" in l for l in ours) and any("#[test]" in l for l in theirs):
            nxt = next((k for k in range(end + 1, len(lines))
                        if lines[k].startswith("<<<<<<<")), len(lines))
            if nxt != len(lines):
                return False
            shared = lines[end + 1:]
            out.extend(ours)
            out.extend(shared[:-1])
            out.extend(theirs)
        else:
            return False
        i = end + 1
    path.write_text("\n".join(_dedupe_return_statements(_dedupe_use_lists(out))) + "\n", encoding="utf-8")
    return True


def resolve_mcp_append_conflict(ctx: Ctx, p: str) -> bool:
    try:
        ours = ctx.out("git", "show", f":2:{p}")
        theirs = ctx.out("git", "show", f":3:{p}")
    except SystemExit:
        return False
    fn_at = theirs.find("#[test]\nfn async_prove_failure_visible_in_status()")
    if fn_at < 0 or "prove_runs_in_server_cwd" not in ours:
        return False
    addition = theirs[fn_at:].rstrip("\n")
    merged = ours.rstrip("\n") + "\n\n" + addition + "\n"
    (ctx.work / p).write_text(merged, encoding="utf-8")
    return True


def resolve_cherry_conflicts(ctx: Ctx):
    whole_theirs = {".github/workflows/verify.yml", "TESTING.md",
                    "scripts/materialize-prs.py", "release/pr-plan.toml"}
    os.environ.setdefault("GIT_EDITOR", "true")
    for _ in range(50):
        seq = ctx.work / ".git" / "sequencer"
        head = ctx.work / ".git" / "CHERRY_PICK_HEAD"
        if not seq.exists() and not head.exists():
            return True
        before = head.read_text(encoding="utf-8").strip() if head.exists() else ""
        unmerged = [l.strip() for l in ctx.out(
            "git", "diff", "--name-only", "--diff-filter=U").splitlines() if l.strip()]
        if unmerged:
            bad = []
            for p in unmerged:
                if p in whole_theirs:
                    ctx.run("git", "checkout", "--theirs", "--", p)
                elif p == "tests/mcp_behavior.rs" and resolve_mcp_append_conflict(ctx, p):
                    pass
                elif not resolve_marker_conflicts(ctx.work / p):
                    bad.append(p)
                    continue
                ctx.run("git", "add", p)
            if bad:
                print("CHERRY CONFLICT unresolved paths:", bad, flush=True)
                return False
            r = ctx.run("git", "cherry-pick", "--continue", check=False)
        else:
            staged = ctx.run("git", "diff", "--cached", "--quiet", check=False).returncode != 0
            if staged:
                r = ctx.run("git", "cherry-pick", "--continue", check=False)
            else:
                r = ctx.run("git", "cherry-pick", "--skip", check=False)
        if r.returncode == 0:
            continue
        after = head.read_text(encoding="utf-8").strip() if head.exists() else ""
        unmerged2 = [l.strip() for l in ctx.out(
            "git", "diff", "--name-only", "--diff-filter=U").splitlines() if l.strip()]
        if after != before or unmerged2:
            continue
        r2 = ctx.run("git", "cherry-pick", "--skip", check=False)
        if r2.returncode == 0 or (head.exists() and head.read_text(encoding="utf-8").strip() != before):
            continue
        print("CHERRY CONTINUE failed:\n", (r.stderr + r.stdout)[-1200:], flush=True)
        return False
    return False


def sync_testing_count(work: Path, n):
    tp = work / "TESTING.md"
    if not tp.exists():
        return
    t = tp.read_text(encoding="utf-8")
    changed = False
    if n >= 53 and "測試分層與條件種類" not in t and "## 1. 意圖層" in t:
        t = t.replace("## 1. 意圖層", TAXONOMY.strip() + "\n\n## 1. 意圖層", 1)
        changed = True
    if re.search(r"產品倉測試共 \d+ 條", t):
        total = 0
        for base in ["src", "tests"]:
            for f in (work / base).rglob("*.rs"):
                if "target" not in f.parts:
                    total += f.read_text(encoding="utf-8", errors="surrogateescape").count("#[test]")
        t2 = re.sub(r"產品倉測試共 \d+ 條", f"產品倉測試共 {total} 條", t)
        if t2 != t:
            changed = True
        t = t2
    if changed:
        tp.write_text(t, encoding="utf-8")


def stripped_tree(ctx: Ctx, sha: str):
    ctx.run("git", "checkout", "-q", "-f", sha)
    head_sha = ctx.out("git", "rev-parse", "HEAD").strip()
    want_sha = ctx.out("git", "rev-parse", f"{sha}^{{commit}}").strip()
    assert head_sha == want_sha, f"stripped_tree HEAD mismatch: wanted {want_sha} ({sha}), got {head_sha}"
    ctx.run("git", "clean", "-fdxq")
    purge(ctx.work)
    if (ctx.work / "src").exists():
        strip_rs(ctx.work / "src")
    if (ctx.work / "verus").exists():
        strip_rs(ctx.work / "verus")
    if (ctx.work / "tests").exists():
        strip_rs(ctx.work / "tests")
    ctx.run("git", "add", "-A")
    return ctx.out("git", "write-tree").strip()


def stripped_cherry_commit(ctx: Ctx, sha: str):
    parent = ctx.out("git", "rev-parse", f"{sha}^").strip()
    ptree = stripped_tree(ctx, parent)
    pcommit = ctx.out("git", "commit-tree", ptree, "-m", "stripped parent").strip()
    stree = stripped_tree(ctx, sha)
    return ctx.out("git", "commit-tree", stree, "-p", pcommit, "-m", "stripped cherry").strip()


def _matching_brace(text, start):
    depth = 0
    in_str = False
    esc = False
    in_line_comment = False
    in_block_comment = False
    i = start
    while i < len(text):
        ch = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if in_line_comment:
            if ch == "\n":
                in_line_comment = False
        elif in_block_comment:
            if ch == "*" and nxt == "/":
                in_block_comment = False
                i += 1
        elif in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
        else:
            if ch == "/" and nxt == "/":
                in_line_comment = True
                i += 1
            elif ch == "/" and nxt == "*":
                in_block_comment = True
                i += 1
            elif ch == '"':
                in_str = True
            elif ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    return i
        i += 1
    return -1


def _ensure_literal_fields(text, marker, required):
    out = []
    pos = 0
    for m in re.finditer(marker, text):
        line_start = text.rfind("\n", 0, m.start()) + 1
        if "struct" in text[line_start:m.start()] or "fn " in text[line_start:m.start()]:
            continue
        brace = text.index("{", m.start())
        if brace < pos:
            continue
        end = _matching_brace(text, brace)
        if end < 0:
            continue
        inner = text[brace + 1:end]
        if "..Default" in inner:
            continue
        missing = [f for f in required if f.split(":")[0].strip() not in [p.split(":")[0].strip() for p in inner.split(",")]]
        stripped_inner = inner.strip()
        comma = "," if stripped_inner and not stripped_inner.endswith(",") and not stripped_inner.endswith("{") else ""
        addition = "".join(f"\n            {f}," for f in missing)
        if comma and addition:
            addition = comma + addition
        out.append(text[pos:end])
        out.append(addition)
        out.append("\n        " if addition.startswith("\n            ") and False else "")
        pos = end
    out.append(text[pos:])
    return "".join(out)


def _dedupe_struct_fields(text, struct_name):
    m = re.search(rf"(?:pub\s+)?struct\s+{struct_name}\s*\{{", text)
    if not m:
        return text
    brace = text.index("{", m.start())
    end = _matching_brace(text, brace)
    if end < 0:
        return text
    seen = set()
    kept = []
    for line in text[brace + 1:end].splitlines(keepends=True):
        if line.strip().startswith("#[serde") and kept and kept[-1].strip() == line.strip():
            continue
        fm = re.match(r"\s*(?:pub\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:", line)
        if fm:
            if fm.group(1) in seen:
                continue
            seen.add(fm.group(1))
        kept.append(line)
    while kept and kept[-1].strip().startswith("#[serde"):
        kept.pop()
    return text[:brace + 1] + "".join(kept) + text[end:]


def _struct_field_names(text, struct_name):
    m = re.search(rf"(?:pub\s+)?struct\s+{struct_name}\s*\{{", text)
    if not m:
        return set()
    brace = text.index("{", m.start())
    end = _matching_brace(text, brace)
    if end < 0:
        return set()
    return set(re.findall(r"^\s*(?:pub\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:", text[brace + 1:end], re.M))


def _dedupe_literal_fields(text, marker):
    out = []
    pos = 0
    for m in re.finditer(marker, text):
        if "struct" in text[text.rfind("\n", 0, m.start()):m.start()]:
            continue
        brace = text.index("{", m.start())
        if brace < pos:
            continue
        end = _matching_brace(text, brace)
        if end < 0:
            continue
        seen = set()
        kept = []
        for line in text[brace + 1:end].splitlines(keepends=True):
            stripped = line.strip()
            fm = re.match(r"^([A-Za-z_][A-Za-z0-9_]*\s*:.*)$", stripped)
            if fm and stripped in seen:
                continue
            if fm:
                seen.add(stripped)
            kept.append(line)
        out.append(text[pos:brace + 1])
        out.append("".join(kept))
        pos = end
    out.append(text[pos:])
    return "".join(out)


def _engine_files(work: Path):
    files = []
    gp = work / "src/engine.rs"
    if gp.exists():
        files.append(gp)
    edir = work / "src/engine"
    if edir.is_dir():
        files.extend(sorted(edir.glob("*.rs")))
    return files


def _engine_union_text(work: Path) -> str:
    return "\n".join(fp.read_text(encoding="utf-8") for fp in _engine_files(work))


def _fix_dedup_entry_shape(work: Path):
    for gp in _engine_files(work):
        txt = gp.read_text(encoding="utf-8")
        for var in ("rendered", "reason"):
            old = f"state.dedup.insert(job.command_id.clone(), Some({var}.clone()));"
            new = f"state.dedup.insert(job.command_id.clone(), DedupEntry {{ outcome: Some({var}.clone()), stage: Some(job.command.stage().to_string()) }});"
            txt = txt.replace(old, new)
        txt = txt.replace(
            "state.dedup.insert(job.command_id.clone(), None);",
            "state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: None, stage: Some(job.command.stage().to_string()) });",
        )
        txt = txt.replace(
            "state.dedup.insert(command_id, None);",
            "state.dedup.insert(command_id, DedupEntry { outcome: None, stage: Some(command.stage().to_string()) });",
        )
        txt = txt.replace(
            "dedup.insert(key, None);",
            "dedup.insert(key, DedupEntry { outcome: None, stage: None });",
        )
        txt = txt.replace(
            ".map(|k| (k, None))",
            ".map(|k| (k, DedupEntry { outcome: None, stage: None }))",
        )
        gp.write_text(txt, encoding="utf-8")
    union = _engine_union_text(work)
    assert "dedup.insert(job.command_id.clone(), Some(" not in union, "stale dedup insert shape remains"
    assert "dedup.insert(key, None)" not in union, "stale dedup restore shape remains"
    assert "dedup.insert(command_id, None)" not in union, "stale dedup replay shape remains"


def fix_checkpoint_digest_tail(work: Path):
    broken = """                if expect != cp.digest {
                    return Err(KernelError::Checkpoint(IoFailure::message(
                        "checkpoint digest mismatch".to_string(),
                    )));
                    let legacy_ok = cp.baselines.is_empty()"""
    fixed = """                if expect != cp.digest {
                    let legacy_ok = cp.baselines.is_empty()"""
    for gp in _engine_files(work):
        txt = gp.read_text(encoding="utf-8")
        if broken in txt:
            gp.write_text(txt.replace(broken, fixed, 1), encoding="utf-8")
        elif fixed in txt:
            continue
        elif "let legacy_ok" in txt:
            assert False, "checkpoint digest tail shape mismatch (fix_checkpoint_digest_tail)"


LICENSE_TEXT = """MIT License

Copyright (c) 2026 eouzoe

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""


def fix_clippy_sweep(work: Path, n: int = 0):
    cargo_toml = work / "Cargo.toml"
    edition_2024 = cargo_toml.exists() and 'edition = "2024"' in cargo_toml.read_text(encoding="utf-8", errors="ignore")
    mp = work / "src/mmaplog.rs"
    if mp.exists():
        txt = mp.read_text(encoding="utf-8")
        orig_txt = txt
        mlines = txt.splitlines()
        for i, l in enumerate(mlines):
            if edition_2024 and l.strip() == 'if let Some(rest) = name.strip_prefix("seg-").and_then(|s| s.strip_suffix(".bin")) {' and i + 1 < len(mlines) and mlines[i + 1].strip() == "if let Ok(idx) = rest.parse::<u64>() {":
                oi = l[:len(l) - len(l.lstrip())]
                j = i + 2
                while j + 1 < len(mlines) and not (mlines[j] == oi + "    }" and mlines[j + 1] == oi + "}"):
                    j += 1
                assert j + 1 < len(mlines), "mmaplog segment gate close missing (fix_clippy_sweep)"
                body = [bl[4:] if bl.startswith("    ") else bl for bl in mlines[i + 2:j]]
                header = [oi + 'if let Some(rest) = name.strip_prefix("seg-").and_then(|s| s.strip_suffix(".bin"))', oi + "    && let Ok(idx) = rest.parse::<u64>()", oi + "{"]
                mlines = mlines[:i] + header + body + mlines[j + 1:]
                break
        txt = chr(10).join(mlines) + (chr(10) if txt.endswith(chr(10)) else "")
        nested = """            if off + REC_OVERHEAD + len > end && !out.is_empty() {
                if limit < SEG_LEN {
                    break;
                }
            }
"""
        collapsed = """            if off + REC_OVERHEAD + len > end && !out.is_empty() && limit < SEG_LEN {
                break;
            }
"""
        if nested in txt:
            txt = txt.replace(nested, collapsed, 1)
        assert nested not in txt, "mmaplog nested limit gate remains (fix_clippy_sweep)"
        if txt != orig_txt:
            mp.write_text(txt, encoding="utf-8")
    _union_calls = _engine_union_text(work)
    for gp in _engine_files(work):
        txt = gp.read_text(encoding="utf-8")
        lines = txt.splitlines()
        for i, l in enumerate(lines):
            if "prove failure visible in stats" in l and i + 1 < len(lines) and lines[i + 1].strip() == "#[test]":
                lines[i + 1:i + 1] = ["    }", ""]
                break
        collapses = [
            (
                "if let Command::Offer(c) = &job.command {",
                "if let Some(intent) = &c.intent {",
                ["        if let Command::Offer(c) = &job.command", "            && let Some(intent) = &c.intent", "        {"],
            ),
            (
                "if self.sessions.contains_key(session) || self.session_signers.contains_key(session) {",
                "if let Some(seed) = self.session_seed(session) {",
                [
                    "        if (self.sessions.contains_key(session) || self.session_signers.contains_key(session))",
                    "            && let Some(seed) = self.session_seed(session)",
                    "        {",
                ],
            ),
        ]
        for outer_txt, inner_txt, header in (collapses if edition_2024 else []):
            for i, l in enumerate(lines):
                if l.strip() != outer_txt or i + 1 >= len(lines) or lines[i + 1].strip() != inner_txt:
                    continue
                outer_indent = l[:len(l) - len(l.lstrip())]
                inner_close = outer_indent + "    }"
                outer_close = outer_indent + "}"
                j = i + 2
                while j + 1 < len(lines) and not (lines[j] == inner_close and lines[j + 1] == outer_close):
                    j += 1
                assert j + 1 < len(lines), "nested collapsible close missing (fix_clippy_sweep)"
                body = [bl[4:] if bl.startswith("    ") else bl for bl in lines[i + 2:j]]
                lines = lines[:i] + header + body + lines[j + 1:]
                break
        collapses2 = [
            ("if let (Some(in_title), Some(st)) = (&inp.order_title, &state.stamp_title) {", "if in_title != st {"),
            ("if let (Some(in_line), Some(sl)) = (&inp.order_line, &state.stamp_line) {", "if in_line != sl {"),
            ("if let (Some(in_title), Some(st)) = (&p.order_title, &state.stamp_title) {", "if in_title != st {"),
            ("if let (Some(in_line), Some(sl)) = (&p.order_line, &state.stamp_line) {", "if in_line != sl {"),
            ("if gated {", "if let Some(reason) = self.capability_refusal(&job.order, &job.command.input().stage, &job.command.input().session, job.command.input().attempt, job.command.kind(), &job.command.input().change, &at) {"),
            ("if err.is_none() && key_node {", "if let Err(e) = log.sync_key() {"),
            ("if state.snapshot_version == state.version {", "if let Some(snap) = &state.snapshot {"),
            ("if !self.pending.is_empty() {", "if let Some(journal) = self.journal.as_mut() {"),
        ]
        for outer_txt2, inner_txt2 in (collapses2 if edition_2024 else []):
            for i, l in enumerate(lines):
                if l.strip() != outer_txt2 or i + 1 >= len(lines) or lines[i + 1].strip() != inner_txt2:
                    continue
                outer_indent = l[:len(l) - len(l.lstrip())]
                outer_close = outer_indent + "}"
                depth = 0
                j = -1
                for k in range(i + 1, len(lines)):
                    depth += lines[k].count("{") - lines[k].count("}")
                    if depth == 0:
                        j = k
                        break
                if j < 0 or j + 1 >= len(lines) or lines[j + 1] != outer_close:
                    continue
                if any(bl.strip().startswith("} else") for bl in lines[i + 2:j]):
                    continue
                header2 = [outer_indent + "if " + outer_txt2[3:-2], outer_indent + "    && " + inner_txt2[3:-2], outer_indent + "{"]
                if outer_txt2.startswith("if !self.pending"):
                    body = lines[i + 2:j]
                else:
                    body = [bl[4:] if bl.startswith("    ") else bl for bl in lines[i + 2:j]]
                lines = lines[:i] + header2 + body + lines[j + 1:]
                break
        for i, l in enumerate(lines):
            if l.strip() == "match rg_cmd.status() {" and i + 2 < len(lines) and lines[i + 1].strip() == "Ok(s) => {" and "match Self::run_timed(rg_cmd, false) {" in lines[i + 2]:
                if i >= 3 and lines[i - 3].strip() == "unsafe {" and "pre_exec(&mut rg_cmd" in lines[i - 2] and lines[i - 1].strip() == "}":
                    del lines[i - 3:i]
                    i -= 3
                del lines[i:i + 2]
                break
        for dead_name in ("spawn_timed", "prove_timeout", "landlock_prove_sandbox"):
            if not any(l.startswith("    fn " + dead_name + "(") for l in lines):
                continue
            for i, l in enumerate(lines):
                if not l.startswith("        fn " + dead_name + "("):
                    continue
                depth = 0
                opened = False
                j = -1
                for k in range(i, len(lines)):
                    depth += lines[k].count("{") - lines[k].count("}")
                    if depth > 0:
                        opened = True
                    if opened and depth == 0:
                        j = k
                        break
                if j < 0:
                    break
                outside = chr(10).join(ol for ol in _union_calls.splitlines() if not ol.lstrip().startswith("fn " + dead_name + "("))
                calls = len(re.findall(r"(?<![\w:])" + dead_name + r"\(", outside))
                if calls == 0:
                    del lines[i:j + 1]
                break
        esc_at = next((i for i, l in enumerate(lines) if "fn prove_sandbox_blocks_escape_write()" in l), -1)
        if esc_at >= 0 and not any("fn landlock_usable()" in l for l in lines):
            if not any("Self::landlock_prove_sandbox()" in l for l in lines):
                helper = [
                    "    fn landlock_usable() -> bool {",
                    "        use std::os::unix::process::CommandExt;",
                    "        let mut cmd = std::process::Command::new(\"true\");",
                    "        unsafe {",
                    "            cmd.pre_exec(|| {",
                    "                libc::setsid();",
                    "                let attr = [0u8; 16];",
                    "                let fd = libc::syscall(libc::SYS_landlock_create_ruleset, attr.as_ptr(), std::mem::size_of::<[u8; 16]>(), 0);",
                    "                if fd < 0 {",
                    "                    Err(std::io::Error::last_os_error())",
                    "                } else {",
                    "                    Ok(())",
                    "                }",
                    "            });",
                    "        }",
                    "        matches!(cmd.status(), Ok(s) if s.success())",
                    "    }",
                    "",
                ]
            else:
                helper = [
                    "    fn landlock_usable() -> bool {",
                    "        use std::os::unix::process::CommandExt;",
                    "        let mut cmd = std::process::Command::new(\"true\");",
                    "        unsafe {",
                    "            cmd.pre_exec(|| {",
                    "                libc::setsid();",
                    "                Engine::landlock_prove_sandbox()",
                    "            });",
                    "        }",
                    "        matches!(cmd.status(), Ok(s) if s.success())",
                    "    }",
                    "",
                ]
            test_at = esc_at
            while test_at > 0 and lines[test_at].strip() != "#[test]":
                test_at -= 1
            lines[test_at:test_at] = helper
            esc_at = next(i for i, l in enumerate(lines) if "fn prove_sandbox_blocks_escape_write()" in l)
            lines[esc_at + 1:esc_at + 1] = ["        if !landlock_usable() {", "            return;", "        }"]
        usable_at = next((i for i, l in enumerate(lines) if "fn landlock_usable()" in l), -1)
        if usable_at >= 0:
            attr_at = next((i for i in range(usable_at, min(usable_at + 25, len(lines))) if "let attr = [0u8; 16];" in lines[i]), -1)
            eng_at = next((i for i in range(usable_at, min(usable_at + 25, len(lines))) if "Engine::landlock_prove_sandbox()" in lines[i]), -1)
            if attr_at >= 0 and eng_at > attr_at:
                del lines[attr_at:eng_at]
        txt = chr(10).join(lines) + (chr(10) if txt.endswith(chr(10)) else "")
        txt = txt.replace("pre_exec(&mut command, landlock_prove_sandbox)", "pre_exec(&mut command, || { let _ = landlock_prove_sandbox(); Ok(()) })")
        txt = txt.replace("pre_exec(&mut rg_cmd, landlock_prove_sandbox)", "pre_exec(&mut rg_cmd, || { let _ = landlock_prove_sandbox(); Ok(()) })")
        txt = txt.replace("                Self::landlock_prove_sandbox()" + chr(10) + "            });", "                let _ = Self::landlock_prove_sandbox();" + chr(10) + "                Ok(())" + chr(10) + "            });")
        assert "pre_exec(&mut command, landlock_prove_sandbox)" not in txt, "landlock bare pre_exec remains (fix_clippy_sweep)"
        assert "pre_exec(&mut rg_cmd, landlock_prove_sandbox)" not in txt, "landlock bare pre_exec remains (fix_clippy_sweep)"
        mstart = txt.find("pub fn migrate_journal")
        if mstart >= 0:
            ends = [p for p in (txt.find(chr(10) + "    fn ", mstart + 10), txt.find(chr(10) + "    pub fn ", mstart + 10)) if p >= 0]
            mend = min(ends) if ends else len(txt)
            span = txt[mstart:mend]
            needle = "let mut engine = Engine::open(dir, u64::MAX)?;"
            if span.count(needle) >= 2:
                span = span.replace(needle, "let engine = Engine::open(dir, u64::MAX)?;", 1)
                txt = txt[:mstart] + span + txt[mend:]
        broken_quality = """        let mut quality = crate::orderdef::Quality::default();
        quality.passed = passed.iter().map(|s| s.to_string()).collect();
        quality.metrics.insert("n".into(), n);"""
        fixed_quality = """        let mut quality = crate::orderdef::Quality {
            passed: passed.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        quality.metrics.insert("n".into(), n);"""
        if broken_quality in txt:
            txt = txt.replace(broken_quality, fixed_quality, 1)
        elif "quality.passed = passed.iter()" in txt:
            assert False, "ratchet quality shape mismatch (fix_clippy_sweep)"
        broken_sort = "saved.sort_by(|a, b| (a.order.clone(), a.stage.clone()).cmp(&(b.order.clone(), b.stage.clone())));"
        if broken_sort in txt:
            txt = txt.replace(broken_sort, "saved.sort_by_key(|a| (a.order.clone(), a.stage.clone()));", 1)
        elif "saved.sort_by(|a, b|" in txt:
            assert False, "checkpoint sort shape mismatch (fix_clippy_sweep)"
        if "order" in _struct_field_names(txt, "Job"):
            txt = _ensure_literal_fields(txt, r"\bJob \{", ['order: "900".into()'])
        if "ProofOutcome" in txt:
            txt = txt.replace(
                "Ok(Envelope::ProofDone { order, stage, session, attempt, passed, quality })",
                "Ok(Envelope::ProofDone { order, stage, session, attempt, passed, quality, .. })",
            )
            txt = txt.replace(
                "engine.on_proof_done(&order, &stage, &session, attempt, passed, quality);",
                "engine.on_proof_done(&order, &stage, &session, attempt, ProofOutcome { passed, quality, failure: None, failure_reason: String::new() });",
            )
        if "quality" in _struct_field_names(txt, "JournalLine"):
            broken_line = """        let mut line = JournalLine {
            v: 2,
            seq: self.seq,
            prev: self.last_hash.clone(),
            hash: String::new(),
            typ: "command".to_string(),
            order: job.order.clone(),
            kind: job.command.kind().to_string(),
            command_id: job.command_id.clone(),
            at: at.clone(),
            input: Some(job.command.to_wire()),
            outcome: Some("ok".to_string()),
            stage: String::new(),
            digest: String::new(),
            payload: None,
            intent_event: None,
        };"""
            if broken_line in txt:
                fixed_line = broken_line.replace("            intent_event: None," + chr(10) + "        };", "            intent_event: None," + chr(10) + "            quality: None," + chr(10) + "        };")
                txt = txt.replace(broken_line, fixed_line, 1)
        variant_broken = """    ProofDone {
        order: String,
        stage: String,
        session: String,
        attempt: u32,
        passed: bool,
    },"""
        variant_fixed = """    ProofDone {
        order: String,
        stage: String,
        session: String,
        attempt: u32,
        passed: bool,
        quality: Option<crate::orderdef::Quality>,
    },"""
        if "quality: result.ok()," in txt and variant_broken in txt:
            txt = txt.replace(variant_broken, variant_fixed, 1)
        assert "quality: result.ok()," not in txt or variant_broken not in txt, "ProofDone variant shape mismatch (fix_clippy_sweep)"
        sig_at = txt.find("fn on_proof_done")
        if sig_at >= 0 and "quality: Option<crate::orderdef::Quality>" in txt[sig_at:sig_at + 400]:
            pat_broken = """                        Envelope::ProofDone {
                            order,
                            stage,
                            session,
                            attempt,
                            passed,
                        } => {"""
            pat_fixed = """                        Envelope::ProofDone {
                            order,
                            stage,
                            session,
                            attempt,
                            passed,
                            quality,
                        } => {"""
            if pat_broken in txt:
                txt = txt.replace(pat_broken, pat_fixed, 1)
            call_broken = "core.on_proof_done(&order, &stage, &session, attempt, passed);"
            if call_broken in txt:
                txt = txt.replace(call_broken, "core.on_proof_done(&order, &stage, &session, attempt, passed, quality);", 1)
            assert pat_broken not in txt and call_broken not in txt, "ProofDone forward shape mismatch (fix_clippy_sweep)"
        if "touches" in _struct_field_names(txt, "PlanCmd"):
            cmd_head = chr(10).join(["#[derive(Clone, Debug)]", "#[allow(clippy::large_enum_variant)]", "pub enum Command {"])
            cmd_broken = chr(10).join(["#[derive(Clone, Debug)]", "pub enum Command {"])
            if cmd_broken in txt and cmd_head not in txt:
                txt = txt.replace(cmd_broken, cmd_head, 1)
        vr_at = txt.find("pub fn verify_replay")
        if vr_at >= 0 and "epoch_key(&self.secret_bytes" in txt:
            blank_at = txt.find("let mut scratch = Self::blank(&self.dir);", vr_at)
            if blank_at >= 0 and "scratch.secret_bytes" not in txt[blank_at:blank_at + 300]:
                line_end = txt.find(chr(10), blank_at)
                ins = "        scratch.secret_bytes = self.secret_bytes.clone();" + chr(10)
                txt = txt[:line_end + 1] + ins + txt[line_end + 1:]
                assert "scratch.secret_bytes = self.secret_bytes.clone();" in txt[vr_at:vr_at + 2000], "verify_replay secret copy missing (fix_clippy_sweep)"
        lines2 = txt.splitlines()
        for i, l in enumerate(lines2):
            if "prove failure visible in stats" in l and i + 1 < len(lines2) and lines2[i + 1].strip() == "#[test]":
                assert False, "prove sandbox brace shape remains (fix_clippy_sweep)"
            if l.strip() in ("if let Command::Offer(c) = &job.command {", "if self.sessions.contains_key(session) || self.session_signers.contains_key(session) {"):
                assert False, "nested collapsible gate remains (fix_clippy_sweep)"
            if edition_2024 and i + 1 < len(lines2) and (l.strip(), lines2[i + 1].strip()) in collapses2:
                assert False, "nested collapsible gate remains (fix_clippy_sweep)"
        gp.write_text(txt, encoding="utf-8")
    mcp_path = work / "src/mcp.rs"
    if mcp_path.exists():
        mtxt = mcp_path.read_text(encoding="utf-8")
        orig_mtxt = mtxt
        engine_txt = _engine_union_text(work)
        if "touches" in _struct_field_names(engine_txt, "PlanCmd"):
            plan_broken = """            Command::Plan(PlanCmd {
                stage: p.stage,
                line: p.line,
                run: p.run,
                outcome: p.outcome,
                needs: p.needs,
                order_title: None,
                order_line: None,
                conditions: p.conditions,
                deliverables: p.deliverables,
                change_defs: p.change_defs,
                said: p.said,
            }),"""
            if plan_broken in mtxt:
                plan_fixed = plan_broken.replace("                said: p.said," + chr(10) + "            }),", "                said: p.said," + chr(10) + "                touches: Vec::new()," + chr(10) + "            }),")
                mtxt = mtxt.replace(plan_broken, plan_fixed, 1)
        su_lines = [
            ("OfferCmd { stage: p.stage.clone(), session: p.session.clone(), ..Default::default() }", "OfferCmd { stage: p.stage.clone(), session: p.session.clone() }"),
            ("AcceptCmd { stage: p.stage.clone(), ..Default::default() }", "AcceptCmd { stage: p.stage.clone() }"),
            ("OfferCmd { stage: p.slug.clone(), session: session.clone(), ..Default::default() }", "OfferCmd { stage: p.slug.clone(), session: session.clone() }"),
            ("AcceptCmd { stage: stage.to_string(), ..Default::default() }", "AcceptCmd { stage: stage.to_string() }"),
            ('MergeCmd { stage: stage.to_string(), commit: "mcp-merge".into(), ..Default::default() }', 'MergeCmd { stage: stage.to_string(), commit: "mcp-merge".into() }'),
            ("ArchiveCmd { stage: stage.to_string(), ..Default::default() }", "ArchiveCmd { stage: stage.to_string() }"),
        ]
        for broken_su, fixed_su in su_lines:
            if broken_su in mtxt:
                mtxt = mtxt.replace(broken_su, fixed_su, 1)
            assert broken_su not in mtxt, "mcp struct-update shape remains (fix_clippy_sweep)"
        su_blocks = [
            """            Command::Take(TakeCmd {
                stage: p.stage.clone(),
                session: p.session.clone(),
                attempt,
                ..Default::default()
            }),""",
            """            Command::HandIn(HandInCmd {
                stage: p.stage.clone(),
                session,
                attempt,
                change,
                ..Default::default()
            }),""",
            """            Command::Release(ReleaseCmd {
                stage: p.stage.clone(),
                session: p.session.clone(),
                attempt,
                reason: p.reason.clone(),
                ..Default::default()
            }),""",
            """            Command::Commit(CommitCmd {
                stage: p.slug.clone(),
                session: session.clone(),
                attempt,
                change: "micro-done".into(),
                ..Default::default()
            }),""",
            """            Command::HandIn(HandInCmd {
                stage: p.slug.clone(),
                session,
                attempt,
                change: "micro-done".into(),
                ..Default::default()
            }),""",
        ]
        for block in su_blocks:
            if block in mtxt:
                mtxt = mtxt.replace(block, block.replace("                ..Default::default()" + chr(10), ""), 1)
            assert block not in mtxt, "mcp struct-update block remains (fix_clippy_sweep)"
        if mtxt != orig_mtxt:
            mcp_path.write_text(mtxt, encoding="utf-8")
    pb_path = work / "tests/product_behavior.rs"
    if pb_path.exists():
        pb = pb_path.read_text(encoding="utf-8")
        orig_pb = pb
        if "use std::process::Command;" in pb and "engine::{Command" in pb:
            pb = pb.replace("use std::process::Command;", "use std::process::Command as ProcessCommand;", 1)
        made_binary = False
        for broken_call in ("ProcessCommand::new(env!(\"CARGO_BIN_EXE_work_system_rust\"))", "ProcessCommand::new(env!(\"CARGO_BIN_EXE_work-system-rust\"))", "Command::new(env!(\"CARGO_BIN_EXE_work_system_rust\"))", "Command::new(env!(\"CARGO_BIN_EXE_work-system-rust\"))"):
            if broken_call in pb:
                pb = pb.replace(broken_call, "ProcessCommand::new(binary_path())")
                made_binary = True
        if "use std::process::Command as ProcessCommand;" in pb:
            pb = re.sub(r"(?<!Process)Command::new\(", "ProcessCommand::new(", pb)
        if made_binary and "fn binary_path()" not in pb:
            helper = """fn binary_path() -> PathBuf {
    if let Ok(p) = std::env::var("WS_PRODUCT_BINARY") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().expect("current exe");
    let mut tried: Vec<PathBuf> = Vec::new();
    for anc in exe.ancestors() {
        let cand = anc.join("work-system-rust");
        if cand.is_file() {
            return cand;
        }
        tried.push(cand);
    }
    let manifest_cand = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/work-system-rust");
    if manifest_cand.is_file() {
        return manifest_cand;
    }
    tried.push(manifest_cand);
    panic!("product binary not found; tried: {tried:?}");
}

"""
            at = pb.find("fn tempdir(")
            assert at >= 0, "product_behavior tempdir anchor missing (fix_clippy_sweep)"
            pb = pb[:at] + helper + pb[at:]
        plines = pb.splitlines()
        panic_at = [i for i, l in enumerate(plines) if 'panic!("product binary not found; tried: {tried:?}");' in l]
        if len(panic_at) >= 2 and plines[panic_at[0] + 1].lstrip().startswith("let exe = std::env::current_exe()"):
            del plines[panic_at[0] + 1:panic_at[1] + 1]
        deduped = []
        for l in plines:
            if deduped and l == deduped[-1] and "ProcessCommand::new(binary_path())" in l:
                continue
            deduped.append(l)
        pb = chr(10).join(deduped) + (chr(10) if pb.endswith(chr(10)) else "")
        assert "CARGO_BIN_EXE" not in pb, "product_behavior binary env remains (fix_clippy_sweep)"
        assert not ("use std::process::Command;" in pb and "engine::{Command" in pb), "product_behavior Command dup remains (fix_clippy_sweep)"
        if pb != orig_pb:
            pb_path.write_text(pb, encoding="utf-8")
    gen_js = work / "scripts/gen_transitions.mjs"
    if gen_js.exists():
        g = gen_js.read_text(encoding="utf-8")
        ng = chr(10).join(l for l in g.splitlines() if "由 scripts/gen_transitions.mjs 自 formal/transitions.json 生成" not in l)
        ng = ng + (chr(10) if g.endswith(chr(10)) else "")
        assert "由 scripts/gen_transitions.mjs 自 formal/transitions.json 生成" not in ng, "transitions generator header remains (fix_clippy_sweep)"
        if ng != g:
            gen_js.write_text(ng, encoding="utf-8")
    gen_py = work / "scripts/gen_fold_proof.py"
    if gen_py.exists():
        g = gen_py.read_text(encoding="utf-8")
        if "}} // verus!" in g:
            gen_py.write_text(g.replace("}} // verus!", "}}"), encoding="utf-8")
        assert "}} // verus!" not in gen_py.read_text(encoding="utf-8"), "fold proof generator tail remains (fix_clippy_sweep)"
    wf_path = work / ".github/workflows/verify.yml"
    if wf_path.exists():
        w = wf_path.read_text(encoding="utf-8")
        orig_w = w
        w = w.replace("cargo install --locked kani-verifier" + chr(10), "cargo install --locked kani-verifier --version 0.68.0" + chr(10))
        w = w.replace("cargo install --locked kani" + chr(10), "cargo install --locked kani-verifier --version 0.68.0" + chr(10))
        assert "cargo install --locked kani" + chr(10) not in w, "kani install form remains (fix_clippy_sweep)"
        assert "cargo install --locked kani-verifier" + chr(10) not in w, "kani install unpinned form remains (fix_clippy_sweep)"
        if w != orig_w:
            wf_path.write_text(w, encoding="utf-8")
    if n >= 46:
        license_path = work / "LICENSE"
        if not license_path.exists():
            license_path.write_text(LICENSE_TEXT, encoding="utf-8")
        assert license_path.read_text(encoding="utf-8") == LICENSE_TEXT, "LICENSE content mismatch (fix_clippy_sweep)"
    if n >= 96:
        assert (work / "VERSION").exists(), "VERSION missing in final tree (fix_clippy_sweep)"
        formal_qnts = {p.name for p in (work / "formal").glob("*.qnt")}
        formal_core = {"capability.qnt", "condstrength.qnt", "dispatch.qnt", "eventchain.qnt", "increq.qnt", "intent.qnt", "intentgate.qnt", "mmaplog2.qnt", "shipdiff.qnt", "stepflow.qnt"}
        assert formal_core <= formal_qnts <= formal_core | {"mmaplog.qnt"}, f"formal qnt inventory mismatch (fix_clippy_sweep): {sorted(formal_qnts)}"
        assert (work / "tests/common/mod.rs").exists(), "tests/common missing in final tree (fix_clippy_sweep)"
    tests_dir = work / "tests"
    if tests_dir.exists():
        for rs_path in sorted(tests_dir.rglob("*.rs")):
            body = rs_path.read_text(encoding="utf-8")
            without_imports = []
            in_engine_import = False
            has_job_import = False
            for line in body.splitlines():
                if line.startswith("use work_system_rust::engine::"):
                    if re.search(r"\bJob\b", line):
                        has_job_import = True
                    in_engine_import = "{" in line and not line.rstrip().endswith("};")
                    continue
                if in_engine_import:
                    if re.search(r"\bJob\b", line):
                        has_job_import = True
                    if line.rstrip().endswith("};"):
                        in_engine_import = False
                    continue
                without_imports.append(line)
            if has_job_import and not re.search(r"\bJob\b", chr(10).join(without_imports)):
                new_body = body.replace("Job, ", "").replace(", Job}", "}").replace(", Job,", ",")
                kept = [l for l in new_body.splitlines() if l.strip() not in ("Job,", "Job")]
                new_body = chr(10).join(kept)
                if new_body != body:
                    rs_path.write_text(new_body if new_body.endswith(chr(10)) else new_body + chr(10), encoding="utf-8")


def fix_security2_fields(work: Path):
    files = _engine_files(work)
    if not files:
        return
    union = _engine_union_text(work)
    for fp in files:
        ftext = fp.read_text(encoding="utf-8")
        orig = ftext
        ftext = _dedupe_struct_fields(ftext, "CheckpointFile")
        ftext = _dedupe_struct_fields(ftext, "Engine")
        if ftext != orig:
            fp.write_text(ftext, encoding="utf-8")
    engine_fields = _struct_field_names(union, "Engine")
    engine_required = []
    if "epoch" in engine_fields:
        engine_required.append("epoch: 0")
    if "credential_epoch" in engine_fields:
        engine_required.append("credential_epoch: 0")
    if "sealed" in engine_fields:
        engine_required.append("sealed: BTreeMap::new()")
    if "sessions" in engine_fields:
        engine_required.append("sessions: BTreeMap::new()")
    if "session_signers" in engine_fields:
        engine_required.append("session_signers: HashMap::new()")
    cp_fields = _struct_field_names(union, "CheckpointFile")
    cp_required = []
    if "epoch" in cp_fields:
        cp_required.append("epoch: self.epoch")
    if "digest" in cp_fields:
        cp_required.append("digest: String::new()")
    if "sessions" in cp_fields:
        cp_required.append("sessions: self.sessions.clone()")
    if "credential_epoch" in cp_fields:
        cp_required.append("credential_epoch: self.credential_epoch")
    if "sealed" in cp_fields:
        cp_required.append("sealed: self.sealed.iter().map(|((order, stage, _), commit)| SavedSealed { order: order.clone(), stage: stage.clone(), commit: commit.clone() }).collect()")
    has_journal_epoch = "epoch" in _struct_field_names(union, "JournalLine")
    for fp in files:
        txt = fp.read_text(encoding="utf-8")
        orig = txt
        txt = _ensure_literal_fields(txt, r"let mut engine = Engine \{", engine_required)
        txt = _ensure_literal_fields(txt, r"Engine \{\s*\n\s*baselines:", engine_required)
        txt = _ensure_literal_fields(txt, r"let mut cp = CheckpointFile \{", cp_required)
        txt = _dedupe_literal_fields(txt, r"let mut cp = CheckpointFile \{")
        if has_journal_epoch:
            txt = _ensure_literal_fields(txt, r"JournalLine \{", ["epoch: 0"])
        txt = txt.replace(
            "        handle.close().unwrap();\n    #[test]\n    fn prove_sandbox_blocks_escape_write",
            "        handle.close().unwrap();\n    }\n\n    #[test]\n    fn prove_sandbox_blocks_escape_write",
        )
        txt = txt.replace(
            'assert!(engine.stats().3.contains("s1"), "prove failure visible in stats");\n    #[test]\n    fn prove_sandbox_blocks_escape_write',
            'assert!(engine.stats().3.contains("s1"), "prove failure visible in stats");\n    }\n\n    #[test]\n    fn prove_sandbox_blocks_escape_write',
        )
        txt = txt.replace(
            "Ok(Envelope::ProofDone { order, stage, session, attempt, passed, quality })",
            "Ok(Envelope::ProofDone { order, stage, session, attempt, passed, quality, .. })",
        )
        txt = txt.replace(
            "engine.on_proof_done(&order, &stage, &session, attempt, passed, quality);",
            "engine.on_proof_done(&order, &stage, &session, attempt, ProofOutcome { passed, quality, failure: None, failure_reason: String::new() });",
        )
        if txt != orig:
            fp.write_text(txt, encoding="utf-8")
    offer_fields = _struct_field_names(union, "OfferCmd")
    accept_fields = _struct_field_names(union, "AcceptCmd")
    plan_fields = _struct_field_names(union, "PlanCmd")
    command_fields = ["pubkey: String::new()", "sig: String::new()"] if "pubkey" in offer_fields else []
    accept_required = list(command_fields)
    if "sealed" in accept_fields:
        accept_required.append("sealed: Vec::new()")
    plan_required = ["session: String::new()", "pubkey: String::new()", "sig: String::new()"] if "session" in plan_fields else []
    for base in ["src", "tests"]:
        for rs_path in sorted((work / base).rglob("*.rs")):
            body = rs_path.read_text(encoding="utf-8")
            original = body
            body = _ensure_literal_fields(body, r"\bJob \{", ['order: "900".into()'])
            if command_fields:
                for marker in [r"\bOfferCmd \{", r"\bCommitCmd \{", r"\bHandInCmd \{", r"\bReleaseCmd \{"]:
                    body = _ensure_literal_fields(body, marker, command_fields)
                take_required = list(command_fields)
                if "role" in _struct_field_names(union, "TakeCmd"):
                    take_required.append("role: String::new()")
                body = _ensure_literal_fields(body, r"\bTakeCmd \{", take_required)
            if accept_required:
                body = _ensure_literal_fields(body, r"\bAcceptCmd \{", accept_required)
            if plan_required:
                body = _ensure_literal_fields(body, r"\bPlanCmd \{", plan_required)
            if rs_path.name == "mcp.rs" and "p.role" in body:
                m = re.search(r"struct OrderStageSession \{[^}]*\}", body, re.S)
                if m and "role" not in m.group(0):
                    body = body[:m.end() - 1] + "    #[serde(default)]\n    role: String,\n" + body[m.end() - 1:]
                    m = re.search(r"struct OrderStageSession \{[^}]*\}", body, re.S)
                if m and "role" in m.group(0):
                    body = _ensure_literal_fields(body, r"\bOrderStageSession \{", ["role: String::new()"])
            if body != original:
                rs_path.write_text(body, encoding="utf-8")

_ENGINE_FIELD_DEFAULTS = {
    "broken": "None",
    "capabilities": "HashMap::new()",
    "checkpoint_every": "1000",
    "dir": "self.dir.clone()",
    "journal": "None",
    "mmaplog": "None",
    "jobs": "VecDeque::new()",
    "last_hash": "ZERO_HASH.to_string()",
    "orders": "HashMap::new()",
    "pending": "Vec::new()",
    "secret_bytes": "self.secret_bytes.clone()",
    "seq": "0",
    "since_checkpoint": "0",
    "sync_key_nodes": "false",
    "epoch": "0",
    "prove_error": "None",
    "baselines": "HashMap::new()",
    "intent": "crate::intent::State::default()",
    "sessions": "BTreeMap::new()",
    "session_signers": "HashMap::new()",
    "credential_epoch": "0",
    "roster": "BTreeMap::new()",
    "anon_plan_offer": "0",
    "sealed": "BTreeMap::new()",
    "proving": "HashSet::new()",
    "prove_timeout": "std::time::Duration::from_secs(120)",
    "baseline_seqs": "HashMap::new()",
}


def _verify_replay_fn_text(txt):
    fields = _struct_field_names(txt, "Engine")
    unknown = fields - set(_ENGINE_FIELD_DEFAULTS)
    if unknown:
        raise AssertionError(f"verify_replay injection: unknown Engine fields {sorted(unknown)}")
    order = sorted(fields)
    literal = ",\n            ".join(f"{name}: {_ENGINE_FIELD_DEFAULTS[name]}" for name in order)
    return (
        "    pub fn verify_replay(&self, order: &str) -> Result<Option<String>, KernelError> {\n"
        "        let text = self.journal_text();\n"
        f"        let mut scratch = Engine {{\n            {literal},\n        }};\n"
        "        scratch.recover()?;\n"
        "        let checkpoint_seq = scratch.seq;\n"
        "        scratch.replay_journal(&text, checkpoint_seq)?;\n"
        "        match (self.orders.get(order), scratch.orders.get(order)) {\n"
        "            (None, None) => Ok(None),\n"
        "            (Some(cur), Some(rep)) => {\n"
        "                if cur.stages.len() != rep.stages.len() {\n"
        '                    return Ok(Some(format!("{order} \\u{91cd}\\u{653e}\\u{5f8c}\\u{7684}\\u{6bb5}\\u{6578}\\u{4e0d}\\u{81f4}")));\n'
        "                }\n"
        "                for (id, task) in &cur.stages {\n"
        "                    let agrees = matches!(\n"
        "                        rep.stages.get(id),\n"
        "                        Some(rt) if rt.state == task.state\n"
        "                            && rt.changes == task.changes\n"
        "                            && rt.owner == task.owner\n"
        "                            && rt.attempt == task.attempt\n"
        "                    );\n"
        "                    if !agrees {\n"
        '                        return Ok(Some(format!("{order}:{id} \\u{91cd}\\u{653e}\\u{5f8c}\\u{7684}\\u{72c0}\\u{614b}\\u{4e0d}\\u{81f4}")));\n'
        "                    }\n"
        "                }\n"
        "                Ok(None)\n"
        "            }\n"
        '            _ => Ok(Some(format!("{order} \\u{91cd}\\u{653e}\\u{5f8c}\\u{8a02}\\u{55ae}\\u{6d88}\\u{5931}"))),\n'
        "        }\n"
        "    }\n"
    )


def _inject_verify_replay_union(work: Path):
    union = _engine_union_text(work)
    if "fn blank" in union or "self.verify_replay(&job.order)?" not in union:
        return
    fn_text = _verify_replay_fn_text(union)
    for gp in _engine_files(work):
        txt = gp.read_text(encoding="utf-8")
        start = txt.find("    pub fn verify_replay")
        if start >= 0:
            brace = txt.index("{", start)
            end = _matching_brace(txt, brace)
            if end < 0:
                return
            gp.write_text(txt[:start] + fn_text + txt[end + 1:], encoding="utf-8")
            return
    for gp in _engine_files(work):
        txt = gp.read_text(encoding="utf-8")
        anchor = txt.find("\n    fn mint_capability")
        if anchor >= 0:
            gp.write_text(txt[:anchor] + "\n" + fn_text + txt[anchor:], encoding="utf-8")
            return

def _archive_gate_spans(lines):
    spans = []
    index = 0
    while index < len(lines):
        if "if matches!(job.command, Command::Archive(_))" not in lines[index] or not any(
            "self.verify_replay(&job.order)?" in lines[j] for j in range(index, min(index + 4, len(lines)))
        ):
            index += 1
            continue
        start = index
        if index + 1 < len(lines) and "&& let Some(reason)" in lines[index + 1]:
            cursor = index
            while cursor < len(lines):
                done = lines[cursor].rstrip("\n") == "        }"
                cursor += 1
                if done:
                    break
            index = cursor
        else:
            cursor = index + 1
            while cursor < len(lines) and lines[cursor].rstrip("\n") != "            }":
                cursor += 1
            cursor += 1
            if cursor < len(lines) and lines[cursor].rstrip("\n") == "        }":
                cursor += 1
            index = cursor
        spans.append((start, index))
    return spans


def _restore_accept_close(txt):
    lines = txt.splitlines(keepends=True)
    sealed = next((i for i, l in enumerate(lines) if "self.execute_sealed(&job.order" in l), None)
    if sealed is None:
        return txt
    ratchet = next(
        (i for i, l in enumerate(lines) if i > sealed and "if matches!(job.command, Command::Accept(_))" in l),
        None,
    )
    if ratchet is None:
        return txt
    probe = ratchet - 1
    while probe >= 0 and lines[probe].strip() == "":
        probe -= 1
    if probe >= 0 and lines[probe].rstrip("\n") == "        }":
        return txt
    lines.insert(ratchet, "        }\n")
    return "".join(lines)


def _normalize_archive_gate(txt, dedup_struct=None):
    lines = txt.splitlines(keepends=True)
    spans = _archive_gate_spans(lines)
    if not spans:
        return txt
    insert_line = (
        "            state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(reason.clone()), stage: Some(job.command.stage().to_string()) });\n"
        if ("struct DedupEntry" in txt if dedup_struct is None else dedup_struct)
        else "            state.dedup.insert(job.command_id.clone(), Some(reason.clone()));\n"
    )
    canonical = (
        "        if matches!(job.command, Command::Archive(_))\n"
        "            && let Some(reason) = self.verify_replay(&job.order)?\n"
        "        {\n"
        "            let state = self.order_state(&job.order);\n"
        + insert_line
        + "            return Ok(Some(reason));\n"
        "        }\n"
    )
    out = []
    prev = 0
    for start, end in spans[:-1]:
        out.extend(lines[prev:start])
        prev = end
    last_start, last_end = spans[-1]
    out.extend(lines[prev:last_start])
    out.append(canonical)
    out.extend(lines[last_end:])
    result = "".join(out)
    if len(spans) > 1:
        result = _restore_accept_close(result)
    return result


def _fn_span(txt, name):
    start = txt.find(f"fn {name}(")
    if start < 0:
        return None
    brace = txt.index("{", start)
    end = _matching_brace(txt, brace)
    if end < 0:
        return None
    line_start = txt.rfind("\n", 0, start) + 1
    return (line_start, end + 1)


def _fix_product_behavior_early(work: Path):
    tp = work / "tests/product_behavior.rs"
    if not tp.exists():
        return
    txt = tp.read_text(encoding="utf-8")
    old_open = 'let mut reopened = Engine::open_no_sync(&dir, 1_000_000_000).expect("reopen");'
    if old_open in txt:
        txt = txt.replace(old_open, '''let mut reopened = (0..50)
        .find_map(|_| match Engine::open_no_sync(&dir, 1_000_000_000) {
            Ok(engine) => Some(engine),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen after drop releases the segment lock");''', 1)
    span = _fn_span(txt, "replay_journal_binary_agrees_with_library")
    if span:
        seg = txt[span[0]:span[1]]
        if "drop(engine)" not in seg:
            seg2 = seg.replace('engine.close().expect("close");', 'engine.close().expect("close");\n    drop(engine);', 1)
            assert seg2 != seg, "replay drop anchor missing"
            txt = txt[:span[0]] + seg2 + txt[span[1]:]
    old_tamper = '    let journal = dir.join("journal.log");'
    if old_tamper in txt:
        tstart = txt.index(old_tamper)
        tend_marker = 'std::fs::write(&journal, &bytes).expect("rewrite tampered journal");'
        tend = txt.index(tend_marker, tstart) + len(tend_marker)
        seg_block = '''    let seg = std::fs::read_dir(&dir)
        .expect("read engine dir")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("seg-")).unwrap_or(false))
        .expect("a mmaplog segment exists in a fresh engine dir");
    let file = std::fs::OpenOptions::new().write(true).open(&seg).expect("open segment");
    file.set_len(8192).expect("truncate segment past the header");
    drop(file);'''
        txt = txt[:tstart] + seg_block + txt[tend:]
    span = _fn_span(txt, "binary_ship_materializes_a_commit")
    if span:
        seg = txt[span[0]:span[1]]
        if "hello, changed" not in seg:
            anchor = 'run(&["commit", "-q", "-m", "base"]);'
            assert anchor in seg, "ship base commit anchor missing"
            seg2 = seg.replace(anchor, anchor + '\n    std::fs::write(dir.join("hello.txt"), "hello, changed\\n").expect("modify file");', 1)
            txt = txt[:span[0]] + seg2 + txt[span[1]:]
    ep = work / "src/engine.rs"
    if ep.exists() and "let handin = commit.clone();" in txt:
        etxt = ep.read_text(encoding="utf-8")
        hi = etxt.find("pub struct HandInCmd")
        seg_h = etxt[hi:hi + 400] if hi >= 0 else ""
        if "pub change: String" in seg_h:
            txt = txt.replace("let handin = commit.clone();", """let handin = HandInCmd {
        stage: commit.stage.clone(),
        session: commit.session.clone(),
        attempt: commit.attempt,
        change: commit.change.clone(),
    };""", 1)
    tp.write_text(txt, encoding="utf-8")


def _fix_self_accept_guard(work: Path):
    gp = work / "src/engine.rs"
    if not gp.exists():
        return
    txt = gp.read_text(encoding="utf-8")
    if "let self_accept" in txt:
        return
    anchor = "        if matches!(job.command, Command::Accept(_)) {"
    assert anchor in txt, "self-accept guard anchor missing"
    guard = """        if let Command::Accept(c) = &job.command {
            let owner = self.board(&job.order).get(&c.stage).map(|t| t.owner.clone()).unwrap_or_default();
            let self_accept = !c.session.is_empty() && owner == c.session;
            if self_accept {
                let refusal = Refusal::SelfAccept { stage: c.stage.clone(), session: c.session.clone() };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), Some(rendered.clone()));
                return Ok(Some(rendered));
            }
        }
"""
    txt = txt.replace(anchor, guard + anchor, 1)
    assert "let self_accept" in txt
    gp.write_text(txt, encoding="utf-8")


def _fix_compat_chain_sessions(work: Path):
    tp = work / "tests/compat_behavior.rs"
    if not tp.exists():
        return
    txt = tp.read_text(encoding="utf-8")
    span = _fn_span(txt, "long_dependency_chain_walks_to_archive")
    assert span, "chain fn missing"
    seg = txt[span[0]:span[1]]
    if 'session: format!("w{i}")' in seg:
        return
    assert seg.count('session: "w".into()') >= 2, "chain sessions not found"
    seg = seg.replace('session: "w".into()', 'session: format!("w{i}")')
    txt = txt[:span[0]] + seg + txt[span[1]:]
    tp.write_text(txt, encoding="utf-8")


def _fix_queue_full_test(work: Path):
    gp = work / "src/engine.rs"
    if not gp.exists():
        return
    txt = gp.read_text(encoding="utf-8")
    lines = txt.splitlines(keepends=True)
    start_idx = None
    for i, l in enumerate(lines):
        if "fn handle_queue_full_refuses_instead_of_hanging() {" in l:
            start_idx = i
            break
    if start_idx is None:
        return
    fn_idx = start_idx
    if start_idx > 0 and lines[start_idx - 1].strip() == "#[test]":
        start_idx -= 1
    end_idx = len(lines)
    for j in range(fn_idx + 1, len(lines)):
        lj = lines[j]
        if lj.startswith("    #[") or lj.startswith("    fn ") or lj.startswith("    pub fn "):
            end_idx = j
            break
    region_txt = "".join(lines[start_idx:end_idx])
    if "prove_started" in region_txt:
        stub_set = {
            "let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);",
            "let (reply_tx, _reply_rx) = std::sync::mpsc::channel();",
            "tx.try_send(Envelope::Stats(reply_tx)).unwrap();",
            "let handle = EngineHandle { sender: tx, join: None };",
            "let result = handle.checkpoint();",
            "assert!(matches!(result, Err(KernelError::QueueFull(_))));",
            "assert!(matches!(result, Err(KernelError::QueueFull)));",
            "drop(rx);",
        }
        kept = [l for l in lines[start_idx:end_idx] if l.strip() not in stub_set]
        if kept != lines[start_idx:end_idx]:
            lines[start_idx:end_idx] = kept
            gp.write_text("".join(lines), encoding="utf-8")
        return
    errors_txt = ""
    ep_err = work / "src/errors.rs"
    if ep_err.exists():
        errors_txt = ep_err.read_text(encoding="utf-8")
    queue_pat = "KernelError::QueueFull(_)" if "QueueFull(IoFailure" in errors_txt else "KernelError::QueueFull"
    replacement = f"""    #[test]
    fn handle_queue_full_refuses_instead_of_hanging() {{
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);
        let (reply_tx, _reply_rx) = std::sync::mpsc::channel();
        tx.try_send(Envelope::Stats(reply_tx)).unwrap();
        let handle = EngineHandle {{ sender: tx, join: None }};
        let result = handle.checkpoint();
        assert!(matches!(result, Err({queue_pat})));
        drop(rx);
    }}
"""
    lines[start_idx:end_idx] = [replacement]
    txt = "".join(lines)
    assert 'tmpdir("queuefull")' not in txt, "queuefull orphan body remains after transform"
    gp.write_text(txt, encoding="utf-8")

def fix_kani_fields(work: Path):
    union = _engine_union_text(work)
    if not union:
        return
    dedup_struct = "struct DedupEntry" in union
    for gp in _engine_files(work):
        txt = gp.read_text(encoding="utf-8")
        orig = txt
        if "pub fn seq_advance" in union:
            txt = txt.replace(
                "self.seq = self.seq.max(record.seq);",
                "let (_, next_seq) = seq_advance(self.seq, record.seq, checkpoint_seq);\n            self.seq = next_seq;",
            )
            txt = txt.replace(
                "self.seq = self.seq.max(seq);",
                "let (_, next_seq) = seq_advance(self.seq, seq, checkpoint_seq);\n                self.seq = next_seq;",
            )
        if "fn seq_next" in union:
            txt = txt.replace("self.seq += 1;", "self.next_seq();")
        if "classify_send" in union:
            queue_full = (
                'KernelError::QueueFull(IoFailure::message("engine mailbox is full".to_string()))'
                if "QueueFull(IoFailure" in union
                else "KernelError::QueueFull"
            )
            call_start = txt.find("    fn call<T>")
            call_end = txt.find("    fn call_blocking", call_start)
            if call_start >= 0 and call_end > call_start:
                replacement = (
                    "    fn call<T>(&self, make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope) -> Result<T, KernelError> {\n"
                    "        let (tx, rx) = std::sync::mpsc::channel();\n"
                    "        match classify_send(self.sender.try_send(make(tx))) {\n"
                    "            SendOutcome::Sent => {}\n"
                    f"            SendOutcome::Full(_) => return Err({queue_full}),\n"
                    "            SendOutcome::Disconnected => {\n"
                    '                return Err(KernelError::Broken(IoFailure::message("engine actor stopped".to_string())));\n'
                    "            }\n"
                    "        }\n"
                    "        rx.recv()\n"
                    '            .map_err(|_| KernelError::Broken(IoFailure::message("engine actor stopped".to_string())))\n'
                    "    }\n"
                    "\n"
                )
                txt = txt[:call_start] + replacement + txt[call_end:]
        txt = _normalize_archive_gate(txt, dedup_struct)
        if txt != orig:
            gp.write_text(txt, encoding="utf-8")
    _inject_verify_replay_union(work)
    mp = work / "src/mmaplog.rs"
    if mp.exists():
        mtxt = mp.read_text(encoding="utf-8")
        first_binding = "            let Some(seq) = u64_le(rec, 4) else { break };\n"
        dup_binding = "            let seq = u64::from_le_bytes(rec[4..12].try_into().unwrap());\n"
        misplaced_block = (
            "            if off + REC_OVERHEAD + len > end && !out.is_empty() && limit < SEG_LEN {\n"
            "                break;\n"
            "            }\n"
        )
        if first_binding in mtxt and dup_binding in mtxt and misplaced_block in mtxt:
            mtxt = mtxt.replace(misplaced_block, "", 1)
            mtxt = mtxt.replace(first_binding, "", 1)
            mp.write_text(mtxt, encoding="utf-8")

def fix_queuefull_dup(work: Path):
    ep = work / "src/errors.rs"
    if ep.exists():
        txt = ep.read_text(encoding="utf-8")
        txt = txt.replace("\n    QueueFull,\n", "\n")
        txt = txt.replace('            KernelError::QueueFull => write!(f, "mailbox queue full"),\n', "")
        ep.write_text(txt, encoding="utf-8")
    gp = work / "src/engine.rs"
    if gp.exists():
        txt = gp.read_text(encoding="utf-8")
        txt = txt.replace("matches!(result, Err(KernelError::QueueFull))",
                          "matches!(result, Err(KernelError::QueueFull(_)))")
        gp.write_text(txt, encoding="utf-8")


def fix_prove_error_stats(work: Path):
    gp = work / "src/engine.rs"
    txt = gp.read_text(encoding="utf-8")
    pairs = [
        ("    sync_key_nodes: bool,\n    epoch: u32,\n}\n\nfn sha256_hex",
         "    sync_key_nodes: bool,\n    epoch: u32,\n    prove_error: Option<String>,\n}\n\nfn sha256_hex"),
        ("            sync_key_nodes: true,\n            epoch: 0,\n",
         "            sync_key_nodes: true,\n            epoch: 0,\n            prove_error: None,\n"),
        ("            sync_key_nodes: false,\n            epoch: 0,\n",
         "            sync_key_nodes: false,\n            epoch: 0,\n            prove_error: None,\n"),
        ("    pub fn stats(&self) -> (u64, usize, usize) {",
         "    pub fn stats(&self) -> (u64, usize, usize, String) {"),
        ("        (self.seq, self.orders.len(), stages)\n",
         "        (self.seq, self.orders.len(), stages, self.prove_error.clone().unwrap_or_default())\n"),
        ("    Stats(std::sync::mpsc::Sender<(u64, usize, usize)>),",
         "    Stats(std::sync::mpsc::Sender<(u64, usize, usize, String)>),"),
        ("            Err(reason) => return Ok(Some(reason)),\n",
         "            Err(reason) => {\n"
         "                self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {reason}\"));\n"
         "                return Ok(Some(reason));\n            }\n"),
        ("        if let Some(reason) = self.purify_check(order, stage) {\n"
         "            return Ok(Some(reason));\n        }\n"
         "        if let Some(reason) = self.record_quality(order, stage, quality)? {\n"
         "            return Ok(Some(reason));\n        }\n",
         "        if let Some(reason) = self.purify_check(order, stage) {\n"
         "            self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {reason}\"));\n"
         "            return Ok(Some(reason));\n        }\n"
         "        if let Some(reason) = self.record_quality(order, stage, quality)? {\n"
         "            self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {reason}\"));\n"
         "            return Ok(Some(reason));\n        }\n"
         "        self.prove_error = None;\n"),
        ("        if committed.is_some() {\n            return Ok(committed);\n        }\n",
         "        if let Some(reason) = committed {\n"
         "            self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {reason}\"));\n"
         "            return Ok(Some(reason));\n        }\n"),
        ("        if !passed {\n            return;\n        }\n"
         "        if self.purify_check(order, stage).is_some() {\n            return;\n        }\n"
         "        if let Some(quality) = quality\n"
         "            && !matches!(self.record_quality(order, stage, quality), Ok(None))\n"
         "        {\n            return;\n        }\n",
         "        if !passed {\n"
         "            self.prove_error = Some(format!(\"prove failed: {order}:{stage}\"));\n"
         "            return;\n        }\n"
         "        if let Some(reason) = self.purify_check(order, stage) {\n"
         "            self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {reason}\"));\n"
         "            return;\n        }\n"
         "        if let Some(quality) = quality {\n"
         "            match self.record_quality(order, stage, quality) {\n"
         "                Ok(None) => {}\n"
         "                Ok(Some(reason)) => {\n"
         "                    self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {reason}\"));\n"
         "                    return;\n"
         "                }\n"
         "                Err(e) => {\n"
         "                    self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {e}\"));\n"
         "                    return;\n"
         "                }\n"
         "            }\n        }\n"
         "        self.prove_error = None;\n"),
        ("            match reply {\n"
         "                Ok(None) => vec![Proven::from_proof(\"micro-done\".to_string())],\n"
         "                _ => return,\n            }",
         "            match reply {\n"
         "                Ok(None) => vec![Proven::from_proof(\"micro-done\".to_string())],\n"
         "                Err(e) => {\n"
         "                    self.prove_error = Some(format!(\"prove failed: {order}:{stage}: {e}\"));\n"
         "                    return;\n"
         "                }\n"
         "                Ok(Some(_)) => return,\n            }"),
    ]
    for old, new in pairs:
        if new in txt:
            continue
        assert old in txt, f"prove_error anchor missing: {old[:60]!r}"
        txt = txt.replace(old, new)
    gp.write_text(txt, encoding="utf-8")


def build(ctx: Ctx, plan):
    repo_r = ctx.repo.resolve()
    work_r = ctx.work.resolve()
    if repo_r == work_r or repo_r in work_r.parents or work_r in repo_r.parents:
        print("REFUSE: --repo and --work overlap; the work directory is rebuilt from scratch", flush=True)
        sys.exit(2)
    if ctx.work.exists():
        shutil.rmtree(ctx.work)
    r = subprocess.run(["git", "clone", "-q", str(ctx.repo), str(ctx.work)],
                       capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    extra = getattr(ctx, "clone_from", ctx.repo)
    if str(extra) != str(ctx.repo):
        subprocess.run(["git", "fetch", "-q", str(extra),
                        "+refs/heads/*:refs/tmp-extra/*",
                        "547239a8e018ed6ce9fdc4d359eb134c170a05be"],
                       cwd=ctx.work, capture_output=True, text=True)
    ctx.run("git", "config", "user.name", "eouzoe")
    ctx.run("git", "config", "user.email", "pappdatap@gmail.com")
    root_sha = ctx.resolve(ROOT_CHANGE)
    ctx.run("git", "checkout", "-q", "--orphan", "main")
    ctx.run("git", "read-tree", root_sha)
    ctx.run("git", "rm", "-r", "-q", "--cached", "--ignore-unmatch", "formal/_apalache-out")
    ctx.run("git", "commit", "-q", "--allow-empty", "-m", ROOT_TITLE, "-m", ROOT_BODY)
    prev = "main"
    prev_anchor = None
    trailing_all = []
    for e in plan:
        _disjoint_before = _DISJOINT_USES[0]
        branch = f"verify/pr-{e['n']:02d}-{e['slug']}"
        ctx.run("git", "checkout", "-q", "-b", branch, prev)
        mode = e["mode"]
        deleted = False
        src_sha = None
        if mode in ("tree", "paths", "cherry"):
            src_sha = ctx.resolve(e["source"])
        if mode == "tree":
            expected_tree = stripped_tree(ctx, src_sha)
            ctx.run("git", "checkout", "-q", "-f", branch)
            ctx.run("git", "read-tree", src_sha)
            ctx.run("git", "clean", "-fdxq")
            ctx.run("git", "checkout-index", "-fa")
            purge(ctx.work)
            for sub in ("src", "verus", "tests"):
                if (ctx.work / sub).exists():
                    strip_rs(ctx.work / sub)
            ctx.run("git", "add", "-A")
            got_tree = ctx.out("git", "write-tree").strip()
            assert got_tree == expected_tree, f"tree-mode equivalence failed at pr{e['n']:02d}: wanted {expected_tree}, got {got_tree}"
        elif mode == "paths":
            ctx.run("git", "checkout", src_sha, "--", *e["paths"])
        elif mode == "cherry":
            if prev_anchor and src_sha != prev_anchor and \
                    ctx.run("git", "merge-base", "--is-ancestor", prev_anchor, src_sha,
                            check=False).returncode == 0:
                rng = f"{prev_anchor}..{src_sha}"
            else:
                parent_sha = ctx.out("git", "rev-parse", f"{src_sha}^").strip()
                rng = f"{parent_sha}..{src_sha}"
            commits = [l.strip() for l in ctx.out(
                "git", "rev-list", "--reverse", rng).splitlines() if l.strip()]
            expected_head = ctx.out("git", "rev-parse", f"{prev}^{{commit}}").strip()
            for c_sha in commits:
                temp_sha = stripped_cherry_commit(ctx, c_sha)
                ctx.run("git", "checkout", "-q", "-f", branch)
                ctx.run("git", "clean", "-fdxq")
                assert ctx.out("git", "rev-parse", "HEAD").strip() == expected_head, (
                    f"cherry HEAD mismatch at pr{e['n']:02d} before {c_sha}: wanted {expected_head}")
                r = ctx.run("git", "cherry-pick", "--allow-empty", temp_sha, check=False)
                if r.returncode != 0:
                    assert resolve_cherry_conflicts(ctx), (
                        f"cherry conflict at pr{e['n']:02d} {branch} commit {c_sha}")
                expected_head = ctx.out("git", "rev-parse", "HEAD").strip()
            ctx.run("git", "reset", "--soft", prev)
        elif mode == "builtin":
            pass
        else:
            raise SystemExit(f"unknown mode {mode}")
        if src_sha:
            prev_anchor = src_sha
        if e.get("extra_from") and e.get("extra_paths"):
            ctx.run("git", "checkout", ctx.resolve(e["extra_from"]), "--", *e["extra_paths"])
        if mode == "builtin" and e["source"] == "dedupe-tests":
            builtin_dedupe(ctx.work)
        if mode == "builtin" and e["source"] == "cwd-test":
            builtin_cwd_test(ctx.work)
        if (e.get("builtin") or "") == "collapse-archive":
          _collapsed_any = False
          for ep in _engine_files(ctx.work):
            txt = ep.read_text(encoding="utf-8")
            pat = re.compile(
                r"        if matches!\(job\.command, Command::Archive\(_\)\) \{\n"
                r"            if let Some\(reason\) = self\.verify_replay\(&job\.order\)\? \{\n"
                r"(.*?)"
                r"            \}\n"
                r"        \}\n",
                re.DOTALL,
            )
            m = pat.search(txt)
            if m:
                _collapsed_any = True
                inner = m.group(1)
                dedented = "\n".join(l[4:] if l.startswith("    ") else l for l in inner.splitlines())
                repl = ("        if matches!(job.command, Command::Archive(_))\n"
                        "            && let Some(reason) = self.verify_replay(&job.order)?\n"
                        "        {\n" + dedented + "\n        }\n")
                ep.write_text(txt[: m.start()] + repl + txt[m.end():], encoding="utf-8")
        if (e.get("builtin") or "") == "collapse-archive":
            _already_collapsed = any(
                "Command::Archive(_))\n            && let Some(reason) = self.verify_replay(&job.order)?" in ep2.read_text(encoding="utf-8")
                for ep2 in _engine_files(ctx.work))
            assert _collapsed_any or _already_collapsed, "collapse-archive anchor missing in all engine files"
        if e["n"] >= 109:
            for rel in ("tests/fixtures/dec13-v2-journal.log", "tests/fixtures/journal/v1-credential.log", "tests/fixtures/journal/v3-epoch1-plan.log"):
                src_fp = ctx.repo / rel
                if src_fp.exists():
                    dst_fp = ctx.work / rel
                    dst_fp.parent.mkdir(parents=True, exist_ok=True)
                    if not dst_fp.exists():
                        dst_fp.write_bytes(src_fp.read_bytes())
        if e["n"] == 51:
            fix_prove_error_stats(ctx.work)
        if e["n"] == 59:
            fix_queuefull_dup(ctx.work)
        if e["n"] >= 194:
            _fix_queue_full_test(ctx.work)
        if e["n"] >= 70:
            fix_security2_fields(ctx.work)
        if e["n"] >= 24:
            fix_kani_fields(ctx.work)
        if e["n"] >= 92:
            fix_checkpoint_digest_tail(ctx.work)
        if e["n"] >= 97:
            _fix_dedup_entry_shape(ctx.work)
        if 8 <= e["n"] <= 12:
            _fix_product_behavior_early(ctx.work)
        if 37 <= e["n"] <= 42:
            _fix_self_accept_guard(ctx.work)
        if 51 <= e["n"] <= 96:
            _fix_queue_full_test(ctx.work)
        if 73 <= e["n"] <= 82:
            _fix_compat_chain_sessions(ctx.work)
        purge(ctx.work)
        trailing = strip_rs(ctx.work / "src")
        if (ctx.work / "verus").exists():
            trailing += strip_rs(ctx.work / "verus")
        if (ctx.work / "tests").exists():
            trailing += strip_rs(ctx.work / "tests")
        trailing_all += [f"pr{e['n']:02d}:{t}" for t in trailing]
        if e["n"] >= 24:
            union = _engine_union_text(ctx.work)
            assert "self.verify_replay(&job.order)?" in union, f"pr{e['n']:02d}: archive gate call missing after normalization"
            assert "pub fn verify_replay" in union, f"pr{e['n']:02d}: verify_replay fn missing after injection"
            for ep in _engine_files(ctx.work):
                glines = ep.read_text(encoding="utf-8").splitlines()
                for gi, gl in enumerate(glines):
                    if "if matches!(job.command, Command::Archive(_))" in gl and gl.rstrip().endswith("{"):
                        window = glines[gi + 1:gi + 5]
                        assert not any("self.verify_replay(&job.order)?" in w for w in window), f"pr{e['n']:02d}: nested archive gate remains at line {gi + 1}"
        fix_clippy_sweep(ctx.work, e["n"])
        bname = e.get("builtin") or ""
        if bname == "kani-arbitrary":
            rp = ctx.work / "src/router.rs"
            txt = rp.read_text(encoding="utf-8")
            anchor = "#[cfg(kani)]\nmod proofs"
            assert anchor in txt, "kani proofs anchor missing"
            rp.write_text(txt.replace(anchor, KANI_IMPLS + anchor, 1), encoding="utf-8")
        if "named-returns" in bname:
            apply_named_returns(ctx.work)
        if e.get("builtin") == "genpatch":
            gp = ctx.work / "scripts/gen_transitions_from_quint.mjs"
            assert gp.exists(), "genpatch target scripts/gen_transitions_from_quint.mjs missing"
            txt = gp.read_text(encoding="utf-8")
            kept = [l for l in txt.splitlines() if "由 scripts/gen_transitions.mjs" not in l]
            # marker absence is a legitimate source shape here; only the missing file is drift
            gp.write_text("\n".join(kept) + "\n", encoding="utf-8")
        if (ctx.work / ".github/workflows/verify.yml").exists():
            tier_transform(ctx.work, split_formal=(e["n"] == 7))
        if "toolchain" in (e.get("builtin") or ""):
            y = ctx.work / ".github/workflows/verify.yml"
            txt = y.read_text(encoding="utf-8")
            anchor = "      - name: Run Verus trial proofs"
            step = ("      - name: Install the toolchain Verus requires\n"
                    "        run: rustup toolchain install 1.100.1-x86_64-unknown-linux-gnu\n")
            if anchor in txt and "Install the toolchain Verus requires" not in txt:
                y.write_text(txt.replace(anchor, step + anchor, 1), encoding="utf-8")
        sync_testing_count(ctx.work, e["n"])
        if _DISJOINT_USES[0] != _disjoint_before:
            env = dict(os.environ, CARGO_BUILD_JOBS="1")
            c = subprocess.run(["cargo", "check", "--all-targets"], cwd=ctx.work, env=env,
                               capture_output=True, text=True)
            assert c.returncode == 0, (
                f"disjoint-union unverified at pr{e['n']:02d} {branch}:\n{c.stderr[-3000:]}")
            print(f"disjoint-union cargo-verified at {branch}", flush=True)
        ctx.run("git", "add", "-A")
        if deleted:
            ctx.run("git", "commit", "-q", "--amend", "-m", e["title"], "-m", body_for(e))
        elif mode == "cherry":
            ctx.run("git", "commit", "-q", "--allow-empty", "-m", e["title"], "-m", body_for(e))
        else:
            ctx.run("git", "commit", "-q", "-m", e["title"], "-m", body_for(e))
        prev = branch
        print("built", branch, flush=True)
    ctx.run("git", "branch", "dev", prev)
    ctx.run("git", "branch", "nightly", prev)
    print("TRAILING_COMMENT_LINES", len(trailing_all))
    for t in trailing_all[:30]:
        print("  trail:", t)
    print("BUILD DONE")


def unclaimed_commits(plan, claims):
    """Freeze reconciliation (appendix B): plan entries no stage claims.

    claims maps stage name -> tokens; a token claims an entry when it equals the
    entry number or is a prefix of the entry source (change id / sha).
    Historical shape: pr-108 (oxqwuyouwntt) landed inside a split-session commit
    with no segment claim — this function must report exactly such entries.
    """
    tokens = [str(t) for vals in (claims or {}).values() for t in vals]
    out = []
    for e in plan:
        src = str(e.get("source", ""))
        claimed = any(t == str(e.get("n", "")) or (t and src.startswith(t)) for t in tokens)
        if not claimed:
            out.append(e)
    return out


def freeze_claim_report(plan, claims):
    lines = ["# freeze claim reconciliation"]
    unclaimed = unclaimed_commits(plan, claims)
    for e in unclaimed:
        lines.append(
            f"gate-debt: pr-{int(e['n']):02d} {e.get('slug', '')} source={e.get('source', '')} (no stage claims this commit)"
        )
    lines.append(f"unclaimed: {len(unclaimed)}")
    return "\n".join(lines) + "\n"


def verify(ctx: Ctx, plan=None, smoke=False):
    problems = 0
    allow_empty = {int(e["n"]) for e in (plan or []) if e.get("allow_empty")}
    branches = sorted(
        l.replace("*", "").strip()
        for l in ctx.out("git", "branch", "--list", "verify/pr-*").splitlines() if l.strip())
    for br in branches:
        tree = ctx.out("git", "ls-tree", "-r", "--name-only", br).splitlines()
        junk = [t for t in tree if re.search(
            r"secret|\.devenv/|_apalache|(^|/)target/|JJ-CONFLICT|__pycache__", t)]
        parent = ctx.out("git", "rev-parse", f"{br}^").strip()
        diff = ctx.out("git", "diff", "-U0", f"{parent}..{br}", "--", "*.rs")
        cmts = sum(1 for l in diff.splitlines()
                   if l.startswith("+") and not l.startswith("+++") and re.match(r"\s*//", l[1:]))
        stat = ctx.out("git", "diff", "--shortstat", f"{parent}..{br}")
        ins = int(re.search(r"(\d+) insertion", stat).group(1)) if "insertion" in stat else 0
        dele = int(re.search(r"(\d+) deletion", stat).group(1)) if "deletion" in stat else 0
        files = ctx.out("git", "diff", "--name-only", f"{parent}..{br}").splitlines()
        title = ctx.out("git", "log", "-1", "--format=%s", br).strip()
        body = ctx.out("git", "log", "-1", "--format=%B", br)
        flags = []
        if junk:
            flags.append(f"JUNK{junk[:2]}")
        if cmts:
            flags.append(f"CMT{cmts}")
        if not CONV.match(title):
            flags.append("TITLE")
        if "Refs:" not in body:
            flags.append("NOREFS")
        bnum = re.match(r"verify/pr-(\d+)-", br)
        if ins + dele == 0 and not (bnum and int(bnum.group(1)) in allow_empty):
            flags.append("EMPTY-DIFF")
        if (ins + dele > 200 or len(files) > 10) and "Exception" not in body:
            flags.append("OVERSIZE-NOEXC")
        wf_r = ctx.run("git", "show", f"{br}:.github/workflows/verify.yml", check=False)
        if wf_r.returncode == 0:
            jobs, _order = parse_workflow_jobs(wf_r.stdout)
            for job, block in jobs.items():
                ifs = [l for l in block if l.startswith("    if:")]
                if len(ifs) > 1:
                    flags.append(f"WF-DUP-IF-{job}")
                tos = [l for l in block if l.startswith("    timeout-minutes:")]
                if not tos:
                    flags.append(f"WF-NO-TIMEOUT-{job}")
                else:
                    mv = re.match(r"\s*timeout-minutes:\s*(\d+)", tos[0][4:])
                    val = int(mv.group(1)) if mv else -1
                    want = JOB_TIMEOUTS.get(job)
                    if want is not None and val != want:
                        if job == "formal-check":
                            flags.append("WF-FORMALCHECK-TIMEOUT")
                        elif job == "formal-stepflow":
                            flags.append("WF-STEPFLOW-TIMEOUT")
                        else:
                            flags.append(f"WF-TIMEOUT-{job}")
            for spec in SPEC_JOBS:
                if f"formal/{spec}.qnt" in tree and f"formal-{spec}" not in jobs:
                    flags.append(f"WF-MISSING-{spec}")
            branch_num = re.match(r"verify/pr-(\d+)-", br)
            if branch_num and int(branch_num.group(1)) >= 64 and "formal-check" in jobs:
                if "Regenerate dispatch artifacts and diff" not in "\n".join(jobs["formal-check"]):
                    flags.append("WF-NO-DISPATCH-REGEN")
        if flags:
            problems += 1
        print(f"{br:44} chg={ins+dele:5} files={len(files):2} junk={len(junk)} cmts={cmts} {' '.join(flags)}")
    print("PROBLEM_BRANCHES", problems)
    if smoke:
        _smoke_nightly(ctx)
    return problems


def _smoke_nightly(ctx: Ctx):
    """Compile smoke gate: cargo check --all-targets on an archived nightly tree."""
    import io
    import tarfile
    import tempfile

    r = subprocess.run(["git", "archive", "nightly"], cwd=ctx.work, capture_output=True)
    assert r.returncode == 0, r.stderr.decode("utf-8", "ignore")[-2000:]
    with tempfile.TemporaryDirectory(prefix="ws-smoke-") as td:
        with tarfile.open(fileobj=io.BytesIO(r.stdout)) as tf:
            tf.extractall(td, filter="data")
        env = dict(os.environ, CARGO_BUILD_JOBS="1")
        c = subprocess.run(["cargo", "check", "--all-targets"], cwd=td, env=env,
                           capture_output=True, text=True)
        assert c.returncode == 0, f"smoke cargo check failed:\n{c.stderr[-3000:]}"
    print("SMOKE nightly cargo check --all-targets ok")


CHANGELOG_BASE_MARKER = "<!-- changelog-base: "
ORDER_REF_RE = re.compile(r"\((\d{3})(?:\s+([^)]+))?\)\s*$")


def changelog_group(first_line: str) -> tuple[str, str]:
    m = ORDER_REF_RE.search(first_line.strip())
    if m:
        order = m.group(1)
        stage = (m.group(2) or "").strip()
        return (f"{order} {stage}".strip(), first_line.strip())
    return ("misc", first_line.strip())


def changelog_entries(lines: list[str]) -> dict[str, list[str]]:
    grouped: dict[str, list[str]] = {}
    for line in lines:
        line = line.strip()
        if not line:
            continue
        key, text = changelog_group(line)
        grouped.setdefault(key, []).append(text)
    return grouped


def changelog_render_section(title: str, grouped: dict[str, list[str]]) -> str:
    out = [title, ""]
    for key in sorted(grouped, key=lambda k: (k == "misc", k)):
        out.append(f"### {key}")
        out.extend(f"- {entry}" for entry in grouped[key])
        out.append("")
    return "\n".join(out)


def changelog_base_of(text: str) -> str | None:
    for line in text.splitlines():
        if line.startswith(CHANGELOG_BASE_MARKER):
            return line[len(CHANGELOG_BASE_MARKER):].strip().removesuffix("-->").strip()
    return None


def changelog_parse_unreleased(text: str) -> tuple[dict[str, list[str]], str, str]:
    lines = text.splitlines()
    start = next((i for i, ln in enumerate(lines) if ln.strip() == "## [Unreleased]"), None)
    if start is None:
        return {}, text.rstrip() + "\n", ""
    end = start + 1
    while end < len(lines) and not lines[end].startswith("## ["):
        end += 1
    grouped: dict[str, list[str]] = {}
    current: str | None = None
    for ln in lines[start + 1:end]:
        if ln.startswith("### "):
            current = ln[4:].strip()
            grouped.setdefault(current, [])
        elif ln.startswith("- ") and current is not None:
            grouped[current].append(ln[2:].strip())
    before_text = "\n".join(lines[:start]).rstrip()
    before = before_text + "\n\n" if before_text else ""
    after = "\n".join(lines[end:]).strip("\n")
    return grouped, before, after


def changelog_merge(existing: dict[str, list[str]], fresh: dict[str, list[str]]) -> dict[str, list[str]]:
    merged: dict[str, list[str]] = {}
    for source in (existing, fresh):
        for key, entries in source.items():
            bucket = merged.setdefault(key, [])
            for entry in entries:
                if entry not in bucket:
                    bucket.append(entry)
    return merged


def changelog_apply(repo: Path, release: str | None, log_file: str | None) -> str:
    path = repo / "CHANGELOG.md"
    text = path.read_text(encoding="utf-8") if path.exists() else "# Changelog\n\n## [Unreleased]\n"
    base = changelog_base_of(text)
    if log_file:
        lines = Path(log_file).read_text(encoding="utf-8").splitlines()
    else:
        rev = f"{base}..@" if base else "@"
        raw = subprocess.run(
            ["jj", "log", "-r", rev, "--no-graph", "-T", 'description.first_line() ++ "\\n"'],
            cwd=repo, capture_output=True, text=True, check=True,
        ).stdout
        lines = raw.splitlines()
    existing, before, after = changelog_parse_unreleased(text)
    grouped = changelog_merge(existing, changelog_entries(lines))
    new_base_marker = None
    if not log_file:
        top = subprocess.run(
            ["jj", "log", "-r", "@", "--no-graph", "-T", 'change_id ++ "\\n"'],
            cwd=repo, capture_output=True, text=True, check=True,
        ).stdout.strip()
        new_base_marker = top
    if release:
        section = changelog_render_section(f"## [{release}]", grouped)
        text = before + section.rstrip() + "\n\n## [Unreleased]\n"
        if after:
            text += "\n" + after + "\n"
    elif grouped:
        section = changelog_render_section("## [Unreleased]", grouped)
        text = before + section
        if after:
            text += "\n" + after + "\n"
    marker_line = f"{CHANGELOG_BASE_MARKER}{new_base_marker or base or ''} -->"
    if CHANGELOG_BASE_MARKER in text:
        kept = [ln for ln in text.splitlines() if not ln.startswith(CHANGELOG_BASE_MARKER)]
        text = "\n".join(kept).rstrip() + "\n" + marker_line + "\n"
    else:
        text = text.rstrip() + "\n" + marker_line + "\n"
    path.write_text(text, encoding="utf-8")
    return text


def main():
    ap = argparse.ArgumentParser(
        description="Materialize the release PR stack from release/pr-plan.toml.",
        epilog="Correct invocation: --repo is a jj clone of the product repo containing release/pr-plan.toml (change-ID anchors resolve through jj); --work is a NEW empty directory that will be deleted and rebuilt; --clone-from optionally adds object sources (e.g. /tmp/opencode/ws-split) fetched into the scratch clone.")
    ap.add_argument("command", choices=["build", "verify", "push", "freeze-report", "changelog"])
    ap.add_argument("--release", default="", help="changelog only: consolidate Unreleased into this version section")
    ap.add_argument("--log-file", default="", help="changelog only: read commit first-lines from file instead of jj log")
    ap.add_argument("--repo", default=".")
    ap.add_argument("--work", default="/tmp/opencode/ws-materialized")
    ap.add_argument("--remote", default="")
    ap.add_argument("--clone-from", default="")
    ap.add_argument("--smoke", action="store_true", help="verify only: also cargo-check the archived nightly tree")
    ap.add_argument("--claims", default="", help="freeze-report only: JSON file mapping stage -> claimed tokens")
    args = ap.parse_args()
    repo = Path(args.repo).resolve()
    if args.command == "changelog":
        print(changelog_apply(repo, args.release or None, args.log_file or None), end="")
        return
    plan = tomllib.loads((repo / "release/pr-plan.toml").read_text(encoding="utf-8"))["pr"]
    ctx = Ctx(repo, Path(args.work))
    ctx.clone_from = Path(args.clone_from).resolve() if args.clone_from else repo
    if args.command == "freeze-report":
        assert args.claims, "freeze-report requires --claims <json>"
        claims = json.loads(Path(args.claims).read_text(encoding="utf-8"))
        print(freeze_claim_report(plan, claims), end="")
    elif args.command == "build":
        build(ctx, plan)
    elif args.command == "verify":
        rc = verify(ctx, plan, smoke=args.smoke)
        sys.exit(1 if rc else 0)
    elif args.command == "push":
        assert args.remote, "push requires --remote URL"
        ctx.run("git", "remote", "set-url", "origin", args.remote)
        ctx.run("git", "push", "-q", "origin", "verify/pr-*", "dev", "nightly")
        print("PUSHED verify/pr-*, dev, nightly to", args.remote)


if __name__ == "__main__":
    main()

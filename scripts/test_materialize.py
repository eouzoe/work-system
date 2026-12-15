#!/usr/bin/env python3
"""materialize-prs.py tier_transform / resolve 規則快照單元測試（153 加固第 4 項）。

跑法（clone 根目錄）：python3 scripts/test_materialize.py
涵蓋：觸發器替換、job if 注入（已有 if 不重複）、timeout 正規化（去重＋JOB_TIMEOUTS）、
spec-job 複製（intentgate 保底）、Conventional 正則、Ctx.resolve 三路、真實 verify.yml 物化回讀。
"""
import importlib.util
import os
import re
import stat
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("materialize_prs", ROOT / "scripts" / "materialize-prs.py")
M = importlib.util.module_from_spec(spec)
spec.loader.exec_module(M)


def make_work(tmp: Path, verify_text: str, formal_specs=(), fold_proof=False) -> Path:
    wf = tmp / ".github" / "workflows"
    wf.mkdir(parents=True)
    (wf / "verify.yml").write_text(verify_text, encoding="utf-8")
    (tmp / "formal").mkdir(exist_ok=True)
    for s in formal_specs:
        (tmp / "formal" / f"{s}.qnt").write_text("module X\n", encoding="utf-8")
    if fold_proof:
        (tmp / "verus").mkdir(exist_ok=True)
        (tmp / "verus" / "fold_proof.rs").write_text("// stub\n", encoding="utf-8")
    return tmp


def job_block(text: str, job: str) -> str:
    m = re.search(rf"^  {re.escape(job)}:\n(.*?)(?=^  [a-z0-9-]+:\n|\Z)", text, re.M | re.S)
    assert m, f"job {job} not found"
    return m.group(1)


def on_block(text: str) -> str:
    m = re.search(r"^on:\n(.*?)^permissions:", text, re.M | re.S)
    assert m, "on block not found"
    return "on:\n" + m.group(1)


FIXTURE_BASIC = """name: verify
on:
  push:
    branches: ["old-branch"]
permissions:
  contents: read
jobs:
  formal-check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
  rust:
    runs-on: ubuntu-latest
    timeout-minutes: 60
    steps:
      - run: cargo test
  miri:
    runs-on: ubuntu-latest
    if: github.ref_name == 'main'
    timeout-minutes: 5
    timeout-minutes: 5
    steps:
      - run: echo x
# a stray comment line
"""


class TestResolveMarkerConflicts(unittest.TestCase):
    def test_queue_full_stub_yields_to_deterministic_source(self):
        content = """mod tests {
<<<<<<< HEAD
    #[test]
    fn handle_queue_full_refuses_instead_of_hanging() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);
        let handle = EngineHandle { sender: tx, join: None };
        assert!(matches!(handle.checkpoint(), Err(KernelError::QueueFull(_))));
    }
=======
    #[test]
    fn handle_queue_full_refuses_instead_of_hanging() {
        let prove_started = std::time::Instant::now();
        assert!(prove_started.elapsed() < std::time::Duration::from_secs(10));
    }
>>>>>>> pr194
}
"""
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / "engine.rs"
            p.write_text(content, encoding="utf-8")
            self.assertTrue(M.resolve_marker_conflicts(p))
            out = p.read_text(encoding="utf-8")
        self.assertIn("prove_started", out)
        self.assertNotIn("sync_channel::<Envelope>(1)", out)
        self.assertEqual(out.count("fn handle_queue_full_refuses_instead_of_hanging"), 1)

    def test_queue_full_hybrid_stub_head_stripped(self):
        hybrid = """mod tests {
    #[test]
    fn handle_queue_full_refuses_instead_of_hanging() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);
        let (reply_tx, _reply_rx) = std::sync::mpsc::channel();
        tx.try_send(Envelope::Stats(reply_tx)).unwrap();
        let handle = EngineHandle { sender: tx, join: None };
        let result = handle.checkpoint();
        assert!(matches!(result, Err(KernelError::QueueFull(_))));
        drop(rx);
        let dir = tmpdir("queuefull");
        let prove_started = std::time::Instant::now();
        assert!(prove_started.elapsed() < std::time::Duration::from_secs(10));
    }
}
"""
        with tempfile.TemporaryDirectory() as td:
            gp = Path(td) / "src" / "engine.rs"
            gp.parent.mkdir(parents=True)
            gp.write_text(hybrid, encoding="utf-8")
            M._fix_queue_full_test(Path(td))
            out = gp.read_text(encoding="utf-8")
        self.assertIn("prove_started", out)
        self.assertIn('tmpdir("queuefull")', out)
        self.assertNotIn("sync_channel::<Envelope>(1)", out)
        self.assertEqual(out.count("fn handle_queue_full_refuses_instead_of_hanging"), 1)


class TestTierTransformBasic(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        make_work(self.tmp, FIXTURE_BASIC)
        M.tier_transform(self.tmp, split_formal=True)
        self.out = (self.tmp / ".github/workflows/verify.yml").read_text(encoding="utf-8")

    def test_trigger_replacement_verbatim(self):
        expected = M.TIERED_ON.removesuffix("\npermissions:")
        self.assertEqual(on_block(self.out).rstrip("\n"), expected.rstrip("\n"))

    def test_comment_lines_stripped(self):
        self.assertNotIn("# a stray comment line", self.out)

    def test_if_injected_for_devplus_job(self):
        block = job_block(self.out, "formal-check")
        self.assertIn(f"    if: {M.DEVPLUS}\n", block)
        self.assertEqual(block.count("    if:"), 1)
        self.assertIn("    timeout-minutes: 15\n", block)

    def test_rust_job_gets_no_if(self):
        block = job_block(self.out, "rust")
        self.assertNotIn("    if:", block)
        self.assertIn("    timeout-minutes: 60\n", block)

    def test_existing_if_not_duplicated_and_timeout_normalized_deduped(self):
        block = job_block(self.out, "miri")
        self.assertEqual(block.count("    if:"), 1)
        self.assertIn("github.ref_name == 'main'", block)
        self.assertEqual(block.count("timeout-minutes:"), 1)
        self.assertIn("    timeout-minutes: 90\n", block)


FIXTURE_LEGACY = """name: verify
on:
  push:
    branches: ["old"]
permissions:
  contents: read
jobs:
  formal:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - name: Formal spec lint
        run: |
          true
      - name: TLC bounded protocol specs
        run: |
          quint verify --backend=tlc formal/eventchain.qnt
          quint verify --backend=tlc formal/intent.qnt
          quint verify --backend=tlc formal/stepflow.qnt
  miri:
    runs-on: ubuntu-latest
    steps:
      - run: echo miri
"""


class TestTierTransformLegacySplit(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        make_work(self.tmp, FIXTURE_LEGACY, formal_specs=["intentgate"], fold_proof=False)
        M.tier_transform(self.tmp, split_formal=True)
        self.out = (self.tmp / ".github/workflows/verify.yml").read_text(encoding="utf-8")

    def test_formal_split_into_check_and_tlc(self):
        self.assertIn("  formal-check:\n", self.out)
        self.assertNotIn("\n  formal:\n", self.out)

    def test_per_spec_jobs_with_timeouts(self):
        for spec, tmo in (("eventchain", 30), ("intent", 30), ("stepflow", 120)):
            block = job_block(self.out, f"formal-{spec}")
            self.assertIn(f"    timeout-minutes: {tmo}\n", block)
            self.assertIn(f"M.DEVPLUS_PLACEHOLDER", block.replace(M.NIGHTLYPLUS, "M.DEVPLUS_PLACEHOLDER"))
            self.assertIn(f"formal/{spec}.qnt", block)

    def test_intentgate_fallback_clone(self):
        block = job_block(self.out, "formal-intentgate")
        self.assertIn("formal/intentgate.qnt", block)
        self.assertIn("    timeout-minutes: 30\n", block)


FIXTURE_CLONE = """name: verify
on:
  push:
    branches: ["old"]
permissions:
  contents: read
jobs:
  formal-intent:
    runs-on: ubuntu-latest
    if: NIGHTLY
    timeout-minutes: 30
    steps:
      - name: TLC intent
        run: quint verify --backend=tlc formal/intent.qnt
""".replace("NIGHTLY", M.NIGHTLYPLUS)


class TestSpecJobCloning(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        make_work(self.tmp, FIXTURE_CLONE, formal_specs=["capability", "stepflow"])
        M.tier_transform(self.tmp, split_formal=True)
        self.out = (self.tmp / ".github/workflows/verify.yml").read_text(encoding="utf-8")

    def test_missing_spec_jobs_cloned_from_template(self):
        cap = job_block(self.out, "formal-capability")
        self.assertIn("formal/capability.qnt", cap)
        self.assertIn("    timeout-minutes: 30\n", cap)
        step = job_block(self.out, "formal-stepflow")
        self.assertIn("formal/stepflow.qnt", step)
        self.assertIn("    timeout-minutes: 120\n", step)


class TestResolve(unittest.TestCase):
    def test_hex_anchor_passthrough(self):
        with tempfile.TemporaryDirectory() as d:
            ctx = M.Ctx(Path(d), Path(d))
            self.assertEqual(ctx.resolve("abc1234"), "abc1234")
            self.assertEqual(ctx.resolve("a" * 40), "a" * 40)

    def test_change_id_refused_without_jj_clone(self):
        with tempfile.TemporaryDirectory() as d:
            ctx = M.Ctx(Path(d), Path(d))
            with self.assertRaises(SystemExit) as cm:
                ctx.resolve("somechangeid")
            self.assertEqual(cm.exception.code, 2)

    def test_change_id_resolved_via_jj(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / ".jj").mkdir()
            bindir = root / "bin"
            bindir.mkdir()
            fake = bindir / "jj"
            fake.write_text("#!/bin/sh\necho deadbeefdeadbeefdeadbeefdeadbeefdeadbeef\n")
            fake.chmod(fake.stat().st_mode | stat.S_IEXEC)
            old_path = os.environ.get("PATH", "")
            os.environ["PATH"] = f"{bindir}:{old_path}"
            try:
                ctx = M.Ctx(root, root)
                self.assertEqual(ctx.resolve("somechangeid"), "deadbeef" * 5)
            finally:
                os.environ["PATH"] = old_path


class TestConventionalRegex(unittest.TestCase):
    def test_accepts(self):
        for t in ("fix: clear shapes", "feat(core): add gate", "ci(workflows): pin", "formal: add spec"):
            self.assertRegex(t, M.CONV.pattern)

    def test_rejects(self):
        for t in ("Fix: x", "fix x", "wip: x", "feat(core) missing colon", "fix: Upper start"):
            self.assertNotRegex(t, M.CONV.pattern)


class TestRealVerifyYmlMaterialization(unittest.TestCase):
    def test_real_base_materializes_clean(self):
        real = (ROOT / ".github/workflows/verify.yml").read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            make_work(tmp, real, formal_specs=M.SPEC_JOBS, fold_proof=True)
            M.tier_transform(tmp, split_formal=True)
            out = (tmp / ".github/workflows/verify.yml").read_text(encoding="utf-8")
        self.assertNotIn("checkout@v4", out)
        self.assertIn("actions/checkout@v6", out)
        self.assertEqual(on_block(out).rstrip("\n"), M.TIERED_ON.removesuffix("\npermissions:").rstrip("\n"))
        checks = {
            "formal-check": ("15", M.DEVPLUS), "rust": ("60", None), "audit": ("30", M.DEVPLUS),
            "copy-build": ("30", M.DEVPLUS), "verus": ("90", M.NIGHTLYPLUS), "kani": ("90", M.NIGHTLYPLUS),
            "miri": ("90", M.NIGHTLYPLUS), "formal-stepflow": ("120", M.NIGHTLYPLUS),
            "formal-eventchain": ("30", M.NIGHTLYPLUS), "formal-intentgate": ("30", M.NIGHTLYPLUS),
            "formal-capability": ("30", M.NIGHTLYPLUS), "formal-increq": ("30", M.NIGHTLYPLUS),
            "mutants": ("90", M.NIGHTLYPLUS),
        }
        for job, (tmo, ifexpr) in checks.items():
            block = job_block(out, job)
            self.assertIn(f"    timeout-minutes: {tmo}\n", block, job)
            if ifexpr is None:
                self.assertNotIn("    if:", block, job)
            else:
                self.assertIn(f"    if: {ifexpr}\n", block, job)
        self.assertIn('"$VERUS_BIN" verus/fold_proof.rs', out)


class TestFreezeClaims(unittest.TestCase):
    PLAN = [
        {"n": 101, "slug": "split-command-dtos", "source": "prulymmmnlomylvnykxrzonlyvopllvo"},
        {"n": 108, "slug": "purify-baseline-lifecycle", "source": "oxqwuyouwnttmstrzvlvovrnlymqsqns"},
        {"n": 116, "slug": "absence-inproc-scan", "source": "qtmxquskmzyutromltltxroqzulkmmru"},
    ]

    def test_unclaimed_detects_historical_shape(self):
        # 历史先例形状：oxqwuyouwntt 的修復掃入 split 基線提交、無段認領。
        claims = {"split": ["101"], "absence": ["qtmxquskmzyu"]}
        unclaimed = M.unclaimed_commits(self.PLAN, claims)
        self.assertEqual([e["n"] for e in unclaimed], [108])

    def test_full_claims_and_report_shape(self):
        claims = {"split": ["101", "prulymmm"], "purify": ["oxqwuyouwntt"], "deflake": [116]}
        self.assertEqual(M.unclaimed_commits(self.PLAN, claims), [])
        report = M.freeze_claim_report(self.PLAN, {"split": ["101"]})
        self.assertIn("gate-debt: pr-108 purify-baseline-lifecycle", report)
        self.assertIn("unclaimed: 2", report)


if __name__ == "__main__":
    unittest.main(verbosity=2)

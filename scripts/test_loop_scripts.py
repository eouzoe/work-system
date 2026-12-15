#!/usr/bin/env python3
"""loop-triggers / rotation-list / board-snapshot unit tests (169 impl-fix2).

Run: python3 scripts/test_loop_scripts.py
Covers (201 review pr-188/189/192/197 gaps):
- loop-triggers CI surface: failure triggers event, success/timed_out advance
  baseline without triggering (disposition in detail), gh-skip explicit,
  triggers.json fsynced BEFORE baseline advance (crash keeps the event),
  existing event terms (gate-debt delta) unchanged.
- ERA whitelist single source: rotation-list.py defines, loop-triggers.py
  loads the same functions (identity + behavior parity, drift-guarded).
- rotation population: era-only and empty-[] attributions excluded,
  specific and mixed attributions admitted (whitelist mutants must die).
- board-snapshot isolation counting: state DB in full, legacy DB
  classified-only, substr8 dedup (filter/dedup mutants must die).
All gh access is stubbed; fixture DBs/checkpoints only; no cargo, no network.
"""
import contextlib
import importlib.util
import hashlib
import io
import json
import os
import sqlite3
import sys
import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parent.parent


def load(name, rel):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / rel)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


LT = load("loop_triggers", "loop-triggers.py")
RL = load("rotation_list", "rotation-list.py")
BS = load("board_snapshot", "board-snapshot.py")

NOW = datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


def make_db(path: Path, rows) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    con = sqlite3.connect(str(path))
    con.execute("create table said (id text, session text, at text, text text)")
    con.executemany("insert into said values (?, ?, ?, ?)", rows)
    con.commit()
    con.close()
    return path


def sid8_of(mid: str) -> str:
    return hashlib.sha256(mid.encode()).hexdigest()[:8]


def make_oc_db(path: Path, sessions, messages, parts=()) -> Path:
    # sessions: [(id, directory, parent_id, fork_session_id)]
    # messages: [(id, session_id, type, text_or_None, time_ms)]
    # parts: [(message_id, session_id, ordinal, text)]
    path.parent.mkdir(parents=True, exist_ok=True)
    con = sqlite3.connect(str(path))
    con.execute("create table session_v2 (id text, parent_id text, fork_session_id text, directory text, time_created integer, time_updated integer)")
    con.execute("create table session_message (id text, session_id text, type text, seq integer, time_created integer, data text)")
    con.execute("create table session_part (message_id text, session_id text, ordinal integer, type text, time_created integer, data text)")
    for sid, directory, parent, fork in sessions:
        con.execute("insert into session_v2 values (?, ?, ?, ?, 1000, 2000)", (sid, parent, fork, directory))
    for i, (mid, sess, typ, txt, tc) in enumerate(messages):
        data = json.dumps({"text": txt} if txt is not None else {})
        con.execute("insert into session_message values (?, ?, ?, ?, ?, ?)", (mid, sess, typ, i, tc, data))
    for mid, sess, ordinal, txt in parts:
        con.execute("insert into session_part values (?, ?, ?, 'text', ?, ?)",
                    (mid, sess, ordinal, 1000, json.dumps({"text": txt})))
    con.commit()
    con.close()
    return path


def write_checkpoint(repo: Path, classified: dict, debts_open: int = 0) -> Path:
    ck = repo / ".work-system-rust"
    ck.mkdir(parents=True, exist_ok=True)
    payload = {
        "seq": 7,
        "intent": {"classified": classified},
        "orders": {"141": {"stages": {"publish": {"state": "ready"}}}},
        "gate_debts": [{"settled": False}] * debts_open,
    }
    (ck / "checkpoint.json").write_text(json.dumps(payload), encoding="utf-8")
    return repo


def run_loop_triggers(tmp: Path, repo: Path, baseline, query_result, debts_baseline=0, recent_result=None, oc_db=None):
    """Run LT.main() against fixture state; returns (triggers, baseline_after, stdout).

    baseline=None leaves any existing baseline file in place (sequential-run
    tests). recent_result defaults to the single latest run from query_result.
    """
    state_home = tmp / "state"
    sdir = state_home / "opencode" / "work-system"
    sdir.mkdir(parents=True, exist_ok=True)
    if baseline is not None:
        (sdir / "loop-baseline.json").write_text(json.dumps(baseline), encoding="utf-8")
    if recent_result is None:
        latest, reason = query_result
        recent_result = ([latest], "") if latest is not None else (None, reason)
    out = io.StringIO()
    with mock.patch.dict(os.environ, {"XDG_STATE_HOME": str(state_home)}), \
            mock.patch.object(LT, "OC_DB", oc_db or (tmp / "no-oc.db")), \
            mock.patch.object(LT, "LEGACY_DB", tmp / "no-legacy.db"), \
            mock.patch.object(LT, "query_latest_completed_nightly", lambda: query_result), \
            mock.patch.object(LT, "query_recent_completed_nightly", lambda limit=10: recent_result), \
            mock.patch.object(sys, "argv", ["loop-triggers.py", "--repo", str(repo)]), \
            contextlib.redirect_stdout(out):
        rc = LT.main()
    assert rc == 0
    triggers = json.loads((sdir / "loop-triggers.json").read_text(encoding="utf-8"))
    baseline_after = json.loads((sdir / "loop-baseline.json").read_text(encoding="utf-8"))
    return triggers, baseline_after, out.getvalue()


def base_baseline(classified_count=1, debts=0, ci=None):
    b = {"classified": classified_count, "gate_debts_open": debts,
         "scanned_at": NOW, "seq": 7}
    if ci is not None:
        b["ci_nightly_baseline"] = ci
    return b


def ci_run(run_id=2, conclusion="failure", sha="b" * 40):
    return {"run_id": run_id, "sha": sha, "conclusion": conclusion,
            "url": f"https://example.invalid/runs/{run_id}"}


class LoopTriggersCiTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.repo = write_checkpoint(self.tmp / "repo", {"spec0001": ["intent-model"]})

    def test_ci_failure_triggers_and_advances_after_triggers_write(self):
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 1})
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(2, "failure"), ""))
        event = triggers["triggers"]["event"]
        ci = event["ci_nightly"]
        self.assertTrue(event["hit"])
        self.assertTrue(ci["hit"])
        self.assertEqual(ci["run_id"], 2)
        self.assertEqual(ci["baseline_run_id"], 1)
        self.assertEqual(ci["disposition"], "trigger-failure")
        self.assertIn("runs/2", ci["url"])
        # triggers.json records the pre-advance baseline; file on disk advanced after.
        self.assertEqual(triggers["baseline"]["ci_nightly_baseline"]["run_id"], 1)
        self.assertEqual(after["ci_nightly_baseline"]["run_id"], 2)
        self.assertEqual(after["ci_nightly_baseline"]["conclusion"], "failure")
        self.assertEqual(after["classified"], 1)  # original baseline fields preserved

    def test_ci_success_advances_without_trigger(self):
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "failure", "run_id": 1})
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(2, "success"), ""))
        event = triggers["triggers"]["event"]
        self.assertFalse(event["hit"])
        self.assertEqual(event["ci_nightly"]["disposition"], "advance-baseline-no-trigger")
        self.assertEqual(event["ci_nightly"]["conclusion"], "success")
        self.assertEqual(after["ci_nightly_baseline"]["run_id"], 2)

    def test_ci_timed_out_advances_without_trigger(self):
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 1})
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(2, "timed_out"), ""))
        event = triggers["triggers"]["event"]
        self.assertFalse(event["hit"])
        self.assertEqual(event["ci_nightly"]["disposition"], "advance-baseline-no-trigger")
        self.assertEqual(event["ci_nightly"]["conclusion"], "timed_out")
        self.assertEqual(after["ci_nightly_baseline"]["conclusion"], "timed_out")

    def test_direct_unclassified_counts_in_product_domain(self):
        # Direct caliber (177 impl-fix): root-session user msgs from oc.db;
        # 1 classified + 2 unclassified -> product/state unclassified == 2.
        mid_c = "msg-direct-classified"
        p = self.repo / ".work-system-rust" / "checkpoint.json"
        d = json.loads(p.read_text(encoding="utf-8"))
        d["intent"]["classified"] = {sid8_of(mid_c): ["intent-model"]}
        p.write_text(json.dumps(d), encoding="utf-8")
        oc = make_oc_db(self.tmp / "oc.db",
                        [("ses-rootdirect", str(self.repo), None, None)],
                        [(mid_c, "ses-rootdirect", "user", "classified prompt", 1735689600000),
                         ("msg-direct-free-1", "ses-rootdirect", "user", "free one", 1735689601000),
                         ("msg-direct-free-2", "ses-rootdirect", "user", "free two", 1735689602000)])
        triggers, _, _ = run_loop_triggers(
            self.tmp, self.repo, base_baseline(classified_count=1),
            (None, "gh unavailable: stub"), oc_db=oc)
        event = triggers["triggers"]["event"]
        self.assertEqual(event["product_unclassified"], 2)
        self.assertEqual(event["state_unclassified"], 2)
        self.assertEqual(event["isolated_total"], 3)  # 1 classified + 2 direct-unclassified
        self.assertFalse(event["hit"])

    def test_ci_same_run_no_trigger_baseline_unchanged(self):
        ci = {"sha": "b" * 40, "conclusion": "failure", "run_id": 2}
        baseline = base_baseline(ci=ci)
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(2, "failure"), ""))
        event = triggers["triggers"]["event"]
        self.assertFalse(event["hit"])  # ci_hit (edge) stays False with no new run
        self.assertEqual(event["ci_nightly"]["disposition"], "no-new-run")
        self.assertEqual(after["ci_nightly_baseline"], ci)
        # level-triggered: persisted window still recomputes to ticket (warn)
        esc = {e["class"]: e for e in triggers.get("escalations", [])}
        self.assertEqual(esc["ci-recurrence"]["level"], "warn")
        self.assertAlmostEqual(esc["ci-recurrence"]["burn_short"], 1 / 3, places=4)

    def test_ci_skip_when_gh_unavailable(self):
        ci = {"sha": "a" * 40, "conclusion": "success", "run_id": 1}
        baseline = base_baseline(ci=ci)
        triggers, after, stdout = run_loop_triggers(
            self.tmp, self.repo, baseline, (None, "gh unavailable: stub"))
        event = triggers["triggers"]["event"]
        self.assertFalse(event["hit"])
        self.assertTrue(event["ci_nightly"]["skipped"])
        self.assertEqual(event["ci_nightly"]["disposition"], "skip")
        self.assertIn("SKIP", stdout)
        self.assertEqual(after["ci_nightly_baseline"], ci)

    def test_triggers_written_before_baseline_advance_on_crash(self):
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 1})
        state_home = self.tmp / "state"
        sdir = state_home / "opencode" / "work-system"
        orig = LT._write_json_fsync

        def flaky(path, payload):
            if path.name == "loop-baseline.json":
                raise OSError("simulated crash before baseline advance")
            return orig(path, payload)

        with mock.patch.dict(os.environ, {"XDG_STATE_HOME": str(state_home)}), \
                mock.patch.object(LT, "OC_DB", self.tmp / "no-oc.db"), \
                mock.patch.object(LT, "LEGACY_DB", self.tmp / "no-legacy.db"), \
                mock.patch.object(LT, "query_latest_completed_nightly", lambda: (ci_run(2, "failure"), "")), \
                mock.patch.object(LT, "query_recent_completed_nightly", lambda limit=10: ([ci_run(2, "failure")], "")), \
                mock.patch.object(LT, "_write_json_fsync", flaky), \
                mock.patch.object(sys, "argv", ["loop-triggers.py", "--repo", str(self.repo)]), \
                contextlib.redirect_stdout(io.StringIO()):
            # baseline preset must exist before main() loads it
            sdir.mkdir(parents=True, exist_ok=True)
            (sdir / "loop-baseline.json").write_text(json.dumps(baseline), encoding="utf-8")
            with self.assertRaises(OSError):
                LT.main()
        triggers = json.loads((sdir / "loop-triggers.json").read_text(encoding="utf-8"))
        self.assertTrue(triggers["triggers"]["event"]["hit"])  # event NOT lost
        after = json.loads((sdir / "loop-baseline.json").read_text(encoding="utf-8"))
        self.assertEqual(after["ci_nightly_baseline"]["run_id"], 1)  # not yet advanced

    def test_existing_event_terms_still_trigger_without_ci(self):
        # gate-debt delta alone must still fire event even when CI is success.
        baseline = base_baseline(debts=3, ci={"sha": "a" * 40, "conclusion": "failure", "run_id": 1})
        triggers, _, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(2, "success"), ""))
        event = triggers["triggers"]["event"]
        self.assertTrue(event["hit"])
        self.assertFalse(event["ci_nightly"]["hit"])
        self.assertEqual(event["gate_debts_delta_vs_baseline"], -3)

    def test_baseline_created_sets_ci_without_trigger(self):
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, None, (ci_run(2, "failure"), ""))
        event = triggers["triggers"]["event"]
        self.assertFalse(event["hit"])  # edge ci_hit stays False on establishment
        self.assertEqual(event["ci_nightly"]["disposition"], "baseline-established")
        self.assertEqual(triggers["baseline_origin"], "created")
        self.assertEqual(after["ci_nightly_baseline"]["run_id"], 2)
        # level-triggered: established window (single failure) already tickets
        esc = {e["class"]: e for e in triggers.get("escalations", [])}
        self.assertEqual(esc["ci-recurrence"]["level"], "warn")


class EscalationTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.repo = write_checkpoint(self.tmp / "repo", {"spec0001": ["intent-model"]})

    def test_ci_recurrence_two_consecutive_failures_escalates(self):
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 100})
        baseline["ci_recurrence_count"] = 0
        recent = ([ci_run(102, "failure"), ci_run(101, "failure"), ci_run(100, "success")], "")
        triggers, after, stdout = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(102, "failure"), ""), recent_result=recent)
        esc = {e["class"]: e for e in triggers["escalations"]}
        self.assertIn("ci-recurrence", esc)
        self.assertEqual(esc["ci-recurrence"]["count"], 2)
        self.assertEqual(esc["ci-recurrence"]["first_seen_run"], 101)
        self.assertEqual(esc["ci-recurrence"]["failure_run_ids"], [102, 101])
        # burn-rate sev3: short 2/3 -> page (critical); long 2/10
        self.assertEqual(esc["ci-recurrence"]["severity"], 3)
        self.assertEqual(esc["ci-recurrence"]["n"], 2)
        self.assertAlmostEqual(esc["ci-recurrence"]["burn_short"], 2 / 3, places=4)
        self.assertAlmostEqual(esc["ci-recurrence"]["burn_long"], 0.2, places=4)
        self.assertEqual(esc["ci-recurrence"]["level"], "critical")
        self.assertTrue(esc["ci-recurrence"]["suggested_action"])
        self.assertTrue(triggers["triggers"]["event"]["hit"])
        self.assertIn("ESCALATION", stdout)
        self.assertEqual(after["ci_recurrence_count"], 2)
        self.assertEqual(after["ci_nightly_baseline"]["run_id"], 102)

    def test_ci_recurrence_success_decays_not_resets(self):
        # Burn-rate semantics changed (was: success resets count to 0):
        # windows slide by count, so one success entering short decays the
        # level gradually. short=[S,F,F] 2/3 + long 2/10 -> sev3 page persists.
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "failure", "run_id": 100})
        baseline["ci_recurrence_count"] = 2
        recent = ([ci_run(103, "success"), ci_run(102, "failure"), ci_run(101, "failure")], "")
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(103, "success"), ""), recent_result=recent)
        esc = {e["class"]: e for e in triggers["escalations"]}
        self.assertEqual(esc["ci-recurrence"]["level"], "critical")
        self.assertAlmostEqual(esc["ci-recurrence"]["burn_short"], 2 / 3, places=4)
        self.assertFalse(triggers["triggers"]["event"]["hit"])  # latest itself succeeded
        self.assertEqual(triggers["triggers"]["event"]["ci_nightly"]["recurrence_count"], 0)  # streak
        self.assertEqual(after["ci_recurrence_count"], 2)  # stored long-window failure count
        self.assertEqual(after["ci_nightly_baseline"]["run_id"], 103)

    def test_ci_recurrence_single_failure_warns_not_critical(self):
        # Burn-rate: sev3 short=[F,S] 1/3 -> ticket (warn), not page.
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 100})
        baseline["ci_recurrence_count"] = 0
        recent = ([ci_run(102, "failure"), ci_run(101, "success")], "")
        triggers, after, _ = run_loop_triggers(
            self.tmp, self.repo, baseline, (ci_run(102, "failure"), ""), recent_result=recent)
        esc = {e["class"]: e for e in triggers["escalations"]}
        self.assertIn("ci-recurrence", esc)
        self.assertEqual(esc["ci-recurrence"]["level"], "warn")
        self.assertEqual(esc["ci-recurrence"]["severity"], 3)
        self.assertEqual(esc["ci-recurrence"]["n"], 1)
        self.assertAlmostEqual(esc["ci-recurrence"]["burn_short"], 1 / 3, places=4)
        self.assertAlmostEqual(esc["ci-recurrence"]["burn_long"], 0.1, places=4)
        self.assertEqual(esc["ci-recurrence"]["suggested_action"], "expedite candidate")
        self.assertEqual(after["ci_recurrence_count"], 1)

    def test_recurring_unhandled_timeout_second_evaluation_escalates(self):
        from datetime import timedelta
        aged = (datetime.now(timezone.utc) - timedelta(days=10)).isoformat().replace("+00:00", "Z")
        baseline = {"classified": 1, "gate_debts_open": 0, "scanned_at": aged, "seq": 7,
                    "ci_nightly_baseline": {"sha": "c" * 40, "conclusion": "success", "run_id": 5}}
        query = (ci_run(5, "success"), "")
        triggers1, _, stdout1 = run_loop_triggers(self.tmp, self.repo, baseline, query)
        self.assertTrue(triggers1["triggers"]["timeout"]["hit"])
        # burn-rate semantics: first hit already reaches ticket (sev2 short 1/3)
        esc1 = {e["class"]: e for e in triggers1.get("escalations", [])}
        self.assertEqual(esc1["recurring-unhandled:timeout"]["level"], "warn")
        self.assertEqual(esc1["recurring-unhandled:timeout"]["count"], 1)
        self.assertIn("ESCALATION", stdout1)
        # second evaluation: short 2/3 + long 2/10 -> sev2 page (critical)
        triggers2, _, stdout2 = run_loop_triggers(self.tmp, self.repo, None, query)
        esc = {e["class"]: e for e in triggers2.get("escalations", [])}
        self.assertIn("recurring-unhandled:timeout", esc)
        self.assertEqual(esc["recurring-unhandled:timeout"]["count"], 2)
        self.assertEqual(esc["recurring-unhandled:timeout"]["first_seen_seq"], 7)
        self.assertEqual(esc["recurring-unhandled:timeout"]["severity"], 2)
        self.assertEqual(esc["recurring-unhandled:timeout"]["level"], "critical")
        self.assertAlmostEqual(esc["recurring-unhandled:timeout"]["burn_short"], 2 / 3, places=4)
        self.assertIn("ESCALATION", stdout2)
        # third evaluation: level persists while the trigger keeps hitting
        triggers3, _, _ = run_loop_triggers(self.tmp, self.repo, None, query)
        esc3 = {e["class"]: e for e in triggers3.get("escalations", [])}
        self.assertEqual(esc3["recurring-unhandled:timeout"]["level"], "critical")
        self.assertEqual(esc3["recurring-unhandled:timeout"]["count"], 3)

    def test_ci_recurrence_level_persists_then_decays(self):
        # Level-triggered: same latest run re-evaluated still shows the entry;
        # successes sliding into the short window decay page -> ticket -> none.
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 100})
        baseline["ci_recurrence_count"] = 0
        r_fail = ([ci_run(102, "failure"), ci_run(101, "failure"), ci_run(100, "success")], "")
        t1, _, _ = run_loop_triggers(self.tmp, self.repo, baseline, (ci_run(102, "failure"), ""), recent_result=r_fail)
        self.assertEqual({e["class"]: e for e in t1["escalations"]}["ci-recurrence"]["level"], "critical")
        t2, _, _ = run_loop_triggers(self.tmp, self.repo, None, (ci_run(102, "failure"), ""), recent_result=r_fail)
        self.assertEqual({e["class"]: e for e in t2["escalations"]}["ci-recurrence"]["level"], "critical")  # no new run, still level
        r_decay = ([ci_run(103, "success"), ci_run(102, "failure"), ci_run(101, "failure"), ci_run(100, "success")], "")
        t3, _, _ = run_loop_triggers(self.tmp, self.repo, None, (ci_run(103, "success"), ""), recent_result=r_decay)
        self.assertEqual({e["class"]: e for e in t3["escalations"]}["ci-recurrence"]["level"], "critical")  # short still 2/3
        r_warn = ([ci_run(104, "success"), ci_run(103, "success"), ci_run(102, "failure"), ci_run(101, "success"), ci_run(100, "success")], "")
        t4, _, _ = run_loop_triggers(self.tmp, self.repo, None, (ci_run(104, "success"), ""), recent_result=r_warn)
        self.assertEqual({e["class"]: e for e in t4["escalations"]}["ci-recurrence"]["level"], "warn")  # short 1/3
        r_clear = ([ci_run(n, "success") for n in (105, 104, 103, 102, 101, 100)], "")
        t5, after5, _ = run_loop_triggers(self.tmp, self.repo, None, (ci_run(105, "success"), ""), recent_result=r_clear)
        self.assertNotIn("escalations", t5)
        self.assertEqual(after5["ci_recurrence_count"], 0)

    def test_ci_recurrence_skip_preserves_count(self):
        baseline = base_baseline(ci={"sha": "a" * 40, "conclusion": "success", "run_id": 1})
        baseline["ci_recurrence_count"] = 3
        triggers, after, stdout = run_loop_triggers(
            self.tmp, self.repo, baseline, (None, "gh unavailable: stub"))
        self.assertNotIn("escalations", triggers)
        self.assertIn("ci_recurrence: SKIP", stdout)
        self.assertEqual(after["ci_recurrence_count"], 3)


class IdleMainTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.repo = write_checkpoint(self.tmp / "repo", {"spec0001": ["intent-model"]})
        self.skip_query = (None, "gh unavailable: stub")

    def _rewrite(self, seq, extra_orders=None):
        p = self.repo / ".work-system-rust" / "checkpoint.json"
        d = json.loads(p.read_text(encoding="utf-8"))
        d["seq"] = seq
        if extra_orders:
            d["orders"].update(extra_orders)
        p.write_text(json.dumps(d), encoding="utf-8")

    def test_idle_main_taken_present_no_trigger(self):
        self._rewrite(5000, {"162": {"stages": {"impl": {"state": "taken", "owner": "plan-rebuild-141"}}}})
        triggers, after, _ = run_loop_triggers(self.tmp, self.repo, base_baseline(), self.skip_query)
        self.assertNotIn("idle-main", {e["class"] for e in triggers.get("escalations", [])})
        self.assertNotIn("idle_main_first_seen_seq", after)

    def test_idle_main_within_window_no_trigger(self):
        triggers, after, _ = run_loop_triggers(self.tmp, self.repo, base_baseline(), self.skip_query)
        self.assertNotIn("idle-main", {e["class"] for e in triggers.get("escalations", [])})
        self.assertEqual(after["idle_main_first_seen_seq"], 7)  # first seen recorded, seq diff 0

    def test_idle_main_beyond_window_triggers_then_recovers(self):
        run_loop_triggers(self.tmp, self.repo, base_baseline(), self.skip_query)  # first_seen=7
        self._rewrite(601)  # seq diff 594 > 500, still ready + no main taken
        triggers, _, stdout = run_loop_triggers(self.tmp, self.repo, None, self.skip_query)
        esc = {e["class"]: e for e in triggers.get("escalations", [])}
        self.assertEqual(esc["idle-main"]["severity"], 2)
        self.assertEqual(esc["idle-main"]["level"], "critical")  # history [T,T]: short 2/3, long 2/10 (sev2 page)
        self.assertEqual(esc["idle-main"]["first_seen_seq"], 7)
        self.assertGreaterEqual(esc["idle-main"]["ready_count"], 1)
        self.assertIn("ESCALATION", stdout)
        # main session takes a stage -> resets to zero
        self._rewrite(2000, {"162": {"stages": {"impl": {"state": "taken", "owner": "plan-rebuild-141"}}}})
        triggers2, after2, _ = run_loop_triggers(self.tmp, self.repo, None, self.skip_query)
        self.assertNotIn("idle-main", {e["class"] for e in triggers2.get("escalations", [])})
        self.assertNotIn("idle_main_first_seen_seq", after2)
        self.assertEqual(after2["idle_main_history"][-1], False)


class BurnRateTest(unittest.TestCase):
    def test_severity_table(self):
        self.assertEqual(LT.severity_for_class("ci-recurrence"), 3)
        self.assertEqual(LT.severity_for_class("isolation-leak"), 3)
        self.assertEqual(LT.severity_for_class("lost-commit"), 3)
        self.assertEqual(LT.severity_for_class("claim-without-evidence"), 2)
        self.assertEqual(LT.severity_for_class("purify-collision"), 2)
        self.assertEqual(LT.severity_for_class("recurring-unhandled:timeout"), 2)
        self.assertEqual(LT.severity_for_class("recurring-unhandled:event"), 1)
        self.assertEqual(LT.severity_for_class("recurring-unhandled:ci"), 1)
        self.assertEqual(LT.severity_for_class("idle-main"), 2)

    def test_burn_level_boundaries(self):
        # sev2 base: page needs short>=2/3 AND long>=2/10; ticket long>=3/10 or short>=1/3
        self.assertEqual(LT.burn_level(2, 2 / 3, 2 / 10), "critical")
        self.assertEqual(LT.burn_level(2, 2 / 3, 1 / 10), "warn")
        self.assertEqual(LT.burn_level(2, 1 / 3, 1 / 10), "warn")
        self.assertEqual(LT.burn_level(2, 0.0, 3 / 10), "warn")
        self.assertIsNone(LT.burn_level(2, 0.0, 2 / 10))
        self.assertIsNone(LT.burn_level(2, 0.0, 0.0))
        # sev3 halved: page short>=2/3 OR long>=4/10; ticket long>=2/10 or short>=1/3
        self.assertEqual(LT.burn_level(3, 2 / 3, 0.0), "critical")
        self.assertEqual(LT.burn_level(3, 0.0, 4 / 10), "critical")
        self.assertEqual(LT.burn_level(3, 0.0, 2 / 10), "warn")
        self.assertEqual(LT.burn_level(3, 1 / 3, 0.0), "warn")
        self.assertIsNone(LT.burn_level(3, 0.0, 1 / 10))
        # sev1 doubled: page short=3/3 AND long>=5/10; ticket long>=6/10 or short>=2/3
        self.assertEqual(LT.burn_level(1, 1.0, 5 / 10), "critical")
        self.assertEqual(LT.burn_level(1, 1.0, 4 / 10), "warn")
        self.assertEqual(LT.burn_level(1, 2 / 3, 5 / 10), "warn")
        self.assertIsNone(LT.burn_level(1, 1 / 3, 0.0))
        # actions defined for both levels
        self.assertTrue(LT.suggested_action_for_level("critical"))
        self.assertTrue(LT.suggested_action_for_level("warn"))


class WhitelistTest(unittest.TestCase):
    CASES = [
        # (classified_map_fragment, sid, expect_whitelisted, expect_era_only)
        ({"s1": ["era-archived-2026-11"]}, "s1", False, True),
        ({"s1": ["era-archived-2026-11", "era-archived-2026-12-early"]}, "s1", False, True),
        ({"s1": []}, "s1", False, False),
        ({}, "s1", False, False),
        ({"s1": ["intent-model"]}, "s1", True, False),
        ({"s1": ["era-archived-2026-11", "intent-model"]}, "s1", True, False),
        ({"s1": "intent-model"}, "s1", True, False),
        ({"s1": "era-archived-2026-11"}, "s1", False, True),
    ]

    def test_whitelist_classification_table(self):
        for cmap, sid, exp_w, exp_e in self.CASES:
            with self.subTest(sid=sid, cmap=cmap):
                self.assertEqual(RL.is_whitelisted(cmap, sid), exp_w)
                self.assertEqual(RL.is_era_only(cmap, sid), exp_e)

    def test_single_source_identity_and_parity(self):
        self.assertEqual(LT.ERA_NODE_PREFIX, RL.ERA_NODE_PREFIX)
        self.assertIs(LT.is_whitelisted, LT.rotation_list.is_whitelisted)
        self.assertIs(LT.is_era_only, LT.rotation_list.is_era_only)
        self.assertEqual(LT.is_whitelisted.__module__, "rotation_list")
        for cmap, sid, exp_w, exp_e in self.CASES:
            with self.subTest(sid=sid, cmap=cmap):
                self.assertEqual(LT.is_whitelisted(cmap, sid), exp_w)
                self.assertEqual(LT.is_era_only(cmap, sid), exp_e)


class RotationWhitelistIntegrationTest(unittest.TestCase):
    def test_rotation_population_whitelist(self):
        tmp = Path(tempfile.mkdtemp())
        mids = {"spec": "msg-spec-1", "era": "msg-era-1", "empty": "msg-empty-1", "mixed": "msg-mixed-1"}
        s = {k: sid8_of(v) for k, v in mids.items()}
        classified = {
            s["spec"]: ["intent-model"],
            s["era"]: ["era-archived-2026-11"],
            s["empty"]: [],
            s["mixed"]: ["era-archived-2026-11", "intent-model"],
        }
        repo = write_checkpoint(tmp / "repo", classified)
        oc_db = make_oc_db(tmp / "oc.db",
                           [("ses-rootfix", str(repo), None, None)],
                           [(mids["spec"], "ses-rootfix", "user", "驗證流程", 1735689600000),
                            (mids["era"], "ses-rootfix", "user", "驗證", 1735689601000),
                            (mids["empty"], "ses-rootfix", "user", "驗證", 1735689602000),
                            (mids["mixed"], "ses-rootfix", "user", "驗收", 1735689603000)])
        legacy_db = make_db(tmp / "legacy.db", [
            (s["spec"] + "legacy", "legacy", "2026-01-05T00:00:00Z", "驗證"),
            ("legacy01", "legacy", "2026-01-06T00:00:00Z", "驗證"),
        ])
        state_home = tmp / "statehome"
        with mock.patch.dict(os.environ, {"XDG_STATE_HOME": str(state_home)}), \
                mock.patch.object(RL, "OC_DB", oc_db), \
                mock.patch.object(RL, "LEGACY_DB", legacy_db), \
                mock.patch.object(sys, "argv", ["rotation-list.py", "--repo", str(repo)]):
            os.environ.pop("WS_SAID_DB_PATH", None)
            os.environ.pop("WS_SAID_DB", None)
            with contextlib.redirect_stdout(io.StringIO()):
                rc = RL.main()
        self.assertEqual(rc, 0)
        payload = json.loads((state_home / "opencode" / "work-system" / "rotation-next.json").read_text(encoding="utf-8"))
        ids = {i["id"] for i in payload["items"]}
        self.assertEqual(ids, {sid8_of("msg-spec-1"), sid8_of("msg-mixed-1")})  # era-only + empty excluded, mixed admitted
        self.assertEqual(payload["subset_total"], 2)
        self.assertEqual(payload["era_excluded"], 1)
        self.assertEqual(payload["whitelisted_total"], 2)
        self.assertEqual(payload["isolated_total"], 4)
        self.assertEqual(payload["excluded_sessions"], [])  # no judgments registry -> unchanged
        self.assertEqual(payload["excluded_by_judgments"], 0)


class RotationJudgmentFilterTest(unittest.TestCase):
    def _run(self, tmp, judgments):
        mids = {"sister-sess": "msg-sist-1", "small-sess": "msg-smal-1", "prod-sess": "msg-prod-1"}
        classified = {sid8_of(m): ["intent-model"] for m in mids.values()}
        repo = write_checkpoint(tmp / "repo", classified)
        oc_db = make_oc_db(tmp / "oc.db",
                           [(sess, str(repo), None, None) for sess in mids],
                           [(mid, sess, "user", "驗證", 1735689600000 + i * 1000)
                            for i, (sess, mid) in enumerate(mids.items())])
        state_home = tmp / "statehome"
        if judgments is not None:
            jd = state_home / "opencode" / "work-system"
            jd.mkdir(parents=True, exist_ok=True)
            (jd / "rotation-judgments.json").write_text(json.dumps(judgments), encoding="utf-8")
        with mock.patch.dict(os.environ, {"XDG_STATE_HOME": str(state_home)}), \
                mock.patch.object(RL, "OC_DB", oc_db), \
                mock.patch.object(RL, "LEGACY_DB", tmp / "no-legacy.db"), \
                mock.patch.object(sys, "argv", ["rotation-list.py", "--repo", str(repo)]):
            os.environ.pop("WS_SAID_DB_PATH", None)
            os.environ.pop("WS_SAID_DB", None)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = RL.main()
        sdir = state_home / "opencode" / "work-system"
        payload = json.loads((sdir / "rotation-next.json").read_text(encoding="utf-8"))
        state = json.loads((sdir / "rotation-state.json").read_text(encoding="utf-8"))
        return rc, payload, state, out.getvalue()

    def test_excluded_hits_and_small_sample_not_excluded(self):
        judgments = {"sister-sess": {"product": 1, "sister": 9},
                     "small-sess": {"product": 0, "sister": 4},
                     "prod-sess": {"product": 9, "sister": 1}}
        rc, payload, state, out = self._run(Path(tempfile.mkdtemp()), judgments)
        self.assertEqual(rc, 0)
        self.assertEqual({i["id"] for i in payload["items"]}, {sid8_of("msg-smal-1"), sid8_of("msg-prod-1")})
        self.assertEqual(payload["excluded_sessions"], ["sister-sess"])
        self.assertEqual(payload["excluded_by_judgments"], 1)
        self.assertEqual(state["excluded_sessions"], ["sister-sess"])
        self.assertIn("excluded_by_judgments=1", out)

    def test_no_judgments_file_behavior_unchanged(self):
        rc, payload, state, _ = self._run(Path(tempfile.mkdtemp()), None)
        self.assertEqual(rc, 0)
        self.assertEqual({i["id"] for i in payload["items"]}, {sid8_of("msg-sist-1"), sid8_of("msg-smal-1"), sid8_of("msg-prod-1")})
        self.assertEqual(payload["excluded_sessions"], [])
        self.assertEqual(payload["excluded_by_judgments"], 0)
        self.assertEqual(state["excluded_sessions"], [])

    def test_judgment_rule_table_unit(self):
        self.assertEqual(RL.excluded_sessions_from_judgments({"a": {"product": 21, "sister": 79}}), set())
        self.assertEqual(RL.excluded_sessions_from_judgments({"a": {"product": 1, "sister": 4}}), {"a"})
        self.assertEqual(RL.excluded_sessions_from_judgments({"a": {"product": 0, "sister": 4}}), set())
        self.assertEqual(RL.excluded_sessions_from_judgments({"a": {"product": "x", "sister": 9}}), set())
        self.assertEqual(RL.excluded_sessions_from_judgments(None), set())
        self.assertEqual(RL.excluded_sessions_from_judgments({"a": "junk"}), set())


class BoardSnapshotIsolationTest(unittest.TestCase):
    def _fixtures(self, tmp: Path):
        repo = tmp / "proj" / "repo"
        repo.mkdir(parents=True)
        root = "ses-rootfix9"
        mid1, mid2 = "msg-board-1", "msg-board-2"
        oc_db = make_oc_db(tmp / "oc.db", [
            (root, str(repo), None, None),
            ("ses-childfix9", str(repo), root, None),
            ("ses-forkfix9", str(repo), None, root),
        ], [
            (mid1, root, "user", "hello world", 1735689600000),
            (mid2, root, "user", "second prompt", 1735689601000),
            ("msg-child-1", "ses-childfix9", "user", "child prompt", 1735689602000),
            ("msg-fork-1", "ses-forkfix9", "user", "fork prompt", 1735689603000),
        ])
        s1 = sid8_of(mid1)
        legacy_db = make_db(tmp / "proj" / "cp-lab" / "docs" / "said" / "said.db", [
            (s1 + "legacy", "legacy-sess", "2026-01-01T00:00:00Z", "x"),
            ("bbbb2222legacy", "legacy-sess", "2026-01-02T00:00:00Z", "x"),
            ("cccc3333legacy", "intruder-sess", "2026-01-03T00:00:00Z", "x"),
        ])
        return repo, oc_db, legacy_db, s1

    def test_said_counts_isolation_and_dedup(self):
        tmp = Path(tempfile.mkdtemp())
        repo, oc_db, _, s1 = self._fixtures(tmp)
        with mock.patch.dict(os.environ, {"WS_OPENCODE_DB": str(oc_db)}):
            os.environ.pop("WS_SAID_DB_PATH", None)
            os.environ.pop("WS_SAID_DB", None)
            counts = BS.said_counts(repo, {s1, "bbbb2222"})
        # direct root msgs (2) + legacy classified bbbb (1); child/fork excluded, cccc excluded, s1 legacy dup deduped
        self.assertEqual(counts["said_distinct_total"], 3)
        self.assertEqual(dict(counts["said_top_sessions"]), {"ses-rootfix9": 2, "legacy-sess": 1})

    def test_said_counts_empty_classified_excludes_legacy(self):
        tmp = Path(tempfile.mkdtemp())
        repo, oc_db, _, _s1 = self._fixtures(tmp)
        with mock.patch.dict(os.environ, {"WS_OPENCODE_DB": str(oc_db)}):
            os.environ.pop("WS_SAID_DB_PATH", None)
            os.environ.pop("WS_SAID_DB", None)
            counts = BS.said_counts(repo, set())
        self.assertEqual(counts["said_distinct_total"], 2)  # direct only, fail-closed for legacy
        self.assertEqual(dict(counts["said_top_sessions"]), {"ses-rootfix9": 2})


if __name__ == "__main__":
    unittest.main(verbosity=2)

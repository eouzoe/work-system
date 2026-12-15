#!/usr/bin/env python3
"""Read-only ops-loop trigger evaluation (169 impl, Phase A; isolation fix 169 impl-fix;
G1 whitelist fix 169 impl-fix2).

Reads checkpoint.json + board-snapshot-independent state + dual said.db (mode=ro).
Said population uses per-project isolation parity with plugin doctor_counts:
state DB counted in full; legacy (shared) DB counted only for sids already
classified into this board. Classified-population counts (legacy included)
additionally apply the G1 whitelist (report 199): attributed nodes must
contain at least one non-era node (see ERA_NODE_PREFIX); era-only counts are
reported separately as era_excluded. Trigger judgments are unchanged: the
product-unclassified term stays on the state-DB isolation caliber.
CI surface (169 impl-fix): latest completed nightly run of CI_NIGHTLY_REPO is
queried read-only via `gh api` and compared against ci_nightly_baseline in
loop-baseline.json; a new completed run with conclusion=failure joins the
event trigger (URL in detail), success only advances the baseline, and any
gh failure is an explicit SKIP (never silently ok). Ordering (pr-197):
loop-triggers.json is written+fsynced BEFORE the CI baseline advances, so a
crash between the two duplicates the event on the next run instead of
losing it; non-failure conclusions advance the baseline without triggering,
recorded as disposition in the event detail. Escalations (169 impl-fix;
Google SRE multiwindow burn-rate form, workbook ch.5, windows counted in
events): short = last 3, long = last 10 (nightly runs for ci-recurrence,
evaluations for recurring-unhandled); burn_short/burn_long are the failure
(or hit) fractions. Page (critical) at sev2: burn_short>=2/3 and
burn_long>=2/10; ticket (warn): burn_long>=3/10 or burn_short>=1/3. Severity
adjusts thresholds: sev3 page = short>=2/3 or long>=4/10, ticket =
long>=2/10 or short>=1/3; sev1 page = short=3/3 and long>=5/10, ticket =
long>=6/10 or short>=2/3 (timeout surface sev2, other recurring sev1).
Level-triggered: burns recompute from persisted windows/counts each run,
so entries persist until successes slide the windows down; ci_recurrence_
count persists the long-window failure count (gh skip leaves it untouched).
Successes entering the short window decay the level naturally. Idle-main
surface: ready work present while plan-rebuild-141 holds no taken stage for
>500 seq (first_seen seq persisted in baseline) escalates at severity 2
through the same dual-window shape; any main-session take resets it.
Writes ONLY state-dir files (loop-baseline.json / loop-triggers.json).
Never opens orders, never writes board state.
"""
import argparse
import json
import os
import sqlite3
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

STATE_DB = Path.home() / ".local/state/opencode/work-system/said/work-system-rust-47668915d087.db"
LEGACY_DB = Path("/home/eouzoe/src/active/cp-lab/docs/said/said.db")
SAID_INCREMENT_THRESHOLD = 50
TIMEOUT_DAYS = 7
PRODUCT_UNCLASSIFIED_THRESHOLD = 20
# G1 whitelist single source of truth (169 impl-fix2, 201 review pr-192):
# rotation-list.py defines ERA_NODE_PREFIX / is_whitelisted / is_era_only;
# this module loads that module so the copies cannot drift (identity is
# test-guarded in scripts/test_loop_scripts.py).
def _load_rotation_list():
    import importlib.util

    path = Path(__file__).resolve().with_name("rotation-list.py")
    spec = importlib.util.spec_from_file_location("rotation_list", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


rotation_list = _load_rotation_list()
ERA_NODE_PREFIX = rotation_list.ERA_NODE_PREFIX
is_whitelisted = rotation_list.is_whitelisted
is_era_only = rotation_list.is_era_only
CI_NIGHTLY_REPO = "eouzoe/work-system-ts"
CI_NIGHTLY_BRANCH = "nightly"
SEVERITY_BY_CLASS = {
    "ci-recurrence": 3,
    "isolation-leak": 3,
    "lost-commit": 3,
    "claim-without-evidence": 2,
    "purify-collision": 2,
    "recurring-unhandled": 1,
    "idle-main": 2,
}


def severity_for_class(cls: str) -> int:
    if cls == "recurring-unhandled:timeout":
        return 2
    if cls.startswith("recurring-unhandled"):
        return 1
    return SEVERITY_BY_CLASS.get(cls, 1)


def burn_level(severity: int, burn_short: float, burn_long: float) -> str | None:
    # Google SRE multiwindow burn-rate shape (workbook ch.5), windows counted
    # in events (low-traffic domain): short = last 3, long = last 10.
    # Page = critical, ticket = warn. Severity adjusts the thresholds:
    # sev3 halved (page also fires on the long window alone), sev1 doubled.
    if severity >= 3:
        if burn_short >= 2 / 3 or burn_long >= 4 / 10:
            return "critical"
        if burn_long >= 2 / 10 or burn_short >= 1 / 3:
            return "warn"
    elif severity <= 1:
        if burn_short >= 1.0 and burn_long >= 5 / 10:
            return "critical"
        if burn_long >= 6 / 10 or burn_short >= 2 / 3:
            return "warn"
    else:
        if burn_short >= 2 / 3 and burn_long >= 2 / 10:
            return "critical"
        if burn_long >= 3 / 10 or burn_short >= 1 / 3:
            return "warn"
    return None


def suggested_action_for_level(level: str | None) -> str:
    return {"warn": "expedite candidate",
            "critical": "same-round mechanism/P0"}.get(level or "", "")


def _escalation_entry(cls, n_long, burn_short, burn_long, extra=None):
    if n_long is None or n_long < 1:
        return None
    severity = severity_for_class(cls)
    level = burn_level(severity, burn_short, burn_long)
    if level is None:
        return None
    entry = {
        "class": cls, "severity": severity, "n": n_long, "count": n_long,
        "burn_short": round(float(burn_short), 4), "burn_long": round(float(burn_long), 4),
        "level": level, "suggested_action": suggested_action_for_level(level),
    }
    if extra:
        entry.update(extra)
    return entry


def state_dir() -> Path:
    base = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state"))
    return base / "opencode" / "work-system"


def said_population(classified: set[str]) -> dict[str, set[str]]:
    # Isolation parity with plugin doctor_counts / board-snapshot.py: state DB
    # is per-project (count all); legacy DB is shared across projects (count
    # only sids already classified into this board). Dedup by substr(id,1,8).
    env_override = os.environ.get("WS_SAID_DB_PATH") or os.environ.get("WS_SAID_DB")
    state_ids: set[str] = set()
    legacy_ids: set[str] = set()
    for db, is_state in ((STATE_DB, True), (LEGACY_DB, False)):
        path = Path(env_override) if (is_state and env_override) else db
        if not Path(path).exists():
            continue
        con = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
        try:
            for (sid,) in con.execute("select substr(id,1,8) from said"):
                if not is_state and sid not in classified:
                    continue
                (state_ids if is_state else legacy_ids).add(sid)
        finally:
            con.close()
    return {"union": state_ids | legacy_ids, "state": state_ids, "legacy_included": legacy_ids}


def query_recent_completed_nightly(limit: int = 10) -> tuple[list[dict] | None, str]:
    # Read-only gh api query. Returns (completed nightly runs newest-first, "")
    # or (None, skip_reason). Callers must surface the skip explicitly.
    url = f"repos/{CI_NIGHTLY_REPO}/actions/runs?branch={CI_NIGHTLY_BRANCH}&status=completed&per_page={max(1, int(limit))}"
    try:
        r = subprocess.run(["gh", "api", url], capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.SubprocessError) as e:
        return None, f"gh unavailable: {e}"
    if r.returncode != 0:
        return None, f"gh api failed (exit {r.returncode}): {(r.stderr or '').strip()[:200]}"
    try:
        data = json.loads(r.stdout)
    except ValueError:
        return None, "gh api returned invalid JSON"
    runs = [
        {"run_id": run.get("id"), "sha": run.get("head_sha"),
         "conclusion": run.get("conclusion"), "url": run.get("html_url")}
        for run in data.get("workflow_runs") or []
        if run.get("head_branch") == CI_NIGHTLY_BRANCH and run.get("status") == "completed"
    ]
    if not runs:
        return None, "no completed nightly run returned by gh api"
    return runs, ""


def query_latest_completed_nightly() -> tuple[dict | None, str]:
    runs, reason = query_recent_completed_nightly(10)
    if runs is None:
        return None, reason
    return runs[0], ""


def _write_json_fsync(path: Path, payload: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(json.dumps(payload, ensure_ascii=False, indent=1))
        f.flush()
        os.fsync(f.fileno())


def main() -> int:
    ap = argparse.ArgumentParser(description="Evaluate ops-loop triggers (read-only; never opens orders)")
    ap.add_argument("--repo", default=str(Path(__file__).resolve().parent.parent))
    ap.add_argument("--reset-baseline", action="store_true", help="re-baseline after a scan round completes")
    args = ap.parse_args()

    repo = Path(args.repo)
    ckpt = json.loads((repo / ".work-system-rust" / "checkpoint.json").read_text(encoding="utf-8"))
    seq = int(ckpt.get("seq", 0))
    intent = ckpt.get("intent", {}) if isinstance(ckpt.get("intent"), dict) else {}
    classified_map = intent.get("classified") if isinstance(intent.get("classified"), dict) else {}
    classified_count = len(classified_map)
    debts = ckpt.get("gate_debts") if isinstance(ckpt.get("gate_debts"), list) else []
    debts_open = len([d for d in debts if isinstance(d, dict) and not d.get("settled")])
    publish_state = (((ckpt.get("orders") or {}).get("141") or {}).get("stages") or {}).get("publish", {}).get("state")

    classified_set = set(classified_map.keys())
    pop = said_population(classified_set)

    # Product-domain unclassified under isolation: sids in the isolated
    # population (state DB in full + legacy DB classified-only) that are not
    # classified into this board. Legacy contributes 0 by construction; the
    # legacy term is kept explicit as a consistency check below. This caliber
    # is unchanged by the G1 whitelist (state-DB caliber untouched), so the
    # existing judgment terms below are unaffected (the CI surface joins the
    # event trigger separately). The whitelist applies to the
    # classified-population (legacy) counts reported alongside.
    product_unclassified = len(pop["union"] - classified_set)
    state_unclassified = len(pop["state"] - classified_set)
    legacy_consistent = pop["legacy_included"] <= classified_set
    era_excluded = sum(1 for sid in pop["union"] if is_era_only(classified_map, sid))
    legacy_whitelisted_included = sum(1 for sid in pop["legacy_included"] if is_whitelisted(classified_map, sid))
    whitelisted_total = sum(1 for sid in pop["union"] if is_whitelisted(classified_map, sid))

    sdir = state_dir()
    sdir.mkdir(parents=True, exist_ok=True)
    baseline_path = sdir / "loop-baseline.json"
    baseline = None
    if baseline_path.exists() and not args.reset_baseline:
        try:
            baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (ValueError, TypeError):
            baseline = None

    now = datetime.now(timezone.utc)
    def age_days(b: dict | None) -> float | None:
        if not b or not b.get("scanned_at"):
            return None
        try:
            t = datetime.fromisoformat(str(b["scanned_at"]).replace("Z", "+00:00"))
        except ValueError:
            return None
        return (now - t).total_seconds() / 86400.0

    if baseline is None:
        baseline = {
            "classified": classified_count,
            "gate_debts_open": debts_open,
            "scanned_at": now.isoformat().replace("+00:00", "Z"),
            "seq": seq,
        }
        _write_json_fsync(baseline_path, baseline)
        base_age = 0.0
        said_delta = 0
        debts_delta = 0
        baseline_origin = "created"
    else:
        base_age = age_days(baseline) or 0.0
        said_delta = classified_count - int(baseline.get("classified", classified_count))
        debts_delta = debts_open - int(baseline.get("gate_debts_open", debts_open))
        baseline_origin = "existing"

    # CI nightly surface: compare latest completed run against baseline.
    # New failure run -> ci_hit (joins event trigger, URL in detail). Success
    # (or any non-failure conclusion) -> baseline advance only, recorded in
    # detail disposition. gh failure -> explicit skip; baseline ci untouched.
    # Ordering (201 review pr-197): the pending baseline advance is applied
    # only AFTER loop-triggers.json is written+fsynced below, so a crash in
    # between re-detects (duplicates) the event instead of losing it.
    ci_runs, ci_skip_reason = query_recent_completed_nightly(10)
    ci_latest = ci_runs[0] if ci_runs else None
    ci_hit = False
    pending_ci_baseline = None
    ci_recurrence_count = None
    ci_streak_run_ids: list = []
    ci_window_failure_run_ids: list = []
    ci_burn_short = None
    ci_burn_long = None
    if ci_runs:
        ci_window_failure_run_ids = [r["run_id"] for r in ci_runs if r["conclusion"] == "failure"]
        for r in ci_runs:
            if r["conclusion"] == "failure":
                ci_streak_run_ids.append(r["run_id"])
            else:
                break
        ci_recurrence_count = len(ci_streak_run_ids)
        ci_burn_short = sum(1 for r in ci_runs[:3] if r["conclusion"] == "failure") / 3
        ci_burn_long = len(ci_window_failure_run_ids) / 10
    prev_ci_recurrence_count = baseline.get("ci_recurrence_count") if isinstance(baseline.get("ci_recurrence_count"), int) else 0
    ci_first_seen = baseline.get("ci_recurrence_first_seen") if isinstance(baseline.get("ci_recurrence_first_seen"), dict) else None
    ci_age_days = 0.0
    ci_age_source = "unavailable"
    if ci_recurrence_count is not None:
        if ci_recurrence_count == 0:
            ci_first_seen = None
        elif not prev_ci_recurrence_count or ci_first_seen is None:
            ci_first_seen = {
                "run_id": ci_streak_run_ids[-1] if ci_streak_run_ids else None,
                "seq": seq,
                "at": now.isoformat().replace("+00:00", "Z"),
            }
        if ci_first_seen:
            parsed = None
            if ci_first_seen.get("at"):
                try:
                    parsed = datetime.fromisoformat(str(ci_first_seen["at"]).replace("Z", "+00:00"))
                except ValueError:
                    parsed = None
            if parsed is not None:
                ci_age_days = max(0.0, (now - parsed).total_seconds() / 86400)
                ci_age_source = "first_seen_at"
            elif isinstance(ci_first_seen.get("seq"), int):
                ci_age_days = max(0, (seq - ci_first_seen["seq"]) / 500)
                ci_age_source = "seq_diff_approx"
    baseline_ci = baseline.get("ci_nightly_baseline") if isinstance(baseline.get("ci_nightly_baseline"), dict) else None
    baseline_ci_run_id = baseline_ci.get("run_id") if baseline_ci else None
    if ci_latest is None:
        ci_detail = {"hit": False, "skipped": True, "reason": ci_skip_reason,
                     "disposition": "skip", "baseline_run_id": baseline_ci_run_id,
                     "recurrence_count": None, "recurrence_failure_run_ids": [],
                     "window_failure_count": None, "burn_short": None, "burn_long": None}
    else:
        if baseline_origin == "created":
            ci_reason = "baseline established this run"
            ci_disposition = "baseline-established"
        elif baseline_ci_run_id == ci_latest["run_id"]:
            ci_reason = "no new completed nightly run"
            ci_disposition = "no-new-run"
        elif ci_latest["conclusion"] == "failure":
            ci_hit = True
            ci_reason = "new completed nightly run (failure)"
            ci_disposition = "trigger-failure"
        else:
            ci_reason = f"new completed nightly run ({ci_latest['conclusion']})"
            ci_disposition = "advance-baseline-no-trigger"
        ci_detail = {
            "hit": ci_hit, "skipped": False, "reason": ci_reason,
            "disposition": ci_disposition,
            "run_id": ci_latest["run_id"], "head_sha": ci_latest["sha"],
            "conclusion": ci_latest["conclusion"], "url": ci_latest["url"],
            "baseline_run_id": baseline_ci_run_id,
            "recurrence_count": ci_recurrence_count,
            "recurrence_failure_run_ids": ci_streak_run_ids,
            "window_failure_count": len(ci_window_failure_run_ids),
            "burn_short": ci_burn_short, "burn_long": ci_burn_long,
        }
        if baseline_ci_run_id != ci_latest["run_id"]:
            pending_ci_baseline = {
                "sha": ci_latest["sha"], "conclusion": ci_latest["conclusion"],
                "run_id": ci_latest["run_id"],
            }

    # Escalations (169 impl-fix): repeated failures that keep not being acted
    # on surface as first-class entries, not just another red trigger line.
    # Level-triggered: recomputed from persisted counts/first_seen on every
    # evaluation (gh reachable), so warn/critical entries persist across
    # no-new-run evaluations until the streak resets to 0.
    escalations: list[dict] = []
    if ci_latest is not None and ci_runs:
        entry = _escalation_entry("ci-recurrence", len(ci_window_failure_run_ids),
                                  ci_burn_short, ci_burn_long, {
            "first_seen_run": ci_streak_run_ids[-1] if ci_streak_run_ids else None,
            "first_seen_seq": (ci_first_seen or {}).get("seq"),
            "failure_run_ids": ci_streak_run_ids,
            "window_failure_run_ids": ci_window_failure_run_ids,
        })
        if entry is not None:
            escalations.append(entry)

    triggers = {
        "freeze": {"hit": publish_state == "archived", "detail": f"141 publish state={publish_state}"},
        "said_increment": {
            "hit": said_delta >= SAID_INCREMENT_THRESHOLD,
            "delta": said_delta,
            "threshold": SAID_INCREMENT_THRESHOLD,
        },
        "timeout": {"hit": base_age >= TIMEOUT_DAYS, "age_days": round(base_age, 2), "threshold_days": TIMEOUT_DAYS},
        "event": {
            "hit": (debts_delta != 0) or (product_unclassified > PRODUCT_UNCLASSIFIED_THRESHOLD) or ci_hit,
            "gate_debts_open": debts_open,
            "gate_debts_delta_vs_baseline": debts_delta,
            "product_unclassified": product_unclassified,
            "product_threshold": PRODUCT_UNCLASSIFIED_THRESHOLD,
            "state_unclassified": state_unclassified,
            "legacy_classified_included": legacy_whitelisted_included,
            "legacy_isolated_included": len(pop["legacy_included"]),
            "legacy_classified_consistent": legacy_consistent,
            "era_excluded": era_excluded,
            "whitelisted_total": whitelisted_total,
            "era_node_prefix": ERA_NODE_PREFIX,
            "ci_nightly": ci_detail,
            "isolated_total": len(pop["union"]),
        },
    }
    cur_hits = {
        "freeze": triggers["freeze"]["hit"],
        "said": triggers["said_increment"]["hit"],
        "timeout": triggers["timeout"]["hit"],
        "event": triggers["event"]["hit"],
        "ci": ci_hit,
    }
    streaks_prev = baseline.get("trigger_hit_streaks") if isinstance(baseline.get("trigger_hit_streaks"), dict) else {}
    since_prev = baseline.get("trigger_streak_since_seq") if isinstance(baseline.get("trigger_streak_since_seq"), dict) else {}
    history_prev = baseline.get("trigger_hit_history") if isinstance(baseline.get("trigger_hit_history"), dict) else {}
    new_streaks: dict[str, int] = {}
    new_since: dict[str, int] = {}
    new_history: dict[str, list] = {}
    for name, hit in cur_hits.items():
        if hit:
            count = int(streaks_prev.get(name, 0)) + 1
            new_streaks[name] = count
            new_since[name] = int(since_prev[name]) if count > 1 and name in since_prev else seq
        hist = list(history_prev.get(name) or [])[-9:] + [bool(hit)]
        new_history[name] = hist
        short_hits = sum(1 for h in hist[-3:] if h)
        long_hits = sum(1 for h in hist if h)
        entry = _escalation_entry(
            f"recurring-unhandled:{name}", long_hits, short_hits / 3, long_hits / 10,
            {"first_seen_run": None,
             "first_seen_seq": new_since.get(name, since_prev.get(name))})
        if entry is not None:
            escalations.append(entry)

    all_stages = [s for o in (ckpt.get("orders") or {}).values() if isinstance(o, dict)
                  for s in ((o.get("stages") or {}).values()) if isinstance(s, dict)]
    ready_count = sum(1 for s in all_stages if s.get("state") == "ready")
    main_taken = any(s.get("state") == "taken" and s.get("owner") == "plan-rebuild-141" for s in all_stages)
    idle_now = ready_count > 0 and not main_taken
    idle_first_seen = baseline.get("idle_main_first_seen_seq") if isinstance(baseline.get("idle_main_first_seen_seq"), int) else None
    if idle_now and idle_first_seen is None:
        idle_first_seen = seq
    if not idle_now:
        idle_first_seen = None
    idle_hist = list(baseline.get("idle_main_history") or [])[-9:] + [bool(idle_now)]
    if idle_now and idle_first_seen is not None and (seq - idle_first_seen) > 500:
        idle_entry = _escalation_entry(
            "idle-main", sum(1 for h in idle_hist if h),
            sum(1 for h in idle_hist[-3:] if h) / 3, sum(1 for h in idle_hist if h) / 10,
            {"first_seen_run": None, "first_seen_seq": idle_first_seen,
             "ready_count": ready_count})
        if idle_entry is not None:
            escalations.append(idle_entry)

    result = {
        "evaluated_at": now.isoformat().replace("+00:00", "Z"),
        "seq": seq,
        "baseline_origin": baseline_origin,
        "baseline": baseline,
        "triggers": triggers,
    }
    if escalations:
        result["escalations"] = escalations
    _write_json_fsync(sdir / "loop-triggers.json", result)
    if pending_ci_baseline is not None:
        baseline["ci_nightly_baseline"] = pending_ci_baseline
    if ci_recurrence_count is not None:
        baseline["ci_recurrence_count"] = len(ci_window_failure_run_ids)
        if ci_first_seen is None:
            baseline.pop("ci_recurrence_first_seen", None)
        else:
            baseline["ci_recurrence_first_seen"] = ci_first_seen
    baseline["trigger_hits_prev"] = cur_hits
    baseline["trigger_hit_streaks"] = new_streaks
    baseline["trigger_streak_since_seq"] = new_since
    baseline["trigger_hit_history"] = new_history
    if idle_first_seen is None:
        baseline.pop("idle_main_first_seen_seq", None)
    else:
        baseline["idle_main_first_seen_seq"] = idle_first_seen
    baseline["idle_main_history"] = idle_hist
    _write_json_fsync(baseline_path, baseline)
    for name, t in triggers.items():
        print(f"{name}: {'TRIGGERED' if t['hit'] else 'ok'} {t}")
    for esc in escalations:
        print(f"ESCALATION class={esc['class']} level={esc.get('level')} "
              f"burn_short={esc.get('burn_short')} burn_long={esc.get('burn_long')} "
              f"severity={esc.get('severity')} n={esc.get('n')} "
              f"count={esc['count']} first_seen_run={esc.get('first_seen_run')} "
              f"first_seen_seq={esc.get('first_seen_seq')} action={esc.get('suggested_action')}")
    if ci_detail.get("skipped"):
        print(f"ci_nightly: SKIP {ci_detail.get('reason')}")
        print(f"ci_recurrence: SKIP {ci_detail.get('reason')}")
    else:
        print(f"ci_nightly: {'TRIGGERED' if ci_hit else 'ok'} run_id={ci_detail.get('run_id')} "
              f"conclusion={ci_detail.get('conclusion')} url={ci_detail.get('url')} reason={ci_detail.get('reason')}")
    print(f"loop-triggers.json written; baseline_origin={baseline_origin}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

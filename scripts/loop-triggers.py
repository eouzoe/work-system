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
Writes ONLY state-dir files (loop-baseline.json / loop-triggers.json).
Never opens orders, never writes board state.
"""
import argparse
import json
import os
import sqlite3
import sys
from datetime import datetime, timezone
from pathlib import Path

STATE_DB = Path.home() / ".local/state/opencode/work-system/said/work-system-rust-47668915d087.db"
LEGACY_DB = Path("/home/eouzoe/src/active/cp-lab/docs/said/said.db")
SAID_INCREMENT_THRESHOLD = 50
TIMEOUT_DAYS = 7
PRODUCT_UNCLASSIFIED_THRESHOLD = 20
# G1 whitelist maintenance point (report 199), same constant as rotation-list.py:
# era-bucket nodes sealed in bulk carry this prefix; saids attributed only to
# such nodes are excluded from classified-population counts (era_excluded).
ERA_NODE_PREFIX = "era-archived-"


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

    def attributed_nodes(sid: str) -> list[str]:
        raw = classified_map.get(sid)
        if isinstance(raw, str):
            return [raw]
        if isinstance(raw, list):
            return [str(n) for n in raw]
        return []

    def is_whitelisted(sid: str) -> bool:
        return any(not n.startswith(ERA_NODE_PREFIX) for n in attributed_nodes(sid))

    def is_era_only(sid: str) -> bool:
        nodes = attributed_nodes(sid)
        return bool(nodes) and all(n.startswith(ERA_NODE_PREFIX) for n in nodes)

    # Product-domain unclassified under isolation: sids in the isolated
    # population (state DB in full + legacy DB classified-only) that are not
    # classified into this board. Legacy contributes 0 by construction; the
    # legacy term is kept explicit as a consistency check below. This caliber
    # is unchanged by the G1 whitelist (state-DB caliber untouched), so the
    # four trigger judgments below are unaffected. The whitelist applies to
    # the classified-population (legacy) counts reported alongside.
    product_unclassified = len(pop["union"] - classified_set)
    state_unclassified = len(pop["state"] - classified_set)
    legacy_consistent = pop["legacy_included"] <= classified_set
    era_excluded = sum(1 for sid in pop["union"] if is_era_only(sid))
    legacy_whitelisted_included = sum(1 for sid in pop["legacy_included"] if is_whitelisted(sid))
    whitelisted_total = sum(1 for sid in pop["union"] if is_whitelisted(sid))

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
        baseline_path.write_text(json.dumps(baseline, ensure_ascii=False, indent=1), encoding="utf-8")
        base_age = 0.0
        said_delta = 0
        debts_delta = 0
        baseline_origin = "created"
    else:
        base_age = age_days(baseline) or 0.0
        said_delta = classified_count - int(baseline.get("classified", classified_count))
        debts_delta = debts_open - int(baseline.get("gate_debts_open", debts_open))
        baseline_origin = "existing"

    triggers = {
        "freeze": {"hit": publish_state == "archived", "detail": f"141 publish state={publish_state}"},
        "said_increment": {
            "hit": said_delta >= SAID_INCREMENT_THRESHOLD,
            "delta": said_delta,
            "threshold": SAID_INCREMENT_THRESHOLD,
        },
        "timeout": {"hit": base_age >= TIMEOUT_DAYS, "age_days": round(base_age, 2), "threshold_days": TIMEOUT_DAYS},
        "event": {
            "hit": (debts_delta != 0) or (product_unclassified > PRODUCT_UNCLASSIFIED_THRESHOLD),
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
            "isolated_total": len(pop["union"]),
        },
    }
    result = {
        "evaluated_at": now.isoformat().replace("+00:00", "Z"),
        "seq": seq,
        "baseline_origin": baseline_origin,
        "baseline": baseline,
        "triggers": triggers,
    }
    (sdir / "loop-triggers.json").write_text(json.dumps(result, ensure_ascii=False, indent=1), encoding="utf-8")
    for name, t in triggers.items():
        print(f"{name}: {'TRIGGERED' if t['hit'] else 'ok'} {t}")
    print(f"loop-triggers.json written; baseline_origin={baseline_origin}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

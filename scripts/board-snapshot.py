#!/usr/bin/env python3
import argparse
import json
import os
import re
import sqlite3
import subprocess
import sys
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

def state_db_for(repo: Path) -> Path:
    override = os.environ.get("WS_SAID_DB_PATH") or os.environ.get("WS_SAID_DB")
    if override:
        return Path(override)
    import hashlib

    base = re.sub(r"[^a-zA-Z0-9_-]", "-", repo.name)
    key = hashlib.sha256(str(repo).encode()).hexdigest()[:12]
    return Path.home() / ".local/state/opencode/work-system/said" / f"{base}-{key}.db"


STATE_DB = None  # resolved in said_counts(repo) to avoid import-time path binding


def legacy_db_for(repo: Path) -> Path:
    return repo.parent / "cp-lab" / "docs" / "said" / "said.db"
DEFAULT_OUT = Path.home() / ".local/state/opencode/work-system/board-snapshot.json"
STALE_SEQ_DELTA = 500


def said_counts(repo: Path, classified: set[str]) -> dict:
    # Isolation parity with plugin doctor_counts (169 impl-fix): state DB is
    # per-project (count all); legacy DB is shared across projects (count only
    # sids already classified into this board). Dedup by substr(id,1,8).
    import os

    ids: set[str] = set()
    sessions: Counter = Counter()
    env_override = os.environ.get("WS_SAID_DB_PATH") or os.environ.get("WS_SAID_DB")
    for db, is_state in ((state_db_for(repo), True), (legacy_db_for(repo), False)):
        path = Path(env_override) if (is_state and env_override) else db
        if not Path(path).exists():
            continue
        con = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
        try:
            for sid, sess in con.execute("select substr(id,1,8), session from said"):
                if not is_state and sid not in classified:
                    continue
                if sid in ids:
                    continue
                ids.add(sid)
                sessions[sess or ""] += 1
        finally:
            con.close()
    return {
        "said_distinct_total": len(ids),
        "said_top_sessions": sessions.most_common(8),
    }


def checks_presence(repo: Path, out_path: Path) -> dict:
    # Presence of each recurring check (169 impl-fix; report 205 S1 failure
    # mode: a check silently stops running while snapshots stay green).
    # Missing checks are reported explicitly as status=absent, never omitted.
    def iso(ts: float) -> str:
        return datetime.fromtimestamp(ts, tz=timezone.utc).isoformat().replace("+00:00", "Z")

    def file_check(path: Path) -> dict:
        if path.exists():
            try:
                mtime = iso(path.stat().st_mtime)
            except OSError:
                mtime = None
            return {"status": "present", "present": True, "mtime": mtime}
        return {"status": "absent", "present": False, "mtime": None}

    state_base = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state"))
    sdir = state_base / "opencode" / "work-system"

    timer_check = {"status": "absent", "present": False, "last_trigger": None, "source": None}
    try:
        r = subprocess.run(
            ["systemctl", "--user", "show", "board-snapshot.timer",
             "--property=LastTriggerUSec"],
            capture_output=True, text=True, timeout=10,
        )
        if r.returncode == 0:
            for line in r.stdout.splitlines():
                if line.startswith("LastTriggerUSec="):
                    val = line.split("=", 1)[1].strip()
                    if val and val not in ("never", "n/a", "-"):
                        timer_check = {"status": "present", "present": True,
                                       "last_trigger": val, "source": "systemctl"}
                    break
    except (OSError, subprocess.SubprocessError):
        pass
    if not timer_check["present"] and out_path.exists():
        try:
            timer_check = {"status": "present", "present": True,
                           "last_trigger": iso(out_path.stat().st_mtime),
                           "source": "snapshot_mtime"}
        except OSError:
            pass

    return {
        "loop_triggers": {**file_check(sdir / "loop-triggers.json"), "path": "loop-triggers.json"},
        "ci_green_check": {**file_check(repo / "scripts" / "ci-green-check.py"), "path": "scripts/ci-green-check.py"},
        "board_snapshot_timer": timer_check,
        "rotation_state": {**file_check(sdir / "rotation-state.json"), "path": "rotation-state.json"},
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Read-only board snapshot (never writes board state)")
    ap.add_argument("--repo", default=str(Path(__file__).resolve().parent.parent))
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    args = ap.parse_args()

    repo = Path(args.repo)
    ckpt_path = repo / ".work-system-rust" / "checkpoint.json"
    ckpt = json.loads(ckpt_path.read_text(encoding="utf-8"))
    seq = int(ckpt.get("seq", 0))
    orders = ckpt.get("orders", {})
    intent = ckpt.get("intent", {}) if isinstance(ckpt.get("intent", {}), dict) else {}
    classified = None
    classified_set: set[str] = set()
    for key in ("classified", "classified_said", "said_classifications"):
        if isinstance(intent.get(key), (dict, list)):
            classified = len(intent[key])
            classified_set = set(intent[key].keys()) if isinstance(intent[key], dict) else set(intent[key])
            break

    out_path = Path(args.out)
    prev_seq = None
    if out_path.exists():
        try:
            prev_seq = int(json.loads(out_path.read_text(encoding="utf-8")).get("seq", 0))
        except (ValueError, TypeError):
            prev_seq = None

    presence = checks_presence(repo, out_path)
    snapshot = {
        "seq": seq,
        "checks_presence": presence,
        "checks_present_count": sum(1 for c in presence.values() if c.get("present")),
        "orders_count": len(orders) if isinstance(orders, (dict, list)) else None,
        "gate_debts_open": len([d for d in ckpt.get("gate_debts", []) if isinstance(d, dict) and not d.get("settled")]) if isinstance(ckpt.get("gate_debts"), list) else None,
        "gate_debts_total": len(ckpt.get("gate_debts", [])) if isinstance(ckpt.get("gate_debts"), list) else None,
        "said_classified": classified,
        "stale": prev_seq is not None and (seq - prev_seq) > STALE_SEQ_DELTA,
        "prev_seq": prev_seq,
        **said_counts(repo, classified_set),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(snapshot, ensure_ascii=False, indent=1), encoding="utf-8")
    print(json.dumps(snapshot, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())

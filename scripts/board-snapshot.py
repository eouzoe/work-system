#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import sys
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

def opencode_db_for() -> Path:
    return Path(os.environ.get("WS_OPENCODE_DB") or (Path.home() / ".local/share/opencode/opencode.db"))


def direct_said_rows(repo: Path) -> list[tuple[str, str]]:
    # Plugin parity (177 impl-fix): root sessions for this repo directory,
    # user messages with text (data.text or a text part), sid8 derivation.
    db_path = opencode_db_for()
    if not db_path.exists():
        return []
    con = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        roots = [r[0] for r in con.execute(
            "select id from session_v2 where directory = ? and parent_id is null "
            "and fork_session_id is null", (str(repo),))]
        out: list[tuple[str, str]] = []
        seen: set[str] = set()
        for sid in roots:
            for mid, data in con.execute(
                    "select id, data from session_message where session_id = ? and type = 'user'",
                    (sid,)):
                has_text = False
                try:
                    has_text = bool(str(json.loads(data or "{}").get("text") or "").strip())
                except ValueError:
                    has_text = False
                if not has_text:
                    n = con.execute(
                        "select count(*) from session_part where message_id = ? and type = 'text'",
                        (mid,)).fetchone()[0]
                    has_text = n > 0
                if not has_text:
                    continue
                sid8 = hashlib.sha256(mid.encode()).hexdigest()[:8]
                if sid8 in seen:
                    continue
                seen.add(sid8)
                out.append((sid8, sid))
        return out
    finally:
        con.close()


def legacy_db_for(repo: Path) -> Path:
    return repo.parent / "cp-lab" / "docs" / "said" / "said.db"
DEFAULT_OUT = Path.home() / ".local/state/opencode/work-system/board-snapshot.json"
STALE_SEQ_DELTA = 500


def said_counts(repo: Path, classified: set[str]) -> dict:
    # Isolation parity with plugin doctor_counts (177 impl-fix): direct
    # opencode.db root user saids in full; legacy DB is shared across
    # projects (count only sids already classified into this board).
    # Dedup by sid8, direct rows first.
    ids: set[str] = set()
    sessions: Counter = Counter()
    for sid8, sess in direct_said_rows(repo):
        if sid8 in ids:
            continue
        ids.add(sid8)
        sessions[sess or ""] += 1
    legacy_path = legacy_db_for(repo)
    if legacy_path.exists():
        con = sqlite3.connect(f"file:{legacy_path}?mode=ro", uri=True)
        try:
            for sid, sess in con.execute("select substr(id,1,8), session from said"):
                if sid not in classified or sid in ids:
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

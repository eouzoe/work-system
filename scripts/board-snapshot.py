#!/usr/bin/env python3
import argparse
import json
import sqlite3
import sys
from collections import Counter
from pathlib import Path

STATE_DB = Path.home() / ".local/state/opencode/work-system/said/work-system-rust-47668915d087.db"
LEGACY_DB = Path("/home/eouzoe/src/active/cp-lab/docs/said/said.db")
DEFAULT_OUT = Path.home() / ".local/state/opencode/work-system/board-snapshot.json"
STALE_SEQ_DELTA = 500


def said_counts(classified: set[str]) -> dict:
    # Isolation parity with plugin doctor_counts (169 impl-fix): state DB is
    # per-project (count all); legacy DB is shared across projects (count only
    # sids already classified into this board). Dedup by substr(id,1,8).
    import os

    ids: set[str] = set()
    sessions: Counter = Counter()
    env_override = os.environ.get("WS_SAID_DB_PATH") or os.environ.get("WS_SAID_DB")
    for db, is_state in ((STATE_DB, True), (LEGACY_DB, False)):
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

    snapshot = {
        "seq": seq,
        "orders_count": len(orders) if isinstance(orders, (dict, list)) else None,
        "gate_debts_open": len([d for d in ckpt.get("gate_debts", []) if isinstance(d, dict) and not d.get("settled")]) if isinstance(ckpt.get("gate_debts"), list) else None,
        "gate_debts_total": len(ckpt.get("gate_debts", [])) if isinstance(ckpt.get("gate_debts"), list) else None,
        "said_classified": classified,
        "stale": prev_seq is not None and (seq - prev_seq) > STALE_SEQ_DELTA,
        "prev_seq": prev_seq,
        **said_counts(classified_set),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(snapshot, ensure_ascii=False, indent=1), encoding="utf-8")
    print(json.dumps(snapshot, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())

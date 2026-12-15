#!/usr/bin/env python3
"""Keyword-subset rotation sampler (169 impl, Phase A).

Extracts saids matching the explicit keyword list from dual said.db (mode=ro),
ordered by (at, id), and emits the next batch of N (default 39) to
state/rotation-next.json, advancing the rotation index in
state/rotation-state.json (wraps with epoch+1). Read-only re board.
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
KEYWORDS = ["形式化", "驗證", "契約", "流程", "工單", "驗收", "掃描", "重構", "優先級", "自動化"]


def state_dir() -> Path:
    base = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state"))
    return base / "opencode" / "work-system"


def main() -> int:
    ap = argparse.ArgumentParser(description="Emit next rotation batch from keyword subset (read-only)")
    ap.add_argument("--count", type=int, default=39)
    args = ap.parse_args()
    count = max(1, args.count)

    rows: dict[str, tuple[str, str, str]] = {}
    for db in (STATE_DB, LEGACY_DB):
        if not db.exists():
            continue
        con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
        try:
            for sid, sess, at, txt in con.execute("select substr(id,1,8), session, at, text from said"):
                if any(kw in (txt or "") for kw in KEYWORDS):
                    rows.setdefault(sid, (sess or "", at or "", txt or ""))
        finally:
            con.close()
    subset = sorted(rows.items(), key=lambda kv: (kv[1][1], kv[0]))

    sdir = state_dir()
    sdir.mkdir(parents=True, exist_ok=True)
    state_path = sdir / "rotation-state.json"
    state = {"next_index": 0, "epoch": 0, "updated_at": None}
    if state_path.exists():
        try:
            loaded = json.loads(state_path.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                state.update(loaded)
        except (ValueError, TypeError):
            pass

    total = len(subset)
    start = int(state.get("next_index", 0)) % max(total, 1) if total else 0
    epoch = int(state.get("epoch", 0))
    batch = subset[start:start + count] if total else []
    end = start + len(batch)
    wrapped = False
    next_index = end
    if total and end >= total:
        next_index = end - total
        epoch += 1
        wrapped = True

    now_iso = datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")
    payload = {
        "generated_at": now_iso,
        "epoch": epoch,
        "start": start,
        "returned": len(batch),
        "subset_total": total,
        "keywords": KEYWORDS,
        "items": [
            {"id": sid, "session": sess, "at": at, "text": txt.replace("\n", " ")[:200]}
            for sid, (sess, at, txt) in batch
        ],
    }
    (sdir / "rotation-next.json").write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    state_path.write_text(
        json.dumps({"next_index": next_index, "epoch": epoch, "updated_at": now_iso, "subset_total": total}, ensure_ascii=False, indent=1),
        encoding="utf-8",
    )
    print(f"rotation epoch={epoch} range=[{start},{end}) returned={len(batch)} subset_total={total} wrapped={wrapped}")
    print(f"rotation-next.json written (next_index={next_index})")
    return 0


if __name__ == "__main__":
    sys.exit(main())

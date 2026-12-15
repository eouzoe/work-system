#!/usr/bin/env python3
"""Session digest generator (177 impl, report 219 S5).

Read-only over opencode.db (harness-owned session store): for one session,
emit a digest JSON (message/part type counts, user hook said8 list derived
exactly as the plugin direct query does, start/end times, and an approximate
jj/git head derived from the session end time) to the state directory.
The digest is a derived view, never a new source of truth.
"""
import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path


def state_dir() -> Path:
    base = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state"))
    return base / "opencode" / "work-system"


def iso_ms(ms):
    if not isinstance(ms, (int, float)):
        return None
    return datetime.fromtimestamp(ms / 1000, tz=timezone.utc).isoformat().replace("+00:00", "Z")


def resolve_session(con, repo: str, only: str | None):
    if only:
        row = con.execute(
            "select id from session_v2 where id = ?", (only,)).fetchone()
        if row:
            return row[0]
        rows = [r[0] for r in con.execute(
            "select id from session_v2 where id like ? order by time_updated desc",
            (only + "%",))]
        if len(rows) == 1:
            return rows[0]
        print(f"session prefix {only!r} matched {len(rows)} sessions (need exact id)", file=sys.stderr)
        return None
    row = con.execute(
        "select id from session_v2 where directory = ? and parent_id is null "
        "and fork_session_id is null order by time_updated desc limit 1",
        (repo,)).fetchone()
    return row[0] if row else None


def main() -> int:
    ap = argparse.ArgumentParser(description="Emit session digest JSON from opencode.db (read-only)")
    ap.add_argument("--session", default=None, help="session id (or unique prefix); default: latest root session for --repo")
    ap.add_argument("--repo", default=str(Path(__file__).resolve().parent.parent))
    ap.add_argument("--db", default=os.environ.get("WS_OPENCODE_DB") or str(Path.home() / ".local/share/opencode/opencode.db"))
    ap.add_argument("--out", default=None, help="output path (default: state/session-digests/<session>.json)")
    args = ap.parse_args()

    repo = str(Path(args.repo).resolve())
    if not Path(args.db).exists():
        print(f"opencode db not found: {args.db}", file=sys.stderr)
        return 2
    con = sqlite3.connect(f"file:{args.db}?mode=ro", uri=True)
    try:
        sid = resolve_session(con, repo, args.session)
        if sid is None:
            print("no matching session", file=sys.stderr)
            return 2
        srow = con.execute(
            "select directory, time_created, time_updated from session_v2 where id = ?",
            (sid,)).fetchone()
        message_counts = dict(con.execute(
            "select type, count(*) from session_message where session_id = ? group by type",
            (sid,)).fetchall())
        part_counts = dict(con.execute(
            "select type, count(*) from session_part where session_id = ? group by type",
            (sid,)).fetchall())
        said8 = []
        for mid, data in con.execute(
                "select id, data from session_message where session_id = ? and type = 'user' "
                "order by time_created, id", (sid,)):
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
            if has_text:
                said8.append(hashlib.sha256(mid.encode()).hexdigest()[:8])
    finally:
        con.close()

    started_at = iso_ms(srow[1]) if srow else None
    ended_at = iso_ms(srow[2]) if srow else None
    jj_sha = None
    if ended_at:
        try:
            r = subprocess.run(
                ["git", "-C", repo, "log", "-1", f"--before={ended_at}", "--format=%H"],
                capture_output=True, text=True, timeout=30)
            if r.returncode == 0 and r.stdout.strip():
                jj_sha = r.stdout.strip()
        except (OSError, subprocess.SubprocessError):
            jj_sha = None

    digest = {
        "session_id": sid,
        "directory": srow[0] if srow else None,
        "started_at": started_at,
        "ended_at": ended_at,
        "message_counts": message_counts,
        "part_counts": part_counts,
        "user_messages": message_counts.get("user", 0),
        "assistant_messages": message_counts.get("assistant", 0),
        "tool_parts": part_counts.get("tool", 0),
        "reasoning_parts": part_counts.get("reasoning", 0),
        "said8": said8,
        "said_count": len(said8),
        "jj_head": {
            "sha": jj_sha,
            "derived": True,
            "method": "git log -1 --before=<session ended_at> (approximate; jj colocated git)",
            "before": ended_at,
        },
    }
    out_path = Path(args.out) if args.out else state_dir() / "session-digests" / f"{sid}.json"
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(digest, ensure_ascii=False, indent=1), encoding="utf-8")
    print(json.dumps(digest, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())

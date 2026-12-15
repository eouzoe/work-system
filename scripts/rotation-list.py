#!/usr/bin/env python3
"""Keyword-subset rotation sampler (169 impl, Phase A; isolation fix 169 impl-fix;
G1 whitelist fix 169 impl-fix2).

Extracts saids matching the explicit keyword list under per-project isolation
parity with plugin doctor_counts: direct opencode.db root-session user
messages (sid8=sha256(msg_id)[:8]) plus legacy rows whose substr8 is already
classified into this board (checkpoint intent.classified). G1 whitelist
(report 199): a sid enters
the population only if its classified node attribution contains at least one
non-era node (see ERA_NODE_PREFIX); era-bucket-only and empty-[] attributions
are excluded (historical classifications are kept, never deleted).
Session sister filter (169 impl-fix): sessions judged >=80% sister with
>=5 samples in state rotation-judgments.json are excluded wholesale
(excluded_sessions/excluded_by_judgments reported in payload and state);
an absent or malformed registry leaves behavior unchanged.
Population source (177 impl-fix): direct opencode.db root-session user
messages (sid8=sha256(msg_id)[:8], plugin parity) plus legacy rows whose
substr8 is checkpoint-classified; the state said DB is no longer read.
Ordered by (at, id), emits the next batch of N (default 39) to
state/rotation-next.json, advancing the rotation index in
state/rotation-state.json (wraps with epoch+1). Read-only re board.
--reset-index resets the persisted index to 0 (epoch+1) with a trace note
and emits nothing.
"""
import argparse
import hashlib
import json
import os
import sqlite3
import sys
from datetime import datetime, timezone
from pathlib import Path

OC_DB = Path(os.environ.get("WS_OPENCODE_DB") or (Path.home() / ".local/share/opencode/opencode.db"))
LEGACY_DB = Path("/home/eouzoe/src/active/cp-lab/docs/said/said.db")
KEYWORDS = ["形式化", "驗證", "契約", "流程", "工單", "驗收", "掃描", "重構", "優先級", "自動化"]
# G1 whitelist maintenance point (report 199): era-bucket nodes sealed in bulk
# (157 sweep) carry this prefix; saids attributed only to such nodes (or to no
# node) never enter the rotation population. New era buckets must keep the
# prefix to stay excluded; specific (non-era) attribution always admits.
ERA_NODE_PREFIX = "era-archived-"


def state_dir() -> Path:
    base = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state"))
    return base / "opencode" / "work-system"


def attributed_nodes(classified_map: dict, sid: str) -> list[str]:
    raw = classified_map.get(sid)
    if isinstance(raw, str):
        return [raw]
    if isinstance(raw, list):
        return [str(n) for n in raw]
    return []


def is_whitelisted(classified_map: dict, sid: str) -> bool:
    return any(not n.startswith(ERA_NODE_PREFIX) for n in attributed_nodes(classified_map, sid))


def is_era_only(classified_map: dict, sid: str) -> bool:
    nodes = attributed_nodes(classified_map, sid)
    return bool(nodes) and all(n.startswith(ERA_NODE_PREFIX) for n in nodes)


def excluded_sessions_from_judgments(judgments) -> set[str]:
    # Session-level sister filter (169 impl-fix): a session whose judged
    # samples are >=80% sister with >=5 samples is excluded wholesale.
    out: set[str] = set()
    if not isinstance(judgments, dict):
        return out
    for sess, counts in judgments.items():
        if not isinstance(counts, dict):
            continue
        try:
            product = int(counts.get("product", 0))
            sister = int(counts.get("sister", 0))
        except (TypeError, ValueError):
            continue
        total = product + sister
        if total >= 5 and sister / total >= 0.8:
            out.add(str(sess))
    return out


def load_excluded_sessions(sdir: Path) -> set[str]:
    # Read-only judgments registry (written by the main session's per-batch
    # human judging). Absent/malformed file -> no exclusions (behavior unchanged).
    path = sdir / "rotation-judgments.json"
    if not path.exists():
        return set()
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, OSError):
        return set()
    return excluded_sessions_from_judgments(data)


def direct_said_rows(repo: Path, db_path: Path) -> list[tuple[str, str, str, str]]:
    # Plugin parity (177 impl-fix): root sessions for this repo directory,
    # user messages with text (data.text or a text part), sid8 derivation.
    if not Path(db_path).exists():
        return []
    con = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        roots = [r[0] for r in con.execute(
            "select id from session_v2 where directory = ? and parent_id is null "
            "and fork_session_id is null", (str(repo),))]
        out: list[tuple[str, str, str, str]] = []
        seen: set[str] = set()
        for sid in roots:
            for mid, data, tc in con.execute(
                    "select id, data, time_created from session_message "
                    "where session_id = ? and type = 'user' order by time_created, id", (sid,)):
                text = ""
                try:
                    text = str(json.loads(data or "{}").get("text") or "")
                except ValueError:
                    text = ""
                part_texts = []
                for (pd,) in con.execute(
                        "select data from session_part where message_id = ? and type = 'text' order by ordinal",
                        (mid,)):
                    try:
                        pt = str(json.loads(pd).get("text") or "")
                        if pt:
                            part_texts.append(pt)
                    except ValueError:
                        pass
                if not text.strip() and not part_texts:
                    continue
                sid8 = hashlib.sha256(mid.encode()).hexdigest()[:8]
                if sid8 in seen:
                    continue
                seen.add(sid8)
                at = datetime.fromtimestamp(tc / 1000, tz=timezone.utc).isoformat().replace("+00:00", "Z") \
                    if isinstance(tc, (int, float)) else ""
                out.append((sid8, sid, at, text.strip() or "\n".join(part_texts)))
        return out
    finally:
        con.close()


def main() -> int:
    ap = argparse.ArgumentParser(description="Emit next rotation batch from keyword subset (read-only)")
    ap.add_argument("--count", type=int, default=39)
    ap.add_argument("--repo", default=str(Path(__file__).resolve().parent.parent))
    ap.add_argument("--reset-index", action="store_true",
                    help="reset persisted rotation index to 0 (with trace note); emit no batch")
    args = ap.parse_args()
    count = max(1, args.count)

    ckpt = json.loads((Path(args.repo) / ".work-system-rust" / "checkpoint.json").read_text(encoding="utf-8"))
    intent = ckpt.get("intent", {}) if isinstance(ckpt.get("intent"), dict) else {}
    classified_raw = intent.get("classified")
    classified_map: dict = classified_raw if isinstance(classified_raw, dict) else {}
    classified_set: set[str] = set(classified_map.keys()) if isinstance(classified_raw, dict) else (
        set(classified_raw) if isinstance(classified_raw, list) else set())

    excluded_sessions = load_excluded_sessions(state_dir())
    rows: dict[str, tuple[str, str, str]] = {}
    seen: set[str] = set()
    isolated_total = 0
    whitelisted_total = 0
    era_excluded = 0
    excluded_by_judgments = 0

    def consider(sid, sess, at, txt):
        nonlocal isolated_total, whitelisted_total, era_excluded, excluded_by_judgments
        if sid in seen:
            return
        seen.add(sid)
        isolated_total += 1
        if (sess or "") in excluded_sessions:
            excluded_by_judgments += 1
            return
        if is_era_only(classified_map, sid):
            era_excluded += 1
            return
        if not is_whitelisted(classified_map, sid):
            return
        whitelisted_total += 1
        if any(kw in (txt or "") for kw in KEYWORDS):
            rows.setdefault(sid, (sess or "", at or "", txt or ""))

    for sid, sess, at, txt in direct_said_rows(Path(args.repo).resolve(), OC_DB):
        consider(sid, sess, at, txt)
    if Path(LEGACY_DB).exists():
        con = sqlite3.connect(f"file:{LEGACY_DB}?mode=ro", uri=True)
        try:
            for sid, sess, at, txt in con.execute("select substr(id,1,8), session, at, text from said"):
                if sid not in classified_set:
                    continue
                consider(sid, sess, at, txt)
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
    now_iso = datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")
    if args.reset_index:
        new_epoch = int(state.get("epoch", 0)) + 1
        reset_state = {
            "next_index": 0,
            "epoch": new_epoch,
            "updated_at": now_iso,
            "subset_total": total,
            "isolated_total": isolated_total,
            "whitelisted_total": whitelisted_total,
            "era_excluded": era_excluded,
            "excluded_sessions": sorted(excluded_sessions),
            "excluded_by_judgments": excluded_by_judgments,
            "reset_at": now_iso,
            "reset_reason": "169 impl-fix2: G1 whitelist (classified attribution must contain a non-era-archived-* node; era-only/empty excluded, history kept); index returned to 0, epoch+1",
            "previous_next_index": state.get("next_index", 0),
            "previous_epoch": state.get("epoch", 0),
        }
        state_path.write_text(json.dumps(reset_state, ensure_ascii=False, indent=1), encoding="utf-8")
        print(f"rotation index reset to 0 (previous_next_index={state.get('next_index', 0)} previous_epoch={state.get('epoch', 0)} epoch={new_epoch} subset_total={total} era_excluded={era_excluded} excluded_sessions={len(excluded_sessions)} excluded_by_judgments={excluded_by_judgments})")
        print(f"rotation-state.json reset written; reset_at={now_iso}")
        return 0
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

    payload = {
        "generated_at": now_iso,
        "epoch": epoch,
        "start": start,
        "returned": len(batch),
        "subset_total": total,
        "isolated_total": isolated_total,
        "whitelisted_total": whitelisted_total,
        "era_excluded": era_excluded,
        "excluded_sessions": sorted(excluded_sessions),
        "excluded_by_judgments": excluded_by_judgments,
        "era_node_prefix": ERA_NODE_PREFIX,
        "keywords": KEYWORDS,
        "items": [
            {"id": sid, "session": sess, "at": at, "text": txt.replace("\n", " ")[:200]}
            for sid, (sess, at, txt) in batch
        ],
    }
    (sdir / "rotation-next.json").write_text(json.dumps(payload, ensure_ascii=False, indent=1), encoding="utf-8")
    new_state = {"next_index": next_index, "epoch": epoch, "updated_at": now_iso, "subset_total": total,
                 "excluded_sessions": sorted(excluded_sessions), "excluded_by_judgments": excluded_by_judgments}
    for trace_key in ("reset_at", "reset_reason", "previous_next_index", "previous_epoch"):
        if trace_key in state:
            new_state[trace_key] = state[trace_key]
    state_path.write_text(
        json.dumps(new_state, ensure_ascii=False, indent=1),
        encoding="utf-8",
    )
    print(f"rotation epoch={epoch} range=[{start},{end}) returned={len(batch)} subset_total={total} era_excluded={era_excluded} excluded_sessions={len(excluded_sessions)} excluded_by_judgments={excluded_by_judgments} wrapped={wrapped}")
    print(f"rotation-next.json written (next_index={next_index})")
    return 0


if __name__ == "__main__":
    sys.exit(main())

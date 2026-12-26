#!/usr/bin/env python3
"""Build corpus-clearance.jsonl from mvp-source-snapshot + checkpoint/vault.
Not a gate; the gate is tests/corpus_clearance.rs (Rust).
Every one of the 1,257 root saids gets a disposition:
  mapped  -> links to R1..R22 and/or existing checkpoint node(s)
  none    -> explicit reason category + reason text
"""
import json, hashlib, unicodedata, collections, os, re

SNAP = "dev-archive/design/mvp-source-snapshot.jsonl"
CP = ".work-system-rust/checkpoint.json"
VAULT = "dev-archive/local/said-vault"
CORPUS = "dev-archive/design/lab/corpus.jsonl"
OUT = "dev-archive/design/corpus-clearance.jsonl"
GAPS = "dev-archive/design/corpus-clearance-gaps.json"
THEMES = [
    ("reuse", ["抄", "借", "現成", "現有", "既有", "套件", "官方文件", "參考案例", "更優解", "不自研", "不要自己", "復用", "重用", "參考現成"], ["R21"]),
    ("intent_source", ["意圖工程", "意圖", "來源", "追溯", "需求", "推導", "契約"], ["R3"]),
    ("memory", ["原話", "記憶", "失憶", "分類", "遺忘", "收件匣", "記得", "別忘", "記錄原話", "被記錄"], ["R22"]),
    ("truth", ["單一真相", "真相", "帳本", "事件溯源", "投影", "對賬", "一致", "journal", "fold", "重放", "checkpoint", "審計"], ["R18"]),
    ("formal", ["形式化", "lean", "quint", "verus", "kani", "miri", "規格", "證明", "定理", "不變量", "驗證"], ["R5"]),
    ("gate", ["閘門", "門禁", "拒絕", "擋", "攔截", "強制", "檢查", "validator", "驗證器", "守衛", "失敗測試"], ["R19"]),
    ("bounded", ["限度", "有界", "完美", "保證", "tcb", "殘餘", "風險", "取捨", "分寸", "界線"], ["R4"]),
    ("types", ["型別", "類型", "schema", "serde", "結構", "欄位", "格式", "json", "toml", "markdown", "md檔", "md 檔"], ["R6"]),
    ("evidence", ["證據", "宣稱", "報告", "事實", "雜湊", "hash", "收據", "可驗證", "非自然語言"], ["R14", "R7"]),
    ("perf", ["性能", "效能", "延遲", "p99", "基準", "優化", "瓶頸", "fsync", "io_uring", "ms"], ["R12"]),
    ("real_use", ["真實任務", "真實使用", "收集數據", "dogfood", "使用一遍", "實際使用", "回饋", "反饋", "摩擦", "數據"], ["R13"]),
    ("architecture", ["架構", "系統圖", "藍圖", "分層", "模組", "解耦", "內核", "資料流"], ["R2"]),
    ("workflow", ["工作系統", "流程", "派工", "工作流", "隊列", "佇列", "鎖"], ["R8"]),
    ("rust", ["rust", "cargo", "clippy", "rustc", "編譯", "jj", "nix", "devenv", "crate", "二進位"], ["R1"]),
    ("workorder", ["工單", "任務", "排程", "依賴", "wave", "lane", "驗收標準", "工單哲學"], ["R17"]),
    ("anti_shrink", ["縮水", "敷衍", "靜默", "沒問題", "偷懶", "自驗", "自產", "獨立驗證", "驗證者", "假裝", "停下來"], ["R15"]),
    ("failure", ["失敗", "事故", "失效", "復盤", "反省", "錯誤", "bug", "破口", "漏洞", "教訓", "回歸"], ["R16", "R10"]),
    ("effect_tests", ["預期", "效果", "不該", "應該做到", "必須做到", "不得"], ["R11"]),
    ("positive_tests", ["正確", "正例", "正常流程", "通過"], ["R9"]),
    ("evidence_runner", ["runner", "執行", "stdout", "exit", "逾時", "超時", "沙箱", "landlock", "acceptance"], ["R7"]),
    ("mount", ["掛載", "接入", "整合", "裝載", "接上", "使用時"], ["R8"]),
    ("verify_tests_docs", ["測試本身", "測試太弱", "驗證太弱", "總是通過", "一起通過", "全部通過", "mutation", "變異", "官方文件", "查清楚", "版本", "文件"], ["R20"]),
]
OPS_KW = ["chrome", "瀏覽器", "cua", "npm", "cachix", "遠端偵錯", "截圖", "畫面", "screenshot", "登入", "帳號", "金鑰", "api key", "deepseek", "openai", "compact", "模型", "temperature", "crontab", "obsidian", "鏡像", "mirror", "推送", "push", "github", "git "]

def norm(t: str) -> str:
    return " ".join(unicodedata.normalize("NFC", t).split())

def load_jsonl(p):
    return [json.loads(l) for l in open(p, encoding="utf-8") if l.strip()]

def main():
    snap = load_jsonl(SNAP)
    lab = {hashlib.sha256(r["msg_id"].encode()).hexdigest()[:8] for r in load_jsonl(CORPUS)}
    cp = json.load(open(CP, encoding="utf-8"))
    cls = cp.get("intent", {}).get("classified", {})
    nodes = cp.get("intent", {}).get("nodes", {})
    vault_present = set()
    for root, _, files in os.walk(os.path.join(VAULT, "原話歸檔")):
        for f in files:
            m = re.search(r"([0-9a-f]{8})\.md$", f)
            if m:
                vault_present.add(m.group(1))

    def themes_for(text: str):
        t = text.lower()
        hits = []
        links = []
        for name, kws, rs in THEMES:
            if any(k.lower() in t for k in kws):
                hits.append(name)
                for r in rs:
                    if r not in links:
                        links.append(r)
        return hits, links

    groups = collections.defaultdict(list)
    for r in snap:
        groups[hashlib.sha256(norm(r["text"]).encode()).hexdigest()[:16]].append(r)

    # representative disposition per cid (theme union; checkpoint nodes union)
    cid_info = {}
    for cid, members in groups.items():
        all_nodes = []
        for r in members:
            for n in cls.get(r["said"], []):
                if n not in all_nodes:
                    all_nodes.append(n)
        # themes union
        hits = []
        links = []
        for r in members:
            h, l = themes_for(r["text"])
            for x in h:
                if x not in hits:
                    hits.append(x)
            for x in l:
                if x not in links:
                    links.append(x)
        cid_info[cid] = {"nodes": all_nodes, "themes": hits, "links": sorted(links, key=lambda x: int(x[1:]))}

    def none_reason(text: str):
        t = text.strip()
        if len(t) <= 4 or t in ("繼續", "继续", "好", "好喔", "ok", "OK", "嗯", "收到", "好 繼續", "繼續吧"):
            return "ack_or_continuation", "短回覆/繼續指令，無新需求語意"
        if "http://" in t or "https://" in t:
            # if it's only a URL or brief link
            if len(t) < 400 and not any(k in t.lower() for k in ["rust", "工作系統", "工單", "原話", "形式化", "測試"]):
                return "external_link", "外部連結/參考，未關聯本 MVP 需求"
        tl = t.lower()
        if any(k in tl for k in OPS_KW) and not any(k in t for k in ["工單", "工作系統", "形式化", "原話", "內核"]):
            return "ops_or_side_task", "環境/工具/瀏覽器/帳號等運維旁支，非 MVP 規格需求"
        if len(t) < 12:
            return "short_context", "短字句，無可抽取需求"
        return "context_no_requirement", "純對話/上下文/批評或已由報告吸收，無直接 R1–R22 映射"

    rows = []
    # mapping methods
    for r in snap:
        cid = hashlib.sha256(norm(r["text"]).encode()).hexdigest()[:16]
        info = cid_info[cid]
        own_nodes = [n for n in cls.get(r["said"], []) if n in nodes]
        nodes_here = sorted(set(info["nodes"]), key=str)
        links = info["links"]
        if nodes_here or links:
            disposition = "mapped"
            if links and nodes_here:
                method = "rule_theme+checkpoint"
            elif links:
                method = "rule_theme"
            else:
                method = "existing_checkpoint"
            reason = ""
        else:
            disposition = "none"
            reason_code, reason = none_reason(r["text"])
            method = "none_reason:" + reason_code
            reason = reason
        rows.append({
            "said": r["said"],
            "session": r["sid"],
            "created": r["created"],
            "cid": cid,
            "dup_group_size": len(groups[cid]),
            "text_sha256": hashlib.sha256(r["text"].encode()).hexdigest(),
            "checkpoint_nodes": nodes_here,
            "disposition": disposition,
            "links": links,
            "themes": info["themes"],
            "reason": reason,
            "classification_method": method,
            "in_lab_corpus": r["said"] in lab,
            "vault_present": r["said"] in vault_present,
        })
    # write clearance
    with open(OUT, "w", encoding="utf-8") as f:
        for row in rows:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")

    # gaps
    snap_ids = [r["said"] for r in snap]
    ghost = sorted(set(cls) - set(snap_ids))
    vault_missing = sorted(set(snap_ids) - vault_present)
    lab_missing = sorted(set(snap_ids) - lab)
    empty_mapping = sorted([k for k, v in cls.items() if k in set(snap_ids) and not v])
    gaps = {
        "schema": "corpus-gaps/v0",
        "snapshot": SNAP,
        "total_snapshot": len(snap_ids),
        "checkpoint_classified_keys": len(cls),
        "ghost_keys": ghost,
        "ghost_count": len(ghost),
        "vault_missing": vault_missing,
        "vault_missing_count": len(vault_missing),
        "lab_corpus_missing": lab_missing,
        "lab_corpus_missing_count": len(lab_missing),
        "empty_mapping_sids": empty_mapping,
        "empty_mapping_count": len(empty_mapping),
    }
    json.dump(gaps, open(GAPS, "w", encoding="utf-8"), ensure_ascii=False, indent=2)

    # stats/report
    from collections import Counter
    disp = Counter(r["disposition"] for r in rows)
    methods = Counter(r["classification_method"] for r in rows)
    none_reasons = Counter(r["classification_method"] for r in rows if r["disposition"] == "none")
    mapped_links = Counter(x for r in rows for x in r["links"])
    print("records", len(rows), "unique cids", len(groups), "dispositions", dict(disp))
    print("methods", dict(methods))
    print("none reasons", dict(none_reasons))
    print("mapped per R", {f"R{i}": mapped_links.get(f"R{i}", 0) for i in range(1, 23)})
    print("ghost", len(ghost), "vault_missing", len(vault_missing), "lab_missing", len(lab_missing), "empty_mapping", len(empty_mapping))

if __name__ == "__main__":
    main()

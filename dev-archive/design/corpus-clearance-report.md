# 原話清償與記憶對帳報告（265）

- 日期：2026-12-26
- 基準快照：`dev-archive/design/mvp-source-snapshot.jsonl`（1,257 則 root 原話／13 sessions／2026-12-09→2026-12-26T14:21:31Z）
- 清償帳本：`dev-archive/design/corpus-clearance.jsonl`（1,257 行，逐則 disposition）
- 差距帳本：`dev-archive/design/corpus-clearance-gaps.json`
- 生成工具：`dev-archive/design/build_corpus_clearance.py`（僅資料處理；閘門是 Rust `tests/corpus_clearance.rs`）
- 閘門：`cargo test --test corpus_clearance` → 4 passed（Rust 原生）

## 1. 清償結果（全部 1,257 則皆有 disposition，不再有未處理黑洞）

| 項目 | 數量 |
|---|---:|
| 快照原話總數 | 1,257 |
| 相異正規化 cid | 899（298 組重複） |
| disposition = mapped（連到 R1–R22 及/或既有 checkpoint 節點） | 1,093 |
| disposition = none（明示理由，非靜默丟棄） | 164 |
| 其中 ack/短回覆 | 5 |
| 其中短上下文 | 15 |
| 其中外部連結 | 16 |
| 其中運維/旁支 | 12 |
| 其中一般上下文（報告/對話/批評等，無直接 R 映射） | 116 |

分類方法欄位：
- `rule_theme+checkpoint`: 564
- `existing_checkpoint`: 240
- `rule_theme`: 289
- `none_reason:*`: 164

每則紀錄包含 `said / session / created / cid / dup_group_size / text_sha256 / checkpoint_nodes / disposition / links / themes / reason / classification_method / in_lab_corpus / vault_present`；`mapped` 一定有力的 `links` 或 `checkpoint_nodes`，`none` 一定有明示 `reason`。

## 2. 與舊帳差異（不掩蓋）

| 帳 | 現況 | 差距 |
|---|---:|---:|
| 目前 DB root 原話 | 1,257 | — |
| 舊 lab corpus.jsonl 快照 | 1,212 | 缺 45（已補進 snapshot） |
| checkpoint `intent.classified` | 2,448 keys | 有效 476、未分類 781、ghost 1,972 |
| checkpoint 空映射（有效 key 但節點清單空） | 2 | 2 筆列 gaps |
| vault 原話歸檔 | 521 | 缺 736（vault 未重建，列 gaps） |

- ghost key 清單 1,972 筆、vault 缺漏 736 筆、lab 缺 45 筆、空映射 2 筆都完整在 `corpus-clearance-gaps.json`，沒有刪除、沒有無聲覆蓋。
- 本清償帳是設計層 canonical 記憶底帳；live `checkpoint.json` 與 vault 是引擎/宿主生成的投影，未在本輪直接手改（避免破壞 journal/fold 真相）。投影同步需經工作系統 mutation（另列後續；目前差異已明確登帳）。

## 3. 閘門（Rust）

`tests/corpus_clearance.rs`：
1. `snapshot_and_clearance_cover_every_said_once`：1,257 筆兩邊集合一致、unique sid、899 cid、text_sha256 逐筆重算。
2. `every_said_has_disposition_or_explicit_none_reason`：mapped=1,093、none=164、mapped 有 links/nodes、none 有 reason。
3. `all_requirements_have_real_sources`：source matrix 22 條 R 都有真實 said、sids 全在 snapshot、snapshot hash 與統計一致、每個 R 在 clearance 被連結。
4. `gaps_are_recorded_not_hidden`：ghost 1,972、vault 缺 736、lab 缺 45、空映射 2、清單無重複。

執行結果（2026-12-26）：`cargo test --quiet --offline --test corpus_clearance` → `4 passed; 0 failed`（0.51s）。

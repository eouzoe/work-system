# 過去失敗案例／工單失效點／舊 Rust 系統失敗點總回顧（263 依據）

> 日期：2026-12-26。方法：唯讀翻查 `dev-archive/design/`、`dev-archive/research/`、`dev-archive/orders/plan/`、`dev-archive/local/` 與既有報告；本檔只做彙整分析，不改生產碼。機器可讀逐條清冊見 `failure-register.json`（64 條：covered 23、partial 30、deferred 11）。
>
> 限制：不是每一張歷史工單都有留失敗審計；本檔覆蓋**有紀錄可查的失效點**（213 全量質疑、232/235/236/237/239/242/243/246/247/250/257、224/225/227、262 REPORT、260/261 狀態），其餘沒紀錄的不假裝評過。

## 1. 一眼結論

262 不是單一意外，而是 13 個歷史失敗模式的縮小重演：

1. **設計大、實作縮水**（FP-01/10/13）：形式化與驗證流程被跳過，因為不寫比較簡單；範圍被默默移進 non_goals（262：「不改 src、不做 MCP server」），於是成品只剩獨立小工具。
2. **自產自審**（FP-03/09）：契約、測試、報告都由同一實作者寫；測自己寫的筆記 grep 就算過；回來只講「沒問題」。
3. **弱條件與自由字串**（FP-04）：262 的 `test -s`/`grep`；舊 Rust 的 `true`/`look`、`stage_kind=None`、waiver `signed_by` 任意字串、`feedback_refs=["none"]`、`research_refs` 只驗非空。
4. **形式化與實作脫鉤**（FP-02）：舊系統 12k 行只有 1.34% 機器連線、0.66% 生成；eventchain 假設 BLAKE3 實際 SHA-256；Proven 可繞、absence 語意相反、ITF 不驅動 Engine。
5. **投影當真相、逐層丟失**（FP-05）：classified 2407 key vs 514 原話（1972 ghost）、115 空映射、95 open history 空、38 archived+open、40 parked+open、vault 落後 DB、0 OrderSpec 持久化。
6. **多源真相與旁路**（FP-07）：plugin 第二套 proveGate、shell 繞過 edit-gate、`work_settle` 繞過、`work_done` 曾直通、簽章前 Intent 命令、任意 `work_intent_import`。
7. **歸檔失效、事故不升格閘門**（FP-06）：archive 只驗 replay＋非空字串；feedback/regrade/review 都沒落；事故只寫報告，同類錯誤反覆重演。
8. **只測 happy path、沒有真實使用模擬**（FP-08）：測試多 tempdir/true/fixture；真正問題（edit-gate、stale checkpoint、vault 落後、262 flake）都是使用者實際踩到才發現。
9. **效能靠感覺**（FP-11）：236 實測多個結構性熱點；優化沒先量測、貴驗證放互動路徑。
10. **未查官方文件、未驗證測試本身**（FP-12）：版本/假設漂移；mutants `|| true` 231 存活；重量閘只 night 跑。
11. **重構遺失舊機制**（FP-10）：TS→Rust 25 項遺失、19 組自創無源機制、jj/said 27 項遺失，沒有等價帳。

## 2. 剛才的失敗：262 逐點解剖

| 失效點 | 事實 | 263 的新控制 |
|---|---|---|
| 沒掛載 | 只有 `dev-archive/design/intent-contract/` 獨立 crate；repo 其餘 0 引用；non_goals 明列不改 `src/`、不做 MCP | R1/R8/R17、T4 引擎掛載、T5 MCP、測試 `mvp_engine_gate`/`mvp_mcp`、264 對帳 |
| 來源事後補 | 契約手寫，sources=[952] 只是事後加編號；無意圖工程紀錄/解析 | R3/R18、`SourceRef` 型別、來源解析真實 corpus/ledger、ghost 拒絕（`contract_types`/`mvp_negative`） |
| 弱驗收 | 自舉 3 條 acceptance 是 `test -s` + `grep` 自己寫的 `bootstrap-note.md`；通過≠回答原話 | R19 禁 placeholder 驗收；負例（`mvp_negative`）＋效果測試（`mvp_effect`）＋真實任務（`mvp_dogfood`） |
| 限度內完美缺失 | 262 沒有 G/TCB/不做清單對測試矩陣；只有任務全 done·全綠 | R4/R16/R17；263 有 G1-G16/TCB/non_goals/known_gaps＋失敗矩陣＋Rust 工單驗證器 |
| 自產自審 | 契約、測試、報告同一實作者；review subagent 只審程式不重跑需求 | R15/R16 反縮水鎖、264 設計會話（非實作者）重跑 A1–A14＋寫/跑 A15–A18、`mvp_antishrink` |
| TCB 當保證 | 自洽偽造 evidence 會 ACCEPT；報告自己承認但整體仍宣稱 MVP 完成 | TCB 明列（不保證命令誠實/無 sandbox）；報告不得超過證據；`mvp_final_gate`（263）/`mvp_failure_matrix`、`mvp_reuse`、`mvp_source_matrix`（264） |
| flake | `background_grandchild_does_not_block_runner` 首跑 5.24s > 1.5s 門檻；重跑才綠 | T3 修成非負載敏感斷言；R20 禁時序 flake 斷言；`mvp_perf` 取中位數/p99 |
| 沒有真實使用 | 只有一次人工 self-bootstrap 筆記；不是真實 repo 任務、無資料集、無效果確認 | R13/T10：5 張真實任務走掛載 MCP 路徑、至少 1 張真實 reject→rework、`mvp-dogfood-data.jsonl`、可重跑報告 |
| 同批重疊工單未清 | 260/261 仍 status=ready；261 與 263 高度重疊；262 cancelled | 261 標 superseded by 263；260 列 known gap（另裁決）；263 單一入口 |

## 3. 舊 Rust 工作系統失敗點（依主題）

### 3.1 閘門與權威（232/243/257）
- proveGate 只擋 `work_prove`，child/unknown 放行、env bypass；`work_done` 曾直通；`work_settle` 曾繞過（257 使用驗收實測）。
- plugin edit-gate：只驗 binding 存在不驗 touches 覆蓋；shell heredoc/redirect 繞過；`[object Object]` 被 allow；半成品 plugin 自我熱載入；hook fail-open；audit 可被忽略。
- 意圖閘：Intent 命令在簽章前執行；`work_intent_import` 可灌任意事件；`by` 欄位不可驗；Plan 成功後 `mark_said_ordered` 事後追認；waiver 自填任意 `signed_by`、scope `all`。
- 多源狀態：DB、checkpoint、journal、vault、plugin audit、session bindings 各自為政；plugin 直接讀 checkpoint；checkpoint 被當真相。

### 3.2 意圖與投影（242/243/240）
- `classified` 2407 keys vs 514 root 原話：1972 ghost、115 空映射、79 未分類；`reading`/`by`/`why` 寫入即丟。
- 95 個 open 節點 `history=[]`；38 archived+open、40 parked+open；disposition 無合法轉移與審計。
- Node 無 statement/rationale/層級，巨型節點（970/421/94 said）；沒有最小粒度。
- vault 512 檔/77 未分類 vs DB 514/79；新原話（f6f6859a、cac32b86）未進 vault；`instructions` 載入舊快照。
- OrderSpec 全 `serde(default)` 無 `deny_unknown_fields`；只驗 `spec.id`；宣告先於驗證、失敗留殘留。
- 展開器捏造：`run:"true"`、假 matrix、`stage_kind:None`、`research_refs:[]`；`weaker` 對自己影子自比；spawn 鎖死。

### 3.3 形式化與驗證（235）
- 機器連線 163/12,169 行（1.34%）；真正規格生成 80 行（0.66%）；一句話：超過 98% 內核未與形式模型連線。
- eventchain 假設 BLAKE3+JCS（實際 SHA-256+serde_json）；replay 跳過 `seq <= checkpoint_seq` 前綴不驗；Proven 公開 `mint_proven` + wire 可重建；condstrength absence 語意與 production 相反。
- Verus 六檔獨立（無 `use crate`）；Kani queue 證玩具 BoundedQueue；ITF replay 不驅動 Engine；mutants nightly `|| true`、231 存活；重量閘只 nightly/main。
- DST 接縫：FaultJournal 未包 Engine（註解過時）；Miri 只跑 3 組純邏輯。

### 3.4 效能（236）
- 單命令→一次 append+sync（tier1 5000 次 sync 16.9–17.9s；批 1000 只 173ms）；actor 每請求至少 ~1ms drain。
- checkpoint 雙重序列化＋深拷貝；board 每次版本 clone（1000 段 2.956ms）；Archive 前無條件 `verify_replay` O(歷史總長)；Take 每次全樹重雜湊（空 baseline）；snapshot/hex 配置多。
- prove 每條件 spawn Landlock 探測行程＋10ms 輪詢＋Landlock 退化可執行；ProofDone 重活仍在 actor；MCP signed_send 多次 register+send；work_settle 多次 sync。
- 現行沒有新功能 overhead 閘門；262 flake 顯示時序斷言會誤報。

### 3.5 耐久、安全與多機（237）
- journal 接受 v1（零驗）與 v2（無鑰）；checkpoint digest 無簽章未綁 tip；doctor 只驗無鑰 hash；FileJournal 無單寫鎖、read_all 錯誤吞空；projects.json 無鎖/fsync、壞了重建空表。
- MCP 以呼叫端任意 session 字串代簽；roster 空時匿名 plan/offer 配額、其他命令直接 Ok；撤銷只推 epoch，sessions 不刪。
- 同 UID 為明示邊界（secret 可讀）；Landlock degrade 容許降級；多機（device key/invite/revoke、lease/fencing、manifest/sync、Streamable HTTP、時鐘漂移、兩機實測）幾乎全空。

### 3.6 流程、歸檔與供應鏈（168/224/225/239/243/246）
- 舊流程 12 條原型規則、IntentSpec、AskQueue、receipt chain、contractFor、claims、grading、processes、expand/weaker/coverage、trailers、隔離重演、CI 證據合併、regrade、archive-report、brief、drill…共 25 項遺失；又自創 19 組無源機制。
- 歸檔只剩 `verify_replay` + `feedback_refs` 非空字串；無獨立覆盤審查、regrade、metrics、自動維護單；141/163/177 歸檔與未完成狀態矛盾。
- 測試：87 整合+164 單元多在 tempdir/true/fixture 走 happy path；無 usage_simulation；事故不回流 regression。
- 供應鏈：Trivy `exit-code: "0"`、actions 用 tag 非 SHA、無消費者驗證、L2 宣稱超過實作、cargo fmt --check 缺。
- 舊 257 遺留：relative `WS_ENGINE_DIR` 使 worktree 會話各自開空板面（seq=0）；plugin 未傳 workspace。

## 4. 每一份工單的失效點總表（有紀錄者）

| 工單 | 領域 | 失效點（摘要） | 證據 |
|---|---|---|---|
| 132/133 | Rust 接手 | TS 派工入口仍走 TS；133 硬切但舊能力未搬；BLAKE3/Proven 凍結未進程式卻歸檔；完成=報告字串 | 224/227/247、243 |
| 141/142 | freeze/PR 拆分 | 43 支 PR 只交付 9 支且全帶 secret/.devenv；141 publish/verdict 未完成；PR 偏離單一目的 | 247、239、checkpoint |
| 145 | kernel refactor | 按檔案非變更理由拆分；純搬移無語意增益證據 | 213 |
| 148 | dedup/hook/landlock | Landlock degrade fail-open；探針恆 false 曾存活；降級與 fail-closed 衝突未裁示 | 213、168 L2 |
| 150 | plugin/herdrctl | herdr 調度無板面對應；150 包裝單條件沒蓋 cleanroom 壞格（M2–M5 紅） | 213、168 |
| 154 | CI mutants | lib-only 範圍→integration tests 零變異覆蓋；成本妥協未明示 | 213、235 |
| 155 | degraded start | 壞板面啟動死亡；降級路徑與 fail-closed 衝突；cleanroom 才發現 | 213、168 |
| 156 | said hook | root-only 寫入漏記靠無人看稽核行；checkpoint 快照落後造成假阻擋 | 213、168、232 |
| 157 | 品質閘 | waiver 自由字串、gate_debt 9 筆未結、feedback_refs 非空即過、判準空轉 | 213、243、168 |
| 158 | said 儲存 | per-project+legacy 聯集成隔離破口（4e60b07d） | 213 |
| 159 | 隊列 | group commit P0 配額 clamp bug 讓 P0 失效一天，無自檢 | 213 |
| 160 | 主體 | snapshot fallback 與活體不一致；metrics 雙寫漂移 | 213 |
| 161 | 可靠性 | 四段 serial 卡 fmt/reliability；多項待修；verdict blocked | 213、239 |
| 162 | 流程強制 | 四項同段阻塞下游；orchestra 雙寫；impl taken/verdict blocked | 213、239 |
| 163 | 形式化重寫 | 30 oracle 待建；卡 journal injection seam；未完成 | 213、239 |
| 164 | v<3 政策 | 拒絕 vs 降級未定；舊格式風險持續 | 213 |
| 165 | actor Result | 有界忙等 5s 無量測依據 | 213 |
| 166 | graceful EOF | SIGTERM/SIGKILL 不保證；cleanroom M2–M5 紅未列條件 | 213 |
| 167 | DST | FaultJournal 只在測試側；引擎無接縫；活動與引擎脫鉤 | 213、235 |
| 169 | loop | 四觸發器/自動派工未建；audit/gate debt 無人結 | 213 |
| 170 | queue/Reel | 七步過重；Expire 與 burn 雙寫風險；未完成 | 213 |
| 171 | changelog | 正則尾綴脆弱；改寫訊息脫鉤 | 213 |
| 172 | 供應鏈 verdict | 等 tag 被動；Trivy 不擋、無消費者驗證；未歸檔 | 213、239 |
| 173 | build witness | 前置未歸檔就開工違凍結；eBPF/TPM 過重低報酬 | 239 |
| 174 | 精簡 | symlink 橋他機斷、生成器 jobs 數 bug | 213 |
| 175/176 | 覆蓋/優先級 | 175 數字兩錯；176 宣告制高報、score 未除成本；priority 205/208 None | 213、257 統計 |
| 177 | edit-gate | binding 只驗存在不驗 touches、shell 繞過、[object Object]、半成品自我修改、escalated 未收尾 | 232 |
| 179 | 展開器 | run:true、假 matrix、stage_kind None、weaker 自比、spawn 鎖死、空 constraints 測試全綠 | 242/243/225 |
| 257 | 並發隔離 | plugin worktree 看空板面（相對 WS_ENGINE_DIR）；4 個 seq=0 空 checkpoint；plugin 未傳 workspace | 257 probe、STATE |
| 258/259 | 設計實驗室/retry spike | 258 長跑/計時等待 automation 已刪但 STATE 仍寫存在（stale）；設計未進工單；259 未執行 | STATE、259 order |
| 260 | Memory Store | 以外部 `.py` verify_260.py 當閘門（被否決）；與 263 範圍重疊未裁決 | 260.json、使用者決策 |
| 261 | Intent Contract 編譯器 | 與 262/263 重疊；T1/T2/T3/T6 done、T4/T5 todo 卻 status=ready；未收斂 | 261.json |
| 262 | Intent Contract MVP | 獨立 crate 未掛載；弱 grep 驗收；來源事後補；TCB 當保證；flake；無真實使用資料；自述完成 | 262 REPORT、使用者打回 |

## 5. 這次 263 怎麼吸收（不是只寫檢討）

263 的工作單／架構已加入：
- **R16/G12**：`failure-register.json` 每條 in-scope 失效都要映射到 controls＋具名測試；264 的 `mvp_failure_matrix.rs` 在 `cargo test` 對帳（64 條），缺或假 deferred 即紅；partial/deferred 必須寫明理由，不能假冒已修。
- **R17/G13**：工單哲學制式化——`work-order/v0` 的 sources/G/TCB/non_goals/known_gaps/tasks/waves/acceptance/evidence/baseline/report 變成封閉 Rust 型別；263 自身要用新 Rust 驗證器通過；缺欄、未知欄、placeholder 驗收一律拒（見 `WORK-ORDER-PHILOSOPHY.md`）。
- **R18/G14**：新契約來源必須解析到真實 corpus/ledger 或已確認紀錄（ghost 拒）；契約摘要/證據/判定/驗證寫 append-only journal，重開重放一致，checkpoint 只是快取；不得新增 side-channel 真相。
- **R19/G15**：禁止空洞驗收（true、:、exit 0、test -s、自寫檔 grep、純 echo）與 manual-only；舊 condition/waiver/feedback_refs/舊 prove path 不得替代 verdict；所有掛載命令 plan/prove/done/accept/settle/archive 走同一閘門，舊繞過全拒。
- **R20/G16**：262 基線與既有測試等價保留（不靜默刪）；每個新閘有正負 fixture＋mutation anchor；不得 `#[ignore]`/skip/`|| true`；先查官方文件/版本記來源；性能先量測後定門檻、時序斷言不得 flake；新模組不得孤兒。
- **既有反縮水 R15/G11＋264**：凍結鎖、設計會話（非 T1–T11 實作者）獨立重跑 A1–A14、撰寫並跑 A15–A18；報告只收 command/exit/output/hash/重跑方式。

## 6. 明顯不在 263、明列不宣稱（deferred / known gaps）

1. 舊 intent/vault/classified 資料清理、inbox 強制、記憶庫（260）；263 只保證新契約來源可解析且無 ghost。
2. 舊 plugin/edit-gate/shell 繞過/第二套 proveGate/OS 沙箱；263 閘在引擎/MCP，plugin 不當 TCB。
3. 舊 orderdef/ConditionKind/waiver/gate_debt/expander 全系統重構；263 只保證新契約段不被它們繞過。
4. 舊 Quint/Verus/Kani/ITF/形式化全覆蓋（235 的 98% 缺口）；263 只新增 MvpGate Lean 規格＋Rust 鏡像＋mutation，不宣稱舊系統已形式化。
5. 舊儲存耐久/密碼學/多機安全（237）；263 TCB 明列，不修 v1/v2、checkpoint 簽章、FileJournal 鎖、跨機。
6. 舊效能熱點重構（236）；263 只建立新閘門開銷基線與既有基準不回歸。
7. 舊 CI 分層/供應鏈/非同步 scripts；260 memory-store 題目；257 plugin worktree 修正；全部另單或待裁。
8. 258 設計實驗室與 automation 已不再計時等待；STATE 的 stale 陳述不作為 263 真相。

完整機器清冊與每條 controls/gates/deferred_reason 見 `failure-register.json`。

## 7. 2026-12-26 追加：先抄現成缺失與原話靜默失憶

使用者指出兩件事，實查確認為真：

- **沒有先抄現成**：263 初版沒有重用盤點。實際可用快取很多：既有 `src/engine/prove.rs`（run_timed/execute_conditions/record_quality/Landlock）、`journal/fold/store/execute/auth/crypto`、`mcp.rs`＋`rmcp`、262 的 47 定理＋vectors＋13/10 案例＋order validator＋evidence-v0、`minimal-core` Lean 32 定理、`Ratchet.lean` 半格模式、既有 Cargo 依賴、`bench1000`/`perflong`、`tests/usage_simulation.rs`/`mcp_behavior.rs` harness、`corpus`/sid8 工具——全部列進 `mvp-reuse-matrix.json`（RE-01..12）並指定為 R21/G17、264 A17 閘門；REJ-01..05 明列不用。
- **原話靜默失憶**：DB root 原話 1,257 則（13 sessions，至 12-26 14:21Z），lab corpus 只到 1,212（缺 45）；checkpoint 只有 476 有效已分類、781 未分類、1,972 ghost keys；vault 只有 521（缺 736）。263 初版 sources 只引 8 則 said（0.66%），全部設計文件合計只觸及 16 則（1.3%）。已建 `mvp-source-snapshot.jsonl`（1,257）、`mvp-source-matrix.json`（R1–R22→87 則真實 said，附未清償數字），列入 R22/G18、264 A18；全量清償另立 265 draft，不假裝已清。

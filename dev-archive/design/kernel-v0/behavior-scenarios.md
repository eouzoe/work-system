# kernel-v0 行為場景盤點（252 第十一節驗證階梯 A：行為凍結）

> 來源：`dev-archive/research/252-root-design.md` 第十一節 11.1（八條預期行為）、
> `dev-archive/design/product-kernel/kernel-contract.json`（設計契約，status=design_only）、
> `dev-archive/design/minimal-core/`（Lean 語意，場景真值輔助來源）。
> 現況取樣對象：舊工作系統既有測試資產（下稱「舊系統」），清單見各條「已有場景覆蓋」。
> 盤點日期：2026-12-23。盤點範圍僅既有場景資產與契約文件，不含 utree 目標的實作狀態
> （utree 現況行為僅在 252 11.3 定義為「現況差異取樣對象」，本盤點未另行對 utree 實跑）。

## 覆蓋總覽

| # | 行為（252 11.1） | 覆蓋標註 | 已有場景出處 |
|---|---|---|---|
| 1 | 任務生命週期 | 與現況不符（部分覆蓋） | `tests/usage_simulation.rs` |
| 2 | 證據凍結 | 部分覆蓋＋與現況不符 | `tests/usage_simulation.rs`、`tests/product_behavior.rs`、`tests/orderdef_behavior.rs` |
| 3 | 效果兩段（outbox） | 缺失（舊系統無此面） | 無（僅 Lean／contract 設計） |
| 4 | 身分與權限 | 部分覆蓋＋與現況不符 | `tests/auth_behavior.rs`、`tests/usage_simulation.rs`、`tests/credential_reopen.rs` |
| 5 | 帳本性質 | 已有場景覆蓋（部分子項缺失） | `tests/product_behavior.rs`、`tests/compat_behavior.rs`、`tests/dst_fault_backend.rs`、`tests/dst_seeded.rs`、`tests/journal_fixture_replay.rs`、`tests/itf_replay.rs` |
| 6 | 執行面（VM） | 缺失＋與現況不符 | 無（舊系統以本機 subprocess 代替） |
| 7 | 多機行為 | 缺失（單機重播子項除外） | `tests/usage_simulation.rs`（僅單行程重送 no-op） |
| 8 | 可用行為 | 部分覆蓋 | `tests/mcp_behavior.rs`、`tests/usage_simulation.rs`；devenv 一鍵起停未驗 |

統計：完全覆蓋 0 條；部分覆蓋 5 條（#2、#4、#5、#8，及 #1 的骨架部分）；
缺失 3 條（#3、#6、#7）；與現況不符 4 條（#1、#2、#4、#6，詳見差異清單 D1–D13)。

---

## 第 1 條：任務生命週期

預期（contract）：`create_task`(owner) → `submit_evidence`(writer，摘要須等於 kernel 計算值）
→ `reject_evidence` 或 `accept`(owner 且 ≠ writer) → `finish`/`cancel_task`（終端不可再動）。
狀態僅 `working → accepted → finished`、`working → cancelled`；一切終端狀態拒絕全部操作。

### 場景 1.1 正常全程（正例）
1. owner 簽 `create_task`（合法 digests、owner≠writer）→ 可觀察：狀態 `working`，事件序列含
   `task_created`、`vm_scheduled`。
2. writer 寫入效果進 outbox，簽 `submit_evidence`，其 `evidence_digest` = kernel 依
   contract/env/vm_spec/artifact/outbox 計算值 → 可觀察：`evidence_submitted`，狀態仍 `working`。
3. owner（≠writer）簽 `accept` → 可觀察：狀態 `accepted`，事件含 `outbox_fire_requested`。
4. owner 或 writer 簽 `finish` → 可觀察：狀態 `finished`，事件含 `vm_destroyed`。
5. 對已 `finished` 的任務重送 1–4 任一操作 → 全部拒絕、零副作用（狀態與 journal seq 不變）。

### 場景 1.2 取消路徑
1. `create_task` 後、交證據前簽 `cancel_task`(owner) → 狀態 `cancelled`，outbox 丟棄不發射，`vm_destroyed`。
2. `cancelled` 後送 `submit_evidence`／`accept`／`finish` → 全拒。

### 場景 1.3 非法躍遷全矩陣（狀態機正反例）
- 對每狀態 × 每操作（六操作）各送一次，斷言：合法組合恰為 contract `states.outgoing` 所列，
  其餘全部拒絕且狀態、觀測 seq 不變，拒絕訊息含規則代碼。

標註：**與現況不符（部分覆蓋）**。舊系統 `tests/usage_simulation.rs` 的
`stage_lifecycle_matrix_*` 四個測試（absent/ready/blocked/offered/taken/handed_in/merging/done/archived
× plan/offer/take/release/done/prove/accept/archive/settle/retract 全矩陣）與
`bounded_action_sequences_and_resend_noop`、`real_user_journey_plan_to_archived_with_file_condition`
覆蓋了「狀態機正反例＋端到端劇本」骨架，但狀態名與操作集與 contract 六操作不是同一套
（舊系統 `done` 是 verdict 計畫的完成態、`archived` 是終端；contract 終端是 `finished`/`cancelled`，
且無 offer/take/release/archive 概念）。骨架可移植，語意須對齊（見 D1、D2）。

## 第 2 條：證據凍結

預期：`submit_evidence` 後 writer 不可再追加 outbox 效果（凍結）；`reject_evidence` 清證據並解凍；
`accept` 只在 `evidence_digest != none` 且等於 kernel 計算值時發生；證據錯誤（摘要不符）一律拒。

### 場景 2.1 凍結與拒絕追加
1. `create_task` → writer 追加效果 E1 → E1 在 outbox（`pending`）。
2. writer 簽合法 `submit_evidence` → 再次追加效果 E2 → 拒絕，outbox 內容與摘要不變，拒絕留痕含規則代碼。

### 場景 2.2 退回解凍返工
1. 在 2.1 之後 owner 簽 `reject_evidence`（reason 非空）→ `evidence_digest=none`。
2. writer 再追加 E2 → 成功入 outbox；重算摘要後可再次 `submit_evidence`。

### 場景 2.3 無證據接受／錯摘要接受
1. 未交證據時 owner 簽 `accept` → 拒絕。
2. 交證據時摘要 ≠ kernel 計算值（竄改任一 preimage 欄位）→ `submit_evidence` 拒絕，狀態不變。

標註：**部分覆蓋＋與現況不符**。舊系統在 `usage_simulation.rs` 的
`prove_failure_then_fix_recovers_and_unoffered_take_is_refused` 覆蓋「prove 失敗留在 taken、修復後重 prove、
observe 可見失敗」，`tests/orderdef_behavior.rs` 的 `per_condition_failure_blocks_prove`、
`tests/product_behavior.rs` 的 `async_prove_failure_visible_and_retryable` 同理。但舊系統沒有
「交證據後凍結 outbox」「退回解凍」「摘要等於 kernel 計算值」三個語意：其 prove 是逐條件執行命令、
結果由系統判定 `handed_in`，證據摘要/blob 綁定不在舊系統（見 D3、D4）；
Lean `minimal-core` 有凍結語意（`submitEvidence` 只收 `currentDigest`），但舊 Rust 系統未實作該面。

## 第 3 條：效果兩段（outbox）

預期：效果只在 `working` 且未凍結時入 outbox；未 accept 前不發射（狀態停 `pending`）；
`accept` 才交 host gateway 發射；`reject_evidence`／`cancel_task` 永不發射；
發射狀態機 `pending→sending→sent→acknowledged|failed|unknown` 持久化，`remote_irreversible` 至多一次。

### 場景 3.1 兩段發射
1. 建立任務，writer 追加 E1、E2 入 outbox → 斷言外部系統（測試替身）未收到任何效果，狀態皆 `pending`。
2. 交證據 → 斷言仍未發射（凍結只鎖追加、不發射）。
3. owner `accept` → gateway 開始投遞；斷言 E1、E2 各被投遞一次，狀態遷移至 `sent`/`acknowledged` 且可重讀。

### 場景 3.2 退回／取消永不發射
1. 入 E1 後 `reject_evidence` → E1 留在 outbox `pending`（可隨返工再交），斷言未發射。
2. 另一任務入 E1 後 `cancel_task` → E1 丟棄，斷言未發射、gateway 無記錄。

### 場景 3.3 崩潰歧義
1. `remote_irreversible` 效果在 `sending` 時殺 gateway 行程 → 重啟後該效果狀態 `unknown`，
   不自動重送；`remote_idempotent` 效果可用同一 `idempotency_key` 安全重送且替身端不重複執行。

標註：**缺失**。舊工作系統沒有 outbox／效果發射面（其 `settle`/merge 是在本機檔案系統合併 staged
changes，`tests/mcp_behavior.rs` `work_settle_*`；證明通過即在本機落地，不經兩段閘門）。
僅 `dev-archive/design/minimal-core/` Lean 模型與 contract 有此語意，尚無可執行場景資產（見 D5）。

## 第 4 條：身分與權限

預期：封閉命令清單外一律拒絕且零副作用；身分 = 已驗 Ed25519 指紋（呼叫者自報 role/session 不算數）；
`accept`/`reject` 僅 owner 且 ≠ writer；簽名無效、seq/nonce 重播、epoch 過期一律拒；拒絕留痕含規則。

### 場景 4.1 未知方法與角色偽裝
1. 以 owner 鑰簽未知方法 `delete_task` → 拒絕，journal seq 不變，無副作用。
2. 以 writer 鑰但信封自報 `role=owner` 簽 `accept` → 拒絕（角色以指紋登記為準）。
3. 以任意 session 字串（無鑰）呼叫 `accept` → 拒絕。

### 場景 4.2 簽名／序號／epoch
1. 簽名竄改一字 → 拒絕。2. 同一 `(seq, nonce)` 重送同一合法命令 → 第二次拒絕（重播），零副作用。
3. `epoch` 過期 → 拒絕。4. owner == writer 的 `accept` → 拒絕含分離規則代碼。

標註：**部分覆蓋＋與現況不符**。`tests/auth_behavior.rs` 覆蓋偽造簽名／未簽名、過期憑證雙時鐘、
憑證綁錯 session、`self_accept_by_owner_key_and_unsigned_accept_are_refused`；
`tests/usage_simulation.rs` 覆蓋 session 字串層級的「不能自己驗收」與未 offer 不可 take。
差異：舊系統身分是 session 字串＋能力憑證（HMAC/legacy 相容路徑並存，見
`auth_behavior.rs` `legacy_hmac_credential_accepts_new_signature`），不是 contract 的
「指紋即身分、逐筆 Ed25519 信封驗」；seq/nonce 重播防護在舊系統以「重送不進狀態、journal seq 不變」
間接覆蓋（`bounded_action_sequences_and_resend_noop` 斷言 `observe_seq` 不變），
但無 epoch 欄位與命令信封（見 D6、D7）。

## 第 5 條：帳本性質

預期：append-only（不改寫既有記錄）、同輸入同 fold（確定性投影）、checkpoint 驗簽後恢復到同一 tip、
已 ack 的記錄崩潰後不丟；中段損壞 fail-closed 不截斷；未達 durable watermark 的尾部才可丟棄。

### 場景 5.1 append-only 與 fold 確定性
1. 寫入 N 筆合法命令，記錄每筆 `record_hash` 與 journal 檔雜湊。
2. 重放整段 journal 兩次 → 兩次 fold 結果（狀態＋root hash）逐字相等；任一既有記錄被改一字 →
   重放 fail-closed，不得默默跳過（中段損壞時）。

### 場景 5.2 checkpoint 恢復
1. 寫入後打 checkpoint → 殺行程 → 以 checkpoint＋journal 前綴重啟 → 狀態與 tip hash 與崩潰前一致。
2. 出示未簽名／竄改簽名的 checkpoint → 拒絕啟動。

### 場景 5.3 崩潰切點
1. 在每筆寫入的 sync 前後切點各注入崩潰（fault journal）→ 已 ack 記錄全在；未 ack 者可能丟失，
   但恢復後狀態必是某個完整前綴，不得出現半筆。
2. 尾部 torn write → 只保留完整前綴；watermark 之下損壞 → fail-closed。

標註：**已有場景覆蓋（子項部分缺失）**。`tests/product_behavior.rs`：
`tampered_journal_is_not_silently_accepted`、`migrate_restamps_chain_and_detects_tamper`、
`memory_journal_engine_replays_in_memory`、`replay_journal_binary_agrees_with_library`、
`checkpoint_failure_surfaces_as_error`、`lifecycle_and_recovery_roundtrip`；
`tests/dst_fault_backend.rs`（lost/torn/kill-at-boundary）、`tests/dst_seeded.rs`（seeded crash enumeration）；
`tests/journal_fixture_replay.rs` 與 `tests/itf_replay.rs`（fixture 重放、tamper 拒絕）；
`tests/compat_behavior.rs`（checkpoint 跨版本、segment rotation）。
缺失子項：checkpoint 未簽名拒絕（舊系統 checkpoint.json 為 unsigned 衍生物，靠 journal 重放恢復，
見 D8）、「已 ack 必同交易提交」在舊系統以 journal append 近似、無 signed watermark 欄位（見 D9）。

## 第 6 條：執行面

預期：每任務一台全新 Firecracker microVM（jailer/seccomp/cgroups/唯讀 rootfs/無 host mount/預設無網路、
只經 vsock 窄 API）；writer 鑰僅任務作用域注入 VM，owner/kernel 私鑰永不入 VM；
`finish`/`cancel` 終端銷毀 VM；VM 無權威，效果發射只認內核判定。

### 場景 6.1 隔離探測
1. 建立任務 → 進 VM 探測：無 host 檔案可見、無法連外網（除經 host 代理白名單）、
   無 owner/kernel 私鑰檔、只有 writer 鑰且作用域 = 本任務。
2. 以 writer 鑰在 VM 內直送 `accept` → 拒絕（角色不符）；偽造 vsock 訊息聲稱已完成 → 內核不採信，
   須經 `submit_evidence` 且摘要合格才進證據。

### 場景 6.2 終端銷毀與不複用
1. `finish` 一個任務 → VM 行程消失、暫態磁碟清除；下個任務取得全新 VM（不同 vm_id、無前任檔案）。
2. 任務執行中殺 VM → 任務停留 `working`、證據未成立，可重派新 VM 續跑（不自動 accept）。

標註：**缺失＋與現況不符**。舊系統無 VM 面：執行是本機 subprocess 跑條件命令
（`usage_simulation.rs` 以真實檔案條件 `test -f` 代替；`tests/mcp_behavior.rs`
`prove_runs_in_server_cwd` 更明示 prove 在 server cwd 執行）。隔離、vsock、金鑰注入、
銷毀皆無場景資產，contract 本身亦標 `design_only`（見 D10）。

## 第 7 條：多機行為

預期：兩人多機下同一工單雙領取必一敗（租約＋防舊令牌）；斷線重連後重送/續傳不重不丟；
快照跨機還原可續跑，且還原強制重鑄身分、同快照雙還原互不相認（252 第十之六點五、第十一之 7）。

### 場景 7.1 雙領取互斥
1. 兩台機器（兩個獨立行程/目錄）同時對同一工單送 `create_task` 後的領取命令 →
   恰一成功、另一以「已被領取」拒絕，拒絕留痕；成功者租約 epoch 較新。
2. 舊租約持有者在租約過期後送寫命令 → 拒絕（防舊令牌）。

### 場景 7.2 斷線重連
1. A 寫入命令取得 ack 後斷線；期間 B 寫入；A 重連以雙邊已驗 tip 續傳差異 →
   兩邊 fold 收斂同 tip，A 已 ack 記錄不重複入帳（冪等鍵去重）。

### 場景 7.3 快照還原續跑與重鑄
1. 任務執行中凍結快照 → 封裝傳到另一台機器還原 → 新機器身分、writer 鑰、會話憑證、種子全異於原機；
   原身分寫命令被拒；新身分可續跑同一任務至 `submit_evidence`。
2. 同一快照還原到兩台機器 → 兩實體互不相認（身分不同；一方的寫入不被另一方接受為同一主體）。

標註：**缺失**（單機子項除外：`usage_simulation.rs` 的重送 no-op 與 `tests/mcp_behavior.rs`
`doctor_reports_replica_divergence_fail_closed`、`locked_board_serves_readonly_snapshot_and_refuses_writes`
觸及單機多行程的收斂/鎖定，但無雙機、無租約互斥、無快照還原場景）。舊系統部署形狀是單機 stdio MCP，與多機預期不符（見 D11、D12）。

## 第 8 條：可用行為

預期：本機全套一鍵起停（devenv）；正常路徑頁面/介面可達；每個拒絕必留痕，寫明哪條規則擋的（可讀原因）。

### 場景 8.1 一鍵起停
1. 乾淨環境執行 devenv 一鍵啟動 → 內核＋執行面＋介面皆就緒、健康探測全綠。
2. 一鍵停止 → 行程全退、再啟動後狀態由帳本恢復（不丟已 ack）。

### 場景 8.2 拒絕留痕可讀
1. 觸發第 4 條任一拒絕（偽造簽名、重播、非 owner accept）→ 回應含人類可讀原因＋規則代碼，
   且 audit/journal 有對應拒絕記錄（pre-auth 拒絕可為聚合計數，見 contract audit 規則）。

標註：**部分覆蓋**。拒絕可讀：`usage_simulation.rs` 的矩陣對每個拒絕斷言含關鍵字
（如「不能自己驗收」「不能接」），覆蓋此子項的精神，但舊系統訊息是中文散文、無規則代碼，
與 contract 的 `reason_code`/typed audit 不一致（見 D13）。MCP 介面可達由
`tests/mcp_behavior.rs`（stdio 全生命週期、tools/list 一致性）覆蓋。devenv 一鍵起停：
根目錄 `devenv.nix` 僅有 `hello` 範例 script 與 enterShell 骨架，無起停全套的場景或驗證（缺失）。

---

## 差異清單（待裁示，不自行裁決）

> 每條格式：現況（舊系統已觀察行為）／預期（Lean＋contract）／待裁示問題。
> 本盤點不對 utree 目標做實作判定；下列「現況」僅指既有測試資產證明過的舊系統行為。

- **D1 生命週期狀態集不對齊**：現況階段狀態為 absent/ready/blocked/offered/taken/handed_in/
  merging/done/archived，操作為 plan/offer/take/release/done/prove/accept/archive/settle/retract；
  預期狀態僅 working/accepted/finished/cancelled，操作六種（create/submit/reject/accept/finish/cancel）。
  待裁示：新內核是否以六操作為唯一外介面，舊 offer/take/archive 語意全數映射或廢棄？
- **D2 終端定義不對齊**：現況終端是 `archived`（可自 archive 再送 archive 為 no-op 成功，
  `model_step` 明列）；預期終端 `finished`/`cancelled` 一切操作拒絕（含重送成功路徑）。
  待裁示：歸檔在新語意是終端狀態還是終端後的一次讀模型動作？
- **D3 證據模型不對齊**：現況 prove = 系統在 host 執行條件命令、全過即 `handed_in`，無摘要欄位；
  預期證據 = writer 送出等於 kernel 計算的 `evidence_digest`（綁 contract/env/vm_spec/artifact/outbox）。
  待裁示：條件執行結果如何折算為該摘要（誰執行條件、摘要 preimage 加什麼）？
- **D4 凍結語意缺失**：現況 `handed_in` 後仍可（經 release/settle）改動，prove 失敗可直接重 prove；
  預期交證據即凍結 outbox 追加，唯 reject 解凍。待裁示：舊 release 語意是否併入 reject？
- **D5 效果發射面缺失**：現況無 outbox，prove 通過即本機落地/可 settle，無兩段發射；
  預期 accept 才發射、reject/cancel 永不發射、狀態機含 `unknown`。
  待裁示：舊 settle/merge 與新 outbox gateway 的關係（取代或並存）？
- **D6 身分模型不對齊**：現況 session 字串＋能力憑證（HMAC legacy 並存、derived session seed）；
  預期指紋即身分、逐筆 Ed25519 信封、`params_hash`/`command_id` 去重、server 不代簽。
  待裁示：legacy HMAC 相容路徑在新內核是否保留（252 11.1 第 4 條「安全硬化不得放寬」與相容的界線）？
- **D7 重播/過期語意位置不對齊**：現況重播防護是行為層不變量（重送不進狀態、seq 不變）＋憑證過期雙時鐘；
  預期是信封層 seq/nonce/epoch 欄位逐筆驗。待裁示：舊行為層 no-op 是否足夠，或必須升級到信封層？
- **D8 checkpoint 權威性不對齊**：現況 checkpoint.json 為 unsigned 衍生物、權威在 journal 重放
  （且 `journal_fixture_checkpoint_skip_tolerates_tampered_prefix_but_migrate_refuses` 容忍前綴竄改）；
  預期 checkpoint 簽名必驗、綁 log 前綴，未簽名拒絕。待裁示：現況容忍路徑保留與否？
- **D9 durable watermark 缺失**：現況 ack 後靠 journal fsync 語意（dst fault 測試有覆蓋切點），
  無 signed watermark 欄位、無「watermark 下損壞 fail-closed」明文測試子項；
  預期 checkpoint 含 tip/watermark 簽名紀律。待裁示：watermark 落在 checkpoint 還是每筆 ack？
- **D10 執行面形狀不對齊**：現況 prove 在 server cwd 以本機 subprocess 執行、無隔離、無 VM；
  預期每任務 Firecracker microVM、vsock 窄 API、金鑰分域、終端銷毀。
  待裁示：第 0–2 階（252 9.2）先以何種執行面形態凍結行為門，VM 是否延後？
- **D11 多機面缺失**：現況單機 stdio 多行程（真值在單一 engine dir），無雙領取租約、無差量同步、
  無快照還原；預期兩人多機互斥領取＋斷線續傳＋還原重鑄。
  待裁示：場景 7.1–7.3 在哪一階才要求實作通過（階梯 A 只凍結場景，還是同階要求跑通）？
- **D12 部署形狀不對齊**：現況 devenv.nix 僅範例骨架、MCP stdio 直連；預期 devenv 一鍵起全套、
  中央瘦件（中繼）不持資料。待裁示：一鍵起停的「全套」範圍（內核單行程？含 VM/host？）。
- **D13 拒絕的可讀形式不對齊**：現況拒絕訊息為中文散文關鍵字（測試以關鍵字包含斷言）；
  預期 typed audit 附 `reason_code`、拒絕留痕可聚合（pre-auth 不逐筆入簽章帳）。
  待裁示：reason_code 清單由誰定（contract 尚無此清單），散文訊息保留為輔助顯示？

## 盤點證據索引

- 生命週期矩陣與序列：`tests/usage_simulation.rs`（`stage_lifecycle_matrix_*`、
  `bounded_action_sequences_and_resend_noop`、`real_user_journey_*`、`prove_failure_then_fix_*`）
- 身分/授權：`tests/auth_behavior.rs`、`tests/credential_reopen.rs`
- 帳本/恢復/故障注入：`tests/product_behavior.rs`、`tests/compat_behavior.rs`、
  `tests/dst_fault_backend.rs`、`tests/dst_seeded.rs`、`tests/journal_fixture_replay.rs`、`tests/itf_replay.rs`
- MCP 可用面：`tests/mcp_behavior.rs`
- 意圖/工單定義閘門（與八條間接相關，未列入覆蓋）：`tests/intent_behavior.rs`、`tests/orderdef_behavior.rs`
- 預期真值來源：`dev-archive/design/product-kernel/kernel-contract.json`、`dev-archive/design/minimal-core/`

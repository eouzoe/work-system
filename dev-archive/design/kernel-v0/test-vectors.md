# 第 0 階測試向量：身分與密碼協議＋測試向量情境（wo-002）

狀態：紙上規格（第 0 階），供第二人獨立驗證；未定事項一律標「未決」，不在此文件裁決。
依據單一事實來源：
- `dev-archive/design/product-kernel/kernel-contract.json`（`design_only`，命令信封、三演員、六操作、七不變量）
- `dev-archive/design/minimal-core/README.md`（Lean 模型 v0.1 語意，只談純轉移，不談簽章／持久化）
- `dev-archive/research/252-root-design.md` 第九、十、十一節（未定問題、內核邊界、行為清單）

> 範圍聲明：本文件只定義第 0 階最小協議與情境向量。金鑰生成、序號規則、epoch 推進規則等細節凡來源未定版者，均列入第 3 節未決點，不在此發明。

## 1. 第 0 階最小協議規格

### 1.1 三級身分（對齊 252 一節＋十節憑證矩陣，細化 contract 三演員）

身分即已驗 Ed25519 公鑰指紋；呼叫者自述的 role／actor／session 字串永不權威（contract `command_envelope.rules[0]`、不變量 7）。

| 級 | 主體 | 私鑰所在 | 簽發／登記 | 作用域與失效 |
|---|---|---|---|---|
| L0 組織根鑰 | 組織（人／組織身分） | 離線或硬體保管，永不出持有邊界（252 一.1、十節） | 自我錨定，為最高信任根 | 簽發成員登記與裝置登記；撤銷走登記記錄（`key_lifecycle` 事件）。根鑰本身的保管／備份／恢復制度屬組織責任（252 十節「制度面」），協議只驗簽名鏈 |
| L1 裝置鑰 | 機器（每台一對 Ed25519 簽章鑰，252 另提 X25519 加密鑰，第 0 階只用簽章） | 裝置本機系統金鑰庫／TPM，中央與雲端永遠拿不到（252 一.1、十節） | 裝置產生鑰對 → L0 簽登記記錄入帳（`register_device`，252 十節憑證矩陣「人→裝置」行）；登記鏈由內核驗 | 登記被撤銷即整裝置失效；epoch 推進後舊 epoch 命令拒絕（見 1.2） |
| L2 任務 writer 鑰 | 單一任務的執行 agent（contract `writer`） | host 按工單鑄造，經窄通道注入 VM；owner／kernel 私鑰永不入 VM（contract `vm_contract.rules`、不變量 5） | host 鑄造並綁 `task_id`；鑄造記錄的入帳形狀見未決點 U-07 | 單任務作用域：只能簽發該 `task_id` 的 writer 命令（`submit_evidence`、`finish` 的 writer 分支）；跨任務、跨工單一律越權拒絕；任務終端（finished／cancelled）或 VM 銷毀即廢 |

角色對照（不新增第四演員）：contract 的 `owner` ＝ L0/L1 合成的主體（host 側已認證人類，對應「人→裝置」登記後的成員裝置鑰在 host 側的用法）；`writer` ＝ L2；`kernel` signer ＝ 內核簽 checkpoint／稽核信封／VM 生命事件，私鑰只在 host（contract `actors.kernel`）。

外包登入（Lark／GitHub／密碼等產品層帳號）**不是**第 0 階身分：只證明產品帳號，帳號↔成員↔裝置鑰綁定在產品層，成員登記必須由 L0 根鑰簽，不得自簽入內核（252 十節「登入分兩個」）。偷登入態無裝置簽名即簽不出命令（向量 A8）。

### 1.2 入帳信封欄位（沿用 contract，不增減第 0 階最小面）

每筆入帳命令必帶（contract `command_envelope.required_fields`，全欄缺一拒絕）：

| 欄位 | 語意 | 第 0 階驗證規則 |
|---|---|---|
| `domain_separator` | 協議域隔離標籤（如 `K0` 類字串，exact 值未決 U-01） | 與本實例約定值不符 → `ERR_DOMAIN_MISMATCH` |
| `method` | 封閉命令集成員（見 1.4） | 不在封閉清單 → `ERR_UNKNOWN_METHOD`（default deny） |
| `task_id` | 目標任務 | 未登記任務 → `ERR_TASK_UNREGISTERED`（向量 A6）；`create_task` 首見除外 |
| `principal_key_id` | 簽名人公鑰指紋 | 必須能在登記鏈上解析到 L0/L1/L2 主體，否則 `ERR_UNKNOWN_PRINCIPAL` |
| `role` | 聲稱角色（僅供判定輸入，權威來自指紋對應的登記角色） | 指紋角色與 `role` 不符 → `ERR_ROLE_MISMATCH`；caller 字串永不權威 |
| `seq` | 主體序號（per-principal 單調，見未決 U-02） | 重複／倒退 → `ERR_SEQ_REPLAY`（向量 A2） |
| `nonce` | 一次性隨機值，持久化去重 | 已見 → `ERR_NONCE_REPLAY`（向量 A2） |
| `command_id` | 命令全域唯一 id（派生規則未決 U-03） | 已入帳 → 冪等 no-op 或 `ERR_COMMAND_DEDUP`（見未決 U-03，二擇一待裁） |
| `params_hash` | 參數字節的 BLAKE3-256（canonical domain-separated encoding，contract `evidence_digest.algorithm` 同法） | 與實際參數雜湊不符 → `ERR_PARAMS_HASH_MISMATCH` |
| `issued_at` | 簽發時刻（牆鐘，只作過期判斷顯示，不進正確性，252 三節） | 不作正確性依據（見未決 U-04） |
| `epoch` | 簽發者 epoch（金鑰輪換世代） | 小於現行 epoch → `ERR_EPOCH_STALE`（向量 A5）；大於現行 → 未決 U-05 |
| `signature_ed25519` | 對上述欄位 canonical 編碼的 Ed25519 簽名 | 驗不過 → `ERR_BAD_SIGNATURE`（向量 A1）；伺服器永不代簽（contract 規則 3） |

canonical 編碼細節（欄位順序、長度前綴、版本欄）沿用 contract `append_only_log.canonical_encoding`，exact 字節形狀未決 U-01。`seq` 的編號空間（per-principal／per-task／全域）contract 未明定，未決 U-02。

### 1.3 命令邊界：只記邊界事件（增量）

252 九.2 第 0 階定義：「命令邊界（只記完成態）」；252 三節：帳本「只記邊界事件的增量」；252 十一.1 凍結行為以 contract 六操作＋Lean 語意為準。

- 入帳單位＝邊界事件：任務建立、證據提交／退回、接受、完成、取消，及身分生命事件（登記／撤銷／輪換，contract `audit.typed_payloads.key_lifecycle`）、VM 生命事件（scheduled／started／finished／destroyed，contract `vm_contract.lifecycle_events`）。VM 內部細步（Lean 的 fork／buffer／commit／abort 視圖步）**不**逐筆入帳，第 0 階只記其邊界結果（見第 3 節差異 D-01）。
- 每筆邊界事件與其稽核事件同一個 durable transaction 提交，`fdatasync`／durable watermark 之後才 ack（contract `append_only_log.ack_rule`、不變量 6）；預授權拒絕只走有界、限流、可聚合丟棄的計數器，不要求每筆未授權請求寫 signed log（contract `audit.pre_auth_rejections`）。
- 帳本寫入即 append-only 雜湊鏈（`seq` 單調自 1、`prev_hash` 鏈、host-signed，contract `append_only_log.chain`）；同裝置同 `seq` 兩筆＝分叉證據，自動凍結裝置並廣播證據（252 一.2）。第 0 階向量 A7 只驗「偵測到分叉即拒絕並凍結」，凍結的傳播範圍未決 U-06。

### 1.4 第 0 階封閉命令集（contract 六操作為外介面）

`create_task`（owner）、`submit_evidence`（writer）、`reject_evidence`（owner）、`accept`（owner）、`finish`（owner_or_writer）、`cancel_task`（owner），前置條件、轉移、事件全依 contract `logical_operations`。Lean 九命令為內部語意來源（兩段 outbox、凍結、摘要綁定），不直接對外（252 十節「對齊結論 1」）。

## 2. 測試向量情境（12 條起）

執行約定：每條向量給定初始 fold（帳本投影）與一筆候選信封，內核驗證端輸出「准／拒＋理由代碼」。理由代碼為第 0 階彙總命名（contract 只定義 decision＋reason_code 欄位，exact 代碼表未決 U-08），實作可對應到等價代碼，但向量必須能區分下列各碼。拒絕必須零副作用：不入帳、不改 fold、不發射效果（Lean：其餘一律 `none`，零副作用；contract 不變量 4）。

### 2.1 正常情境（4）

#### V1 良參數完整生命週期（建立→交證據→接受→完成）
- 輸入：owner（L1 裝置鑰，登記鏈完整）簽 `create_task{task_id=T1, contract/env/vm_spec digests 合法, owner≠writer}`；writer（L2，作用域 T1）簽 `submit_evidence{eh=內核當前摘要}`；owner 簽 `accept`；owner 或 writer 簽 `finish`。全程 `seq` 遞增、`nonce` 未見、`epoch` 現行、簽名正確。
- 預期：四筆全准，依序入帳；stage `working→working(證據)→accepted→finished`；outbox 僅在 accept 時併入 fired 並交 host gateway；finish 銷毀 VM。`OK`
- 依據：contract `create_task`／`submit_evidence`／`accept`／`finish` 前置與轉移、不變量 1/3/4；Lean `reachable_finished_of_valid`（良參數必可達 finished）、`accept_effect`（只把 outbox 變 fired）、`reachable_accepted_evidence_digest`。

#### V2 交證據後退回返工再交（凍結／解凍）
- 輸入：V1 前兩步成立後，owner 簽 `reject_evidence{reason≠空}`；writer 再次以新摘要（返工後 outbox 已變）簽 `submit_evidence`。
- 預期：兩筆全准；reject 清 `evidence_digest` 並解凍 writer；第二次 submit 的 `eh` 是返工後的新摘要，與第一次不同亦可。`OK`
- 依據：contract `reject_evidence`（working→working 證據清除、解凍）、不變量 3；Lean `reject_clears_evidence`、負例矩陣「reject 後可返工再完成」。

#### V3 取消任務（效果永不發射）
- 輸入：stage=working、outbox 非空、無證據時，owner 簽 `cancel_task`。
- 預期：准；stage→cancelled（終端）、outbox 丟棄不發射、VM 銷毀；其後任何命令全拒。`OK`
- 依據：contract `cancel_task` 效果、不變量 4；Lean `cancel_leaves_fired`（取消不動 fired）、`terminal_no_outgoing`。

#### V4 已驗命令重送冪等（斷線重連）
- 輸入：同一筆已入帳的 `submit_evidence` 信封以相同 `command_id`／內容雜湊原樣重送（新傳輸通道、相同簽名）。
- 預期：no-op——不重複入帳、不重複凍結、不改變 fold；回原收據。`OK_IDEMPOTENT_NOOP`（或 `ERR_COMMAND_DEDUP`，依 U-03 裁決，效果相同：零副作用）
- 依據：252 三節「冪等：以內容雜湊為冪等鍵，重播、斷線重連全部是 no-op」；contract 不變量 7（`command_id` dedup）。注意：此為內容層冪等，與 A2 的 seq／nonce 重播拒絕分工不同（A2 是新簽名但序號重用）。

### 2.2 攻擊情境（8）

#### A1 偽造簽名
- 輸入：信封欄位全合法，但 `signature_ed25519` 經竄改 1 bit（或由攻擊者自鑄鑰對簽署，`principal_key_id` 指向不存在／未登記指紋）。
- 預期：拒，零副作用。`ERR_BAD_SIGNATURE`／`ERR_UNKNOWN_PRINCIPAL`（指紋不在登記鏈時後者優先，順序未決 U-08）。
- 依據：contract `command_envelope.rules`（default deny：missing/invalid signatures）、不變量 7；252 十節「裝置→內核：逐筆驗」。

#### A2 重播（seq／nonce 重用）
- 輸入：攻擊者截獲一筆已入帳的合法 `accept` 信封，原樣重送給內核（或以同一 `seq` 換新 `nonce` 重簽）。
- 預期：拒。原樣重送且 `command_id` 相同 → 冪等 no-op（V4）；新 `command_id` 但 `seq`／`nonce` 已見 → `ERR_SEQ_REPLAY`／`ERR_NONCE_REPLAY`，零副作用，不二次發射效果。
- 依據：contract `command_envelope.rules`（expired or replayed nonce/seq default deny）、不變量 7（persistent epoch/seq＋command_id dedup）；252 十節憑證矩陣「重播（seq/nonce 重用）拒」。

#### A3 越權（writer 簽 owner 命令）
- 輸入：L2 writer 鑰（作用域 T1）簽 `accept{T1}`，簽名本身正確、seq/nonce 新鮮；或 writer 鑰簽另一任務 T2 的 `submit_evidence`。
- 預期：拒，零副作用。`ERR_FORBIDDEN_ROLE`／作用域外 `ERR_SCOPE_VIOLATION`。
- 依據：contract `logical_operations` 每操作 `actor_role`（accept 僅 owner）、不變量 2（writer 永不持 owner 權限）、任務記錄 `writer_key_id` 作用域不變量；252 十節「host→VM：任務範圍外拒」。

#### A4 作者自驗（writer＝owner 同指紋自籤 accept）
- 輸入：同一主體以既是登記 writer 又聲稱 owner 的雙重身分（或 owner_key_id＝writer_key_id 的 `create_task` 參數）請求 `accept`；證據存在、摘要正確。
- 預期：事前防線——`create_task` 時 `owner_key_id≠writer_key_id` 不符即拒建（`ERR_SELF_VERIFICATION`）；若帳本已有，才在 accept 時拒。零副作用。
- 依據：contract `task_record.invariants[0]`、`accept.preconditions`、不變量 2；Lean `ValidParams`（寫者≠驗收者明列前置）、`accept_token_ne_writer`、變異測試「刪 accept 自驗守衛必使 build 失敗」。

#### A5 過期 epoch
- 輸入：主體已輪換至 epoch=5（撤銷或輪換事件已入帳），攻擊者／舊裝置以 epoch=4 的合法簽名（鑰仍在簽名上有效）送 `cancel_task`。
- 預期：拒，`ERR_EPOCH_STALE`，零副作用。epoch=現行才往下驗。
- 依據：contract 命令信封含 `epoch`、不變量 7（persistent epoch）、`command_decision` 稽核載荷含 epoch；252 一.3（epoch 金鑰輪換）、十節「epoch 過期拒」。

#### A6 工單（任務）未登記
- 輸入：合法 owner 簽名、`method=submit_evidence`（或 accept），但 `task_id` 從未 `create_task` 入帳；或已終端任務的後續命令。
- 預期：拒，`ERR_TASK_UNREGISTERED`（終端任務為 `ERR_TERMINAL_STATE`），零副作用。
- 依據：contract `create_task.preconditions`（task_id not seen；其餘命令的 state 前置）、不變量 1（每個狀態改變必須是已驗命令結果）；Lean `validate_coupling` 的 stage 守衛（終端無出邊 `terminal_no_outgoing`）。

#### A7 分叉同序號（同裝置同 seq 兩筆）
- 輸入：裝置 D 已以 seq=42 入帳一筆簽名事件 E1；隨後 D（或冒用其鑰者）送 seq=42 的另一筆合法簽名事件 E2（`prev_hash` 相同、內容不同），兩筆皆無法由單鏈同時容納。
- 預期：第二筆拒，`ERR_FORK_DETECTED`；觸發裝置凍結並保留雙簽證據待廣播（廣播範圍未決 U-06）；既有鏈不被改寫、不自動合併。
- 依據：252 一.2「同裝置同序號兩筆＝分叉證據，自動凍結該裝置並廣播證據」、三節「衝突 surface，不自動吞」；contract `append_only_log.chain`（seq 單調、prev_hash 鏈）隱含此拒絕。

#### A8 偷登入態無簽名（外包 session ≠ 唯一憑證）
- 輸入：攻擊者持有產品層外包登入 session（Lark／GitHub 密碼或 session cookie），送一筆字段完整但無裝置私鑰簽名（簽名缺失或以 session 字串冒充）的寫命令，如 `replace_accept`／`accept`；畫面層可顯示「已登入」。
- 預期：拒，`ERR_BAD_SIGNATURE`（缺簽或簽名非登記指紋所出），零副作用；此帳號不得因此取得組織內容讀票（讀票須裝置現場簽，超出第 0 階寫命令面，見 U-09）。
- 依據：252 十節「偷走登入憑證不可能攻擊組織內容」的核心保證、「寫入必須帶裝置私鑰簽名並逐筆驗，登入態只是畫面的門票，簽不出命令」、「外包登入不能自簽成員資格進內核」；contract 不變量 1（no unsigned or session-string path）、7。

## 3. 與既有 minimal-core 的差異與未決點

### 3.1 差異（已定版來源之間的落差，非本文件裁決）

| # | 差異 | minimal-core（Lean v0.1） | contract／252 第 0 階 | 處理 |
|---|---|---|---|---|
| D-01 | 命令粒度 | 細粒度九命令，含 `fork`／`bufferA/B/C`／`commitView`／`abortView` 視圖暫存步（250 傾向逐步入帳） | 粗粒度六操作＋邊界事件增量（252 九.2 第 0 階「只記完成態」） | 以 contract 六操作為外介面、Lean 九命令為內部語意（252 十節對齊結論 1）；視圖步不逐筆入帳，第 0 階向量 A6／V1 只驗邊界 |
| D-02 | 身分模型 | `writer`／`verifier` 只是 Nat，模型內無身分認證；host 必須把已認證主體綁到 token，不可直送 agent 傳入值（README 四） | 三級身分＋ Ed25519 信封驗簽（1.1／1.2） | Lean 定理管「已綁定主體之上的語意不變量」；簽名／登記鏈是 host＋內核驗證端責任，不回溯改 Lean |
| D-03 | 證據摘要 | `currentDigest` 玩具 fold，綁 `contractDigest＋fired/outbox`（README 二） | BLAKE3-256 canonical，綁 contract/env/vm_spec/artifacts/outbox 五元（contract `evidence_digest`） | 1.2 的 `params_hash` 與證據摘要同族但不同欄位；exact preimage 編碼見 U-01 |
| D-04 | 多任務／多機 | 明示未覆蓋（單 agent／單寫者／單任務） | 多機、分叉、同步對帳（252 一至三節） | 向量 A7 只驗單日誌分叉偵測；多寫頭合併明示不做（252 十節「第 0–3 階不做」） |
| D-05 | 持久化 | 明示未覆蓋（純轉移） | signed watermark、checkpoint、fail-closed 恢復（contract `append_only_log.recovery`） | 向量不覆蓋崩潰恢復半（252 十一.1 第 5 條留待實作階） |

### 3.2 未決點（列為未決，不在此發明裁決）

- **U-01 canonical 編碼與 `domain_separator` exact 值**：欄位順序、長度前綴、版本欄、字面標籤未定版（contract 只要求「deterministic binary framing 或 canonical JSON」二選未定）。
- **U-02 `seq` 編號空間**：per-principal／per-task／全域未定；A2／A7 的「同序號」判準依賴此裁決。
- **U-03 冪等重送的結果碼**：`OK_IDEMPOTENT_NOOP`（回原收據）vs `ERR_COMMAND_DEDUP`（拒絕），252 三節說 no-op、contract dedup 語意未明定代碼；V4／A2 依此二擇一。
- **U-04 `issued_at` 與過期判準**：牆鐘只作顯示與過期判斷（252 三節），epoch 邊界之外的時間窗未定；A5 只用 epoch 判過期。
- **U-05 epoch 大於現行值的命令**：接受（未來 epoch 允許）或拒絕（超前拒），來源未定。
- **U-06 分叉凍結的廣播範圍**：凍結僅本機帳本或跨裝置廣播、凍結解除條件未定（252 一.2 只說「自動凍結並廣播證據」）。
- **U-07 L2 鑄造記錄的入帳形狀**：host 鑄造 writer 鑰是否入帳、由誰簽、VM 驗證鑄造序號的欄位未定（252 十節憑證矩陣「host→VM」行只列概念）。
- **U-08 理由代碼全表與優先序**：contract 只定 `decision_reason_code` 欄位存在；A1 中 `ERR_BAD_SIGNATURE` vs `ERR_UNKNOWN_PRINCIPAL` 的優先序、各拒絕碼的 exact 字串未定。
- **U-09 讀取令牌（讀票）第 0 階範圍**：252 十節定義「裝置現場簽短效讀票」，第 0 階是否納入、票的欄位與失效窗未定；A8 只驗寫命令面。
- **U-10 配對流程（252 九.1 第 3 項）**：無中央、無 CA 情況下兩人如何認證第一台裝置（口令／掃碼／實體接觸），第 0 階「只定配對」但流程未定版；L0 根鑰的產生與首台登記的信任建立屬此項。

> 第十二節對照：U-01～U-10 全部談定之前，本文件維持紙上規格狀態，utree 對應目標維持 draft（252 九節「談定一項，utree 才轉正一項」）。

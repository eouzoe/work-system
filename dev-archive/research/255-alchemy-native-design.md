# 255 基於 Alchemy 最新源碼的 CF 原生設計（2026-12-23）

> 依據：alchemy-run/alchemy 最新主線源碼（`packages/cloudflare/src/**`、`packages/alchemy/src/**`）
> ＋ just-be-dev/cafe-stack 消費實例 ＋ 官方 limits 文件（254 第六點五節）。
> 本檔取代 254 的「形狀表」成為施工依據；254 的邊界、身分、規模結論不變。

## 一、Alchemy 源碼給的實際原語（查證結論）

| 原語 | 源碼位置 | 語意 |
|---|---|---|
| `Alchemy.Stack(name, {providers, state}, Effect.gen(...))` | `packages/alchemy/src/Stack.ts` | 具名＋stage 隔離；constructor 是 Effect，plan 期宣告資源、runtime 期回傳 handler（Effectful Constructor） |
| `Cloudflare.Worker(name, {main, env}, Effect/Runtime)` | `Workers/Worker.ts` | 一個 Worker 資源；`env` 宣告 binding 依賴，型別由 `InferEnv` 推出 |
| `Cloudflare.DurableObject`（class） | `Workers/DurableObject.ts` | DO 類別宣告（含 SQLite／KV 儲存、alarm、WebSocket）；實例運行時以 `idFromName` 生成，非 IaC 逐個宣告 |
| `Cloudflare.RpcDurableObject` | `Workers/RpcDurableObject.ts` | DO 的 RPC 介面化：方法即型別化 RPC（取代 HTTP 來回） |
| Binding 模型 | `Workers/Binding.ts`、`BindingLayer.ts` | `Binding.Service[T]`＋`makeBindingLayer`：同一介面有 native binding 實作與 HTTP client 實作可換——**這是退出鎖定的官方縫** |
| `Cloudflare.Queues.Queue`＋`Consumer` | `Queues/Queue.ts`、`Consumer.ts` | 佇列資源（name 自動生成 app-stage-id、jurisdiction 可選 eu/us/fedramp、保留 60s–14d）；Consumer 資源宣告 batch 大小、DLQ（不存在自動建）、並發上限 |
| `Cloudflare.D1Database`＋`CloneDatabase` | `D1/Database.ts`、`CloneDatabase.ts` | D1 資源；**CloneDatabase** 是官方的「複製模板庫」原語——per-org 庫的正解形狀 |
| `Cloudflare.R2.Bucket`＋Binding | `R2/Bucket.ts` | 物件儲存資源，native 與 HTTP 兩種 BindingLayer |
| `Cloudflare.Containers.Container` | `Containers/Container.ts`、`*Application.ts` | 容器177應用資源；容器實例本身是 DO-backed（DurableObjectApplication）——重型 Rust 服務的官方落點 |
| `Cloudflare.Workflows.Workflow` | `Workflows/Workflow.ts` | 平台原生耐久工作流（step 語意）：取代自架 Temporal 的自然候選 |
| 本地運行 | `LocalRuntime.ts`、`LocalD1Gateway.ts`、`LocalWorkerProvider.ts`、`LOCAL_PROVIDERS_URL` | `alchemy dev` 起本地 providers 模擬全套（SQLite 本地閘道等）；測試用 `Test.make` 部署 stage |
| 狀態與物理名 | `PhysicalName`、`Cloudflare.state()` | 資源名自動生成（app-stage-id 形狀）；state 與資源分離，adopt／漂移檢測有現成機制 |

## 二、架構如何「契合 CF」重新設計（每條對應上面的原語）

### 2.1 Stack 分層（IaC 只宣告類別，不宣告實例）

```
alchemy.run.ts
└─ Stack(projects, { providers: Cloudflare.providers(), state: Cloudflare.state() })
   ├─ ApiWorker        = Cloudflare.Worker("Api", ..., Effect HttpApi)      ← 邊界：驗簽＋轉發
   ├─ KernelDO         = Cloudflare.DurableObject("Kernel", { sqlite })      ← 權威核心類別
   ├─ DispatchQueue    = Cloudflare.Queues.Queue("Dispatch")                ← 扇出佇列（per-shard 實例由控制面建）
   ├─ DispatchConsumer = Cloudflare.Queues.Consumer(...)                    ← batch/DLQ/並發在宣告裡定死
   ├─ ReadModelDB      = Cloudflare.D1Database("ReadModel")                 ← 模板庫
   ├─ BlobBucket       = Cloudflare.R2.Bucket("Blobs")
   ├─ SearchContainer  = Cloudflare.Containers.Container(...)               ← 觸發後才開（Rust 搜尋）
   └─ Website          = Cloudflare.Website.Vite(...)                       ← Effect UI 前端
```

規則：IaC 宣告的是**類別與模板**（個位數）；org／shard 實例是運行時資料（DO `idFromName`、D1 由 CloneDatabase 流程複製模板庫後綁定、佇列由控制面 API 冪等建立）。這正是源碼的 `CloneDatabase` 與 DO 實例語意要表達的事。

### 2.2 Binding 交換即鎖定退出（不用重寫程式）

每個跨界介面先定義 `Binding.Service[T]`，再提供兩種 Layer：

- `*Binding`（native）：同帳號內的 CF binding 直連（DO RPC、Queue sink、R2）。
- `*HttpClient`：走 HTTP 的等價實作（本機 dev、跨帳號聯邦、退出 CF 時的主路徑）。

handler 只依賴介面。換平台＝換 Layer 注入，不改業務碼。DO 間呼叫優先用 RpcDurableObject（型別化方法呼叫，省 HTTP 來回與序列化成本）。

### 2.3 熱路徑貼合限制寫（把官方數字寫進設計，不是事後補救）

| 官方限制 | 設計對策 |
|---|---|
| DO 單物件 ~1,000 req/s 軟上限 | 以 (org, project) 為分片鍵、每分片一 DO；熱分片再以 task 前綴哈希拆；Worker 只轉發不排隊等待 |
| DO alarm 單例（每 DO 至多一個 alarm） | alarm 排程表存 SQLite（到期的事件清單），alarm 觸發後處理到期者並重排下一次——官方範例形狀照抄 |
| DO 儲存 10GB／物件 | 分片本身即上限控制：帳本按 shard 分 DO，blob 一律進 R2 不進 DO；接近上限觸發「分片分裂」（新 shard 註冊進帳本） |
| Queue 單佇列 5,000/s、訊息 128KB | 訊息只放 id＋雜湊引用；per-shard 佇列；`sendBatch` 上限 100 配合 batch 消費；DLQ 必宣告（不宣告＝失敗訊息被丟棄，官方明說） |
| D1 單庫單緒寫入 | D1 只收投影寫入（batch 一次多語句），熱路徑寫入全走 DO SQLite；讀走 read replica |
| Workers 記憶體 128MB、CPU 30s（可調 5min） | 串流處理、禁整包緩衝；重運算（簽名批次驗證、索引合併）下放 Containers 或分塊到 alarm 批處理 |
| 同時外連 6 條 | 扇出分批＋佇列化，不並發直打 |

### 2.4 排程語意的落點（不用 Temporal 的版本）

- 階段推進與定時：DO alarm（持久、會叫醒）。
- 扇出與重試：Queues consumer（batch、DLQ、retryDelay 都在 Consumer 宣告裡）。
- 長流程耐久步驟：Cloudflare Workflows（step 語意，平台原生）作為 Temporal 的替代候選——**P4 時以「Queue＋DO alarm 狀態機」與「Workflows」兩案實測擇一**，介面（命令形狀）不變。
- 本機執行體：runner 以 WSS 撥入 DO 房間、領任務、回報；這條線不經過 Queue（訂閱式），Queue 只管需要耐久排程的派工。

### 2.5 測試與本地同一性

- 本地開發：`alchemy dev`（local providers＋workerd）——與生產同一份 Stack、同一份 handler 程式。
- 單元／場景：Bun＋Vitest 打本地 providers；行為場景（252 第十一節）在此層跑。
- 部署驗收：`Test.make` 部署真 stage 跑 API 測試（cafe 的 `api.test.ts` 形狀照抄）；每 PR 一個 stage、關閉即 destroy（cafe 的 CI 形狀）。

## 三、遷移映射（現有 utree → 本設計）

| 現有 | 遷到 | 步驟 |
|---|---|---|
| Hono server＋tsx | `packages/api`（契約）＋Worker handler 薄層 | M1 |
| Postgres 六表 | KernelDO 的 SQLite schema（同形狀） | M3 |
| dispatch.ts 排程 | DO alarm 狀態機＋Queues Consumer（或 Workflows，擇一實測） | M4 |
| session-* 產品邏輯 | 產品模組（對方）＋兼容插件（對方），不再进 kernel | M4 並行 |
| Vite React web | Effect UI（`effect/ui`）逐頁遷移 | M2 |
| 搜尋（現況 DB 查詢） | D1 FTS5 → 觸發後 Tantivy 容器 | M5 |
| 本機 opencode/worksystem 插件 | runner 撥入（介面不變） | M4 |

## 五、更優設計增量（結合既有資產，2026-12-23）

1. **帳本即事件源、D1 只是投影**：DO 只存 signed journal（append-only），任何讀模型（D1 表、搜尋索引、通知狀態）都是 fold 出來的投影，由 Queue 非同步餵養，隨時可整庫重建。專案＝Event Sourcing on CF：DO 是 event store，D1 是 read side，兩邊永不互相寫。
2. **執行即快照分叉**：派工不是「把命令傳過去」，是把上一個 sealed checkpoint（oikos bundle：workspace＋env＋運行態）+ 本次增量打包給 runner，runner 在任意機器 restore 續跑，產出只回傳 delta chunk（CDC 只傳缺失）。重試＝從最後 sealed 點重新分叉，不重頭跑；同一工單多 agent 並行＝同一 checkpoint 的多個分叉，互不干擾，結果在帳本層裁決。
3. **CI 去重快取以 closure 為鍵**：驗證結果按 (env_digest, patch_digest, test_suite_version) 存 R2 內容定址快取，全組織共享命中。1,000 個 agent 的重複驗證只跑第一個，其餘查快取——這是規模章節「CI 是第一瓶頸」的直接解。
4. **Journal 同步簡化**：既然每 org 有一個 DO 做權威，裝置端只需要 append-only 上行＋seq 範圍拉取（離線先寫本機，連線補傳）；CRDT 只保留給「畫面共編文字」這種產品面場景，權威路徑不用 CRDT（DO 串行化已給出總序，CRDT 是無謂的複雜度）。
5. **發行透明度**（借 Sigstore 思想）：我們的軟體發行本身進一條簽名透明日誌（R2 存的 append-only 清單＋DO 簽名根），使用者驗證「他裝的是我們發的、沒被篡改」；不需要完整 Sigstore 基礎設施，一個 DO＋R2 即可。
6. **本地即預覽**：`alchemy dev` 起的是同一套 Stack；再加 oikos 的 runner 本地實例，任何人 clone 下來一條指令就是「兩人多機測試版」的單人縮影——demo 即測試（cafe 的 PR preview 形狀：每 PR 一個 stage＋錄影）。

## 四、紀律

- 設計決策引用源碼檔路徑或官方文件頁面，不寫憑感覺的限制數字。
- 每新增一個平台專有語意點（繞過 Binding 介面直接用平台 API），在本檔記 preferential 成本與退出路徑。
- Alchemy 版本釘選進 lockfile；大升級先看 changelog 的 breaking 項（源碼倉 CHANGELOG）。

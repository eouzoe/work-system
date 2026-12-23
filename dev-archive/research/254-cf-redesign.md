# 254 全套上 Cloudflare 後的整套重新設計（2026-12-23）

> 前提（使用者裁示）：不自建資料庫與重型伺服器，全套在 Cloudflare 運作；Bun 只管測試與工具；
> 本地以 Alchemy＋workerd 模擬同一套程式；本地機器只跑執行體，不跑伺服器。
> 本檔取代 253 中與「自建伺服器」相關的部署主張；253 的借用原則、三層解耦、頁面純化、搜尋界限繼續有效。

## 一、BEFORE → AFTER（被改變的決策全部列出）

| 之前（自建軌） | 現在（全 CF 軌） | 影響 |
|---|---|---|
| server 跑在 Node/Bun 行程 | Worker（Effect HttpApi） | 平台層換 bindings，契約不變 |
| Postgres（podman／自架） | DO 內嵌 SQLite（權威）＋D1（產品讀模型） | 單寫者從「紀律」變「物理」：DO 本身是單執行緒 actor |
| Temporal 自架排程 | Queues＋DO alarm 狀態機 | 排程語意用平台原生：alarms 做定時與階段推進、Queues 做扇出佇列 |
| Meilisearch／Tantivy 伺服器行程 | D1 FTS5 起步 → CF Containers 跑 Rust 搜尋 | 搜尋仍是衍生物，可隨時重建 |
| Garage blob | R2 | chunk 以雜湊為鍵存物件 |
| 本地 server＋DB＋CI 全套 | 本地只剩 runner＋oikos | devenv 本地只管測試與 runner，不再管伺服器棧 |
| Bun 當運行時 | Bun 只管測試與工具鏈 | 運行時只有 workerd（本地開發與生產同一物） |

## 二、新形狀（六格，全在 CF 宣告內）

Alchmey Stack 一份宣告全部（`alchemy.run.ts`）：

| 格 | 實作 | 職責 |
|---|---|---|
| 前端 | Effect UI 靜態資產（Pages／Worker assets） | 純頁面：蒐集輸入、顯示已判定結果。零權威 |
| API 邊界 | Worker＋Effect HttpApi（`packages/api` 契約共用） | 驗證請求形狀、驗簽、轉發到 DO；不持有狀態 |
| 權威核心 | Durable Object（每 org 一個實例類別、SQLite 儲存） | journal append、fold、授權判定、接受判定、alarm 排程（租約到期、階段推進）——內核邏輯跑在這裡的 Effect services |
| 派工佇列 | Queues（per-org queue） | 扇出與背壓：生產者是 DO，消費者是執行體回呼或 Worker；at-least-once＋冪等鍵 |
| 讀模型與搜尋 | D1（per-org）＋FTS5；觸發條件成立後 CF Containers（Rust Tantivy→Quickwit） | 全部衍生物，從 journal fold 重建 |
| 物件儲存 | R2 | blob、快照 chunk、搜尋 split（觸發後） |

本機側（不在 Stack 內）：runner（oikos host＋OpenCode 橋）以 WSS 撥入 DO 的房間端點，領任務、回報產出；dev 的 workerd 與 Bun 測試在本機模擬同一套。

## 三、關鍵設計點（CF 語意決定的）

1. **DO 是單寫者的物理保證**：一個 org 一個 DO 實例、SQLite 儲存＝帳本。跨 org 在 DO 層級天然隔離，配額與爆炸半徑都是單 org。
2. **Alarm 即排程器**：租約到期、階段定時、重試退避全用 DO alarm（持久、會叫醒），不需要額外 scheduler 行程。佇列深度是背壓訊號來源。
3. **分片上限要先算**：DO SQLite 單體有儲存上限（以官方為準，約 10GB 級）；大 org 需分片：一個 org 拆成多個 DO（依 project 分片），journal 以分片為單位，跨分片只引用哈希。這條是設計約束不是事後補救。
4. **Workers 資源限制的適應**：重運算（索引合併、大型驗證）不進 Worker；放 Containers 或機器側執行體。判定點是量測（CPU 時間、記憶體），不是預設。
5. **Queues 順序誠實**：Queue 保證傳遞不保全域順序；順序語意（同一工單的階段次序）由 DO 狀態機與冪等鍵保證，不依賴佇列排序。
6. **本地開發同一性**：Alchemy dev = workerd 本地實例，測試（Bun＋Vitest）直接打 workerd；不再有「本地 Node 版 vs 生產 Worker 版」兩套行為。

## 四、遷移路徑（在現有 utree 還能跑的前提下）

| 步 | 做什麼 | 保證 |
|---|---|---|
| M0 行為凍結 | 252 第十一節場景對現況 utree 跑一遍，差異清單定版（現在就可做，不依賴 CF） | 行為門存在 |
| M1 形狀切分 | 照 253：contract 遷 Effect（domain/api 分離），server handler 改薄適配層（先對現有 Postgres） | 型別檢查＋煙霧全綠 |
| M2 前端遷移 | Effect UI 逐頁（先清單頁），頁面純化（判定全搬後端） | Story/Scene 測試＋舊頁面對照 |
| M3 帳本搬 DO | 六表（source/evidence/event/entity/link/write）改 DO SQLite schema；Effect services 實作內核判定 | 行為場景全綠＋攻擊場景 |
| M4 排程搬 Queues＋alarm | dispatch 排程核心換 DO 狀態機＋Queues 扇出；VM 執行面改撥入 runner（介面不變） | 派單全鏈路通、冪等重放驗 |
| M5 搜尋與 blob | D1 FTS5＋R2；觸發條件量測後才上 Containers | 對照測試一致 |
| M6 聯邦與遷移 | 快照跨機（oikos 移交單）、跨 org 事件交換 | 移交單四條驗收 |

## 五、沒變的（這個改變不動的部分）

- 邊界原則：看不見歸我們、看得見歸對方；頁面純化；三層解耦。
- 內核六件套與其封閉清單（252 第十節）；只換它們的宿主（舊 Postgres → DO）。
- 身份模型（唯一憑證＋外包登入）、憑證矩陣、epoch 與撤銷。
- 規模推論：per-org 部署單位——在 CF 軌上變成「每 org 一組獨立資源（DO/D1/Queue/R2 前綴）」，介面與計費邊界相同；COGS 隨 org 自己的用量走，不隨總用戶數集中。
- 自架軌作為選配仍保留（同一份 Effect 程式換 binding 即可），但不是預設。

## 六點五、官方限制與千萬級併發容量模型（2026-12-23 查證官方文件）

官方數字（Paid 方案，developers.cloudflare.com 即時文件）：

| 元件 | 硬限制 | 對設計的含義 |
|---|---|---|
| Durable Object | 單物件軟上限 ~1,000 req/s；SQLite 儲存 10GB/物件；物件數無上限；CPU 30s（可調 5min）；並發外連 6 條 | 單寫者紅利有頂：一個 org 若單 DO，寫入天花板就是 ~1,000/s |
| Queues | 單佇列 5,000 訊息/s；訊息 ≤128KB；batch ≤100；backlog 25GB；consumer 並發 250；重試 100 次；保留最長 14 天 | 佇列也要分片；訊息只放引用（task id＋雜湊），不放載荷 |
| D1 | 單庫單緒：1ms 查詢 → 至多 ~1,000 qps；10GB/庫；帳號可建 100 萬個庫；有全球讀複本 | D1 只能當讀模型，不當寫熱路徑；寫入走 DO，D1 用 batch 非同步投影 |
| Workers | 無 RPS 上限（Paid）；記憶體 128MB/isolate；CPU 預設 30s 上限 5min；subrequests 10,000 | API 層不是瓶頸；記憶體小 → 全部串流、禁大緩衝 |
| R2 | 物件儲存（chunk 落點） | 快照 chunk 與 blob 的家 |

### 千萬級怎麼-carry（分片算術）

「組織的千萬級併發」按寫入熱路徑算：假設邊界事件平均 100,000／秒（已是 251 推論值 16.6 萬／秒的同量級，爆發再乘係數由佇列吸收）：

- **DO 分片數** = 熱路徑寫入量 ÷ 單 DO 安全上限（以 700/s 計留餘量）→ 100,000/s 需要 ~143 個寫分片；分片鍵＝(org, project) 或更細。分片數隨項目數線性長，物件數無上限，所以「加項目＝加分片」是常態擴容，不是改造。
- **Queue 分片**：每分片一條佇列（上限 5,000/s，熱分片再哈希拆），佇列數隨分片數走。
- **讀側**：每個分片配一個 D1（10GB 以內即再拆庫），batch 投影寫入（一次 batch 算一次請求，壓低單緒開銷）；讀走讀複本。
- **Worker 層**：無狀態，RPS 無上限，靠請求量自然水平擴；瓶頸只剩單請求 subrequests（10,000，足夠）與同時外連 6 條（扇出要分批）。
- **爆發吸收**：尖峰不進 DO（會被 1,000/s 拒並 overload），先進 Queues（backlog 25GB、分片佇列合計容量隨分片數放大），DO 以自己步調消費——背壓訊號就是佇列深度與年齡。

結論：千萬級在 CF 上的正確姿勢是「**分片無限、每片有界**」：單片永遠小而有界（DO≤1,000/s、佇列≤5,000/s、D1≤10GB），總量靠分片數線性擴。任何單點都沒有「撐爆全域」的路徑，故障也只影響單分片。

### IaC 邊界（Alchemy 管什麼、不管什麼）

- **Alchemy 管（宣告式、版本化）**：Worker 程式與 binding、DO 類別（≤500 類／帳號，類別數是設計約束：用個位數類別）、Queue 模板與消費者設定、R2 bucket、D1 類別的建立流程、環境（dev/stage/prod 三套 Stack）。
- **運行時生成（不進 IaC）**：每 org／每分片的 DO 實例（`idFromName(org:project:shard)`）、D1 庫（控制面 API 冪等建立＋命名註冊表）、per-shard 佇列。理由：實例數隨用戶長，進 IaC 會讓宣告檔爆炸；IaC 只定義「類別」，實例是資料。
- **本地同一性**：`alchemy dev` 用 workerd 模擬同一份 Stack；Bun 只跑測試（Vitest 打 workerd 或純函數 Story 測試）。無第二套本地行為。

## 六、風險與待量測

1. DO 儲存上限與分片策略 — 實測單 org 帳本增長率後定分片鍵。
2. Workers CPU 上限對重型驗證的影響 — 量測後決定 Containers 邊界。
3. Queues 延遲分佈（p99）對派工體驗的影響 — M4 後以負載閘門量測。
4. 平台鎖定 — 緩解靠 Binding 交換與契約不變；每新增一個平台專有語意點，在 254 記 preferential 成本。

# 256 整體設計定版（2026-12-23，取代 252–255 作為施工依據）

> 依據：使用者全部裁示＋251/252/253/254/255 查證與糾正史。本檔是合併後的單一施工依據；
> 與舊檔衝突時以本檔為準。設計分工：看不見的底層歸我們，看得見的歸對方。
> 保證順序：行為先對（11 節清單常設回歸門）→ 安全 → 性能 → 重構，每階回歸上一階。

## 零、現況與整合總覽（統一版，後文以此為準）

### 現在實際有什麼（不含構想）

| 實物 | 狀態 |
|---|---|
| utree 項目本體（web＋server＋kernel＋16 插件） | 本地以 devenv 跑活（server+web，Postgres 用 podman 容器）；它是「要被重構的對象」，不是地基 |
| 我們的 opencode／worksystem 兩插件 | 已寫、已驗證通（派活鏈路 completed、唯讀投影在頁面顯示） |
| minimal-core Lean 模型＋kernel-contract.json | 內核設計定版（30 定理、變異全滅），無生產實作 |
| oikos（NixOS host＋Firecracker task＋bundle seal/restore/verify） | 執行面實作存在，移交單已切給它 |
| 舊 Rust 工作系統板面 | 唯讀投影來源（86 工單），不寫回 |
| 本機基礎設施 | OpenCode service、Chrome 遠端偵錯（just chrome 全域）、devenv 2.4 |

### 整合方式（一句話版）

**utree 是房子的毛坯，CAFE 是裝修圖紙，內核是承重牆，Rust 系統是水電，oikos 是施工隊，頁面是門面。** 整合只有四條縫：

1. 毛坯裡留下來的只有三樣：頁面（重構後）、業務邏輯（整批交對方）、插件介面（改成三埠）。其餘全換。
2. 承重牆（內核）按 minimal-core 語意新建，住在 DO 裡；毛坯的舊牆（kernel 混雜實作）拆掉，不留雙軌超過一個里程碑。
3. 水電（Rust scheduler/storage/search）是獨立行程，只透過契約餵給毛坯的管線介面（Worker 薄層），不進毛坯內部。
4. 施工隊（oikos＋runner）只認任務格式與撥入協議，不認毛坯的任何內部形狀。

### 每件東西只有一個家（防亂塞總表）

| 東西 | 唯一的家 | 不許出現的地方 |
|---|---|---|
| 唯一事實（帳本） | org 的 DO Kernel | 頁面、D1、R2、本地機器 |
| 判定（授權/接受） | DO 內 Effect services | 頁面、插件、Rust 服務 |
| 排程與執行邏輯 | Rust scheduler（節點程式） | Worker、頁面、DO |
| 儲存與傳輸 | Rust storage＋R2/DO 儲存原語 | 頁面、內核 |
| 搜尋索引與查詢 | Rust search（Tantivy 嵌入＋權限組裝） | 頁面、內核 |
| 業務語意（目標/樹/清單怎麼運轉） | 對方產品模組 | 內核、Rust 服務 |
| 平台接入（登入/會話/拉取） | 對方兼容插件 | 內核、Worker |
| 畫面呈現 | 對方頁面（純顯示） | — |
| 任務內容（VM 裡做什麼） | 對方宣告的 task spec | 我們的任何模組都不定義內容 |

## 一、總綱（一句話）

**一個組織一套 Cloudflare 部署：DO 帳本是唯一事實，Effect 契約連接一切，本機機器只跑純工作的 VM 執行體並撥入調度，頁面只顯示已判定的結果。借現成的拼裝、先跑通原型、邊用邊把設計改對。**

## 二、全圖：三層解耦，跑在對方／組織自己的 CF 帳號裡

```
┌─ 頁面層（變動最快，零權威）────────────────────────────┐
│ Effect UI（effect/ui）                                   │
│ 只做：蒐集輸入、顯示已判定結果。零業務邏輯、零權限判斷。 │
└────────────┬─────────────────────────────────────────────┘
             │ HttpApi 契約（packages/api，只准 import effect）
┌─ 系統層（Rust 重型服務＋Worker 組裝殼，跑在 org 的 CF）──┐
│ Worker（Effect HttpApi，薄層：驗形狀、驗簽、轉發）       │
│ ├─ 權威核心：DO Kernel（SQLite journal，單寫者）         │
│ ├─ 排程：DO alarm 狀態機 ＋ Queues 扇出（或 Workflows，P4 實測擇一）│
│ ├─ 搜尋：D1 FTS5 起步 → Tantivy 容器 → Quickwit（觸發式）│
│ ├─ 投影：D1 讀模型（journal fold 衍生物，可整庫重建）   │
│ └─ 物件：R2（blob、快照 chunk、搜尋 split）              │
└────────────┬─────────────────────────────────────────────┘
             │ WSS 撥入（裝置鑰簽握手）
┌─ 執行層（本機機器，什麼伺服器都不跑）───────────────────┐
│ runner：oikos host（firecracker VM 池）＋OpenCode 橋      │
│ VM 極度純粹：只跑工作本身，常駐全速；產出只是候選證據     │
└─────────────────────────────────────────────────────────┘

中央（我們，只剩不持資料的三件瘦件）：
  身份目錄（公鑰登記與撤銷廣播）· 密文中繼（只搬不透明事件）· 簽名分發＋發行透明日誌
```

依賴方向：`頁面 → api → domain ← 系統`；kernel 不 import 上層任何東西；安全（簽名升級、epoch、撤銷）與性能（調度、快取、索引）都在系統層內演進，頁面與契約形狀不動。

## 三、內核（底層，獨立一顆，已有定版不重造）

來源：`design/minimal-core/`（Lean，30 定理、守衛變異全滅）＋`design/product-kernel/kernel-contract.json`。

- **命令**：任務生命週期六操作（建立／交證據／退回／接受／完成／取消）＋登記／撤銷；信封含 domain separator、seq/nonce、epoch、params_hash、簽名；清單外零受理。
- **語意不變量**：證據摘要由內核計算（綁 contract/env/vm_spec/artifact/outbox）；交證據即凍結；效果兩段（accept 前只進 outbox）；接受者≠作者；journal append-only 雜湊鏈；checkpoint 可驗證恢復。
- **三演員**：owner（私鑰只在 host）、writer（單任務作用域鑰，在 VM 內）、kernel signer（私鑰只在 host）。VM 終端銷毀；中間態快照是 host 行為，內核只見 lifecycle 事件。
- **遷移到 DO**：六件套（驗簽、命令驗證、入帳、授權判定、接受判定、fold 規格）在 DO 的 Effect services 實作；Postgres 六表 → DO SQLite 同形狀。

## 四、身分與憑證（全交互面，254/255 已定版照用）

- 登入兩個：唯一憑證（裝置私鑰，唯一能簽出合法命令）＋外包登入（產品層帳號，只管畫面門票）。
- 偷登入態攻不進組織內容：寫入逐筆驗簽、讀取要裝置現場簽短效讀票。
- 憑證矩陣（252 已寫死）：人→裝置配對、裝置↔中繼、裝置→內核、host→VM 注入（writer 鑰）、VM→外（host 代理逐項授權）、VM→host 產出簽名、快照交接重鑄、插件回寫須裝置簽名包裝、C 類動作分級（讀票／裝置簽名／根鑰或雙人簽）、跨組織信任根驗簽鏈。
- 制度面歸組織：成員加入／離職／遺失復原的核准與保管分離由組織自己定（我們只給機制：登記要根鑰簽、撤銷換 epoch、恢復雙人核准入帳）。

## 五、執行與快照（oikos，既有實作）

- 派工＝快照分叉：上一個 sealed checkpoint（workspace＋env＋運行態）＋增量打包 → 任一機器 restore 續跑 → 只回 delta chunk（CDC）。
- 任務內容四塊（執行說明／工作區／agent 環境駐留／產出區）；產出只是候選證據，接受由內核判。
- 還原強制重鑄身分（機器／任務／會話／種子）；同快照雙還原互不相認。
- 移交單：`oikos/docs-local/HANDOVER-from-worksystem-252.md`（M5 與 host 監管、網路出口設計）。

## 六、規模與一致性（數字已證，設計已定）

- 量級基準：兩人 10 台 1,000 agent 即達「每人每天 2,160 萬次操作」；中央多租戶物理不可能（251 三點七）。
- 一致性分級：強一致只在 DO journal（per-org、再依 project 分片）；高頻操作留在本地／投影層；CRDT 只給畫面共編。
- 爆發吸收在工單層：進場控制、優先級佇列、公平限流、扇出預算、背壓回傳、熔斷；佇列有界＋看年齡。
- CI 去重：closure 雜湊快取（env＋patch＋套件版本）全組織共享。
- 容量分片（官方上限）：DO ~1,000 req/s 與 10GB／片、Queue 5,000/s／條、D1 10GB／庫單緒寫——總量靠分片數線性擴，每片有界。
- 歸屬：每 org 一套 CF 資源（DO/D1/Queue/R2 前綴隔離），成本隨用量走；中央只剩三件瘦件。

## 七、借用清單（不自研，釘版本）

Effect HttpApi／Alchemy v2／Effect UI（`effect/ui`）／Better Auth（產品登入）／Temporal 或 CF Queues+Workflows（P4 實測擇一）／Tantivy→Quickwit（搜尋升階）／ed25519-dalek＋blake3（原語）／oikos 既有 bundle。淘汰：Foldkit 套件、Meilisearch 多租戶伺服器、TiKV、LanceDB 當主搜尋、自寫佇列。

## 八、推進順序（用法驅動＋行為門）

1. **第 0 階紙上**：協議規格與測試向量（內核歸我們，第二人獨立驗）。→ 驗證階梯 A（行為場景凍結、差異清單）。
2. **第 1 階單機單人**：本地帳本最小閉環，自己的工作記進去。→ B 行為對齊。
3. **第 2 階單機執行**：工單→VM→回收→接受。→ C 安全硬化（epoch／撤銷／分叉偵測／讀票）。
4. **第 3 階雙人傳輸**：簽章 bundle 離線交換共用一本帳。→ 衝突語意以實測資料定。
5. **第 4 階雙人多機即時**：裝置註冊、撥入 runner、差量同步、快照互遷。→ D 性能（負載閘門量測）。
6. **第 5 階規模化**：工單層做強（限流、扇出預算、CI 快取）；狀態推導從歷史帳本反推。→ E 重構整理。
7. **第 6 階服務與聯邦**：搜尋（FTS5→Tantivy→Quickwit 觸發式）、通知 outbox、匯出匯入驗證、跨組織事件交換；產品側並行（UI 收納、兼容插件下沉）。

專案管理：主控／執行／驗證／整合四角色分離（252 第十二節照用）；一單一會話、就緒佇列、驗證不過不合併；每批 jj 提交＋場景證據向使用者匯報。

## 八點五、VM 內容歸屬、宣告式部署、舊物刪除（使用者定版）

- **VM 內做什麼工作是對方自己的事**：任務內容、執行說明、工作區裡放什麼，由產品層以宣告式定義（task spec 是宣告，不是程式碼）；我們只提供調度、快照封裝／還原、身分重鑄與產出回收的機制，不定義任務語意、不判斷內容對錯（接受判定只認證據摘要與契約，不認業務內容）。
- **部署一律 IaC 宣告**：CF 資源由 Alchemy Stack 宣告（類別與模板），org／shard 實例運行時生成（254 六點五的邊界）；oikos host 由 Nix 宣告；本地 dev 用同一份宣告（workerd）。沒有手工狀態：宣告之外不存在的東西不許存在。
- **舊的無用東西刪掉**（遷移時直接刪，不留兼容層）：
  - 對方 kernel 裡的產品邏輯（session-*、timeline、notify 文案、goals 語意、組織行政）——隨 M3 換芯整批移交產品側，內核側刪除。
  - 舊的 Postgres 六表結構、Hono server、tsx 啟動鏈——M3 搬 DO 時刪除，雙軌期不超過一個里程碑。
  - 舊工作系統的板面寫入路徑——只以唯讀來源投影存在，寫入面刪除。
  - utree 現有 web 的業務邏輯（狀態推導、前端權限過濾、搜尋組裝）——M2 頁面純化時刪除，改吃系統回傳結果。

## 十、CAFE 技術棧放置表與重構順序（2026-12-23 整理）

### 10.1 現在有什麼 → 放到 CAFE 的哪一格（逐項）

| 現有成分 | 去向 | 備註 |
|---|---|---|
| `packages/contract`（valibot） | `packages/api`（Effect Schema，只准 import effect） | 形狀原樣遷移，事實不變；left half（內核形狀）此後從 kernel 模型生成 |
| `packages/kernel` 的六表＋寫入閘門＋判定 | DO Kernel（SQLite journal）＋Worker 內 Effect services | 換宿主不換語意；amount 見 256 第三節 |
| kernel 的 session-*、dispatch 平台邏輯、timeline、notify、goals 語意、組織行政 | 產品模組（對方）＋兼容插件（對方） | 整批移交，內核側刪除（256 八點五） |
| `apps/server`（Hono） | Worker（Effect HttpApi 薄層） | 只驗形狀與簽名、轉發，不持有狀態 |
| `apps/web`（React，14.6 萬行） | Effect UI 前端（逐頁遷移） | 先遷 work 清單頁；業務邏輯先搬後端再遷頁面 |
| dispatch 排程核心 | DO alarm 狀態機＋Queues（或 Workflows，擇一實測） | 2.4 254 三點八 |
| 搜尋（現況 DB 查詢） | D1 FTS5 → Tantivy 容器 → Quickwit（觸發式） | 253 三點五、六點五 |
| 附件／blob（現況檔案） | R2（內容定址 chunk） | oikos bundle CDC 直接對接 |
| Postgres 實例 | D1 讀模型（per-org） | 寫熱路徑走 DO，D1 是投影 |
| 插件（16 個） | 兼容插件（對方）：source／dispatcher／module 三埠 | 內核只認埠；opencode、worksystem 兩個本地插件改 runner 撥入型態，介面不變 |
| oikos | 不動，經移交單對接 | VM 內做什麼歸對方宣告（256 八點五） |

### 10.2 重構順序（由外而內，每步功能等價可驗）

1. **契約先行**：contract → api（Effect Schema）。後端 handler 改薄適配，行為不變。
2. **頁面純化再遷移**：先把頁面裡的業務邏輯（推導、過濾、組裝）搬到服務層並回傳判定結果，舊頁面照常跑；再逐頁換 Effect UI。
3. **帳本搬家**：六表 → DO SQLite，Effect services 承接判定；新舊雙寫過渡期只設一個里程碑，驗完即刪舊寫路徑。
4. **排程搬家**：dispatch 核心 → alarm＋Queues（執行面改撥入，介面不變）。
5. **搜尋與 blob 落地**：FTS5＋R2先行，容器觸發式。
6. **內核換芯**：DO 內實作對齊 minimal-core 語意（六操作、摘要、兩段 outbox）。

### 10.3 功能相同的保證方式（每步都要過）

1. **行為場景先行**（252 第十一節八條＋現有功能盤點表）：先把現況功能錄成場景（輸入→可觀察輸出），重構前後跑同一套，差異即回歸。
2. **API 對照測試**：同一請求打新舊後端，比對回應形狀與關鍵欄位（允許時間戳等非語意欄位正規化後比較）。
3. **雙軌期有期限**：每步雙寫／雙跑最長一個里程碑，驗完刪舊路徑，不許長期雙軌（雙軌即新垃圾源頭）。
4. **頁面對照**：遷移頁面與舊頁面並行供人對照（同一資料、同一操作），差異清零才下線舊頁面。
5. **門檻不降**：行為門（252 階梯 A/B）每步全綠才進下一步；安全與性能門在對應階加入，不提前也不省略。

## 十一、DO 定版、遷移前驗證、重寫／不變界線、增補技術棧（2026-12-23 定版）

### 11.1 DO 決定（現在定，不等 P4）

- **兩個類別分工，不混用**：
  - `KernelDO`（每 org×project 一個分片實例，`idFromName(org:project:shardN)`）：SQLite 存 journal（signed entries、seq、雜湊鏈）、fold 快照（checkpoint）、排程表（alarm 用的到期清單）。方法面：`appendCommand`（驗簽＋驗序＋入帳，回簽名收據）、`getFold`（讀快照＋tip）、`alarm`（處理到期租約／階段，處理完重排下一個）。
  - `RoomDO`（每台 runner 一個實例）：WebSocket hibernation 房間——runner 撥入登記、任務投遞、產出回傳通道。不存權威狀態（隨時可重建），只做運輸。
- **P4 測什麼**：排程語意兩案直接測——(a) DO alarm 狀態機（本節）vs (b) Cloudflare Workflows step。測量項寫死：單步延遲 p99、重放正確性（殺掉重來同結果）、每萬次操作成本、程式複雜度（行數與狀態表大小）。結果入 256 再定案；在此之前 P4 的調度介面先按 (a) 寫，(b) 是替換候選。
- **分片規則**：單 DO 寫入逼近官方軟上限（~1,000 req/s）或儲存逼近 10GB → 新分片註冊進帳本（分片分裂需一筆 signed 命令，歷史不搬、只從分片點起分流）。

### 11.2 遷移前驗證（先有再搬）

| 驗證物 | 內容 | 何時做 |
|---|---|---|
| 行為場景集 | 252 第十一節八條＋現有功能盤點，全部可自動執行 | M0（遷移前凍結） |
| API 黃金錄影 | 代表性請求的回應快照（形狀＋關鍵欄位），新舊後端同集對照 | M1 起每步跑 |
| 畫面對照 | 遷移頁面與舊頁面同資料同操作的操作錄影＋截圖差異 | M2 每頁 |
| 資料遷移演練 | 在現有資料副本上演練搬遷（Postgres→DO SQLite），驗證筆數、雜湊鏈、fold 結果一致 | M3 前 |
| 回滾演練 | 每步保留退回上一版的可行作法（舊 handler 可達）並實演一次 | 每步收尾 |

### 11.3 重寫 vs 不變（界線寫死）

- **不能變（變了就是回歸）**：畫面（版面、操作流程、文案語氣）、API 形狀與語意、既有資料的事實內容（遷移前後 fold 結果逐筆相等）、插件對外行為（opencode／worksystem 的介面）。
- **可以重寫（鼓勵）**：server 全部內部（Hono→Worker 薄層）、kernel 儲存與判定實作（對齊 minimal-core 語意）、dispatch 排程核心、搜尋實作、session-*（整批移交產品側重寫為插件）、前端框架內部（React→Effect UI，畫面不變）。

### 11.4 增補技術棧（缺口補齊，逐項標明用途）

| 技術棧 | 用途 | 邊界 |
|---|---|---|
| Alchemy（Stack／providers／state） | 全部 CF 資源宣告與部署、stage 隔離、本地 workerd | 只管宣告；運行時實例不在 IaC |
| Effect（HttpApi／Schema／Layer） | 契約與服務組裝；Binding 交換做鎖定退出 | api 包只准 import effect |
| Vitest（`@effect/vitest`） | 全部測試：Story／Scene（Effect UI 純函數測試）、API 測試（Alchemy Test.make 打 workerd）、行為場景 | 測試棧定版用 Vitest，不用 bun test（理由見 11.5） |
| Bun | 只作本地套件／腳本與測試輔助運行（效能敏感的小工具） | 不作運行時、不作主測試框架 |
| Better Auth | 產品登入（外包層） | 不給內核權限 |
| Cloudflare Queues＋DO alarm | 扇出、階段推進、重試退避 | 訊息只放引用；DLQ 必宣告 |
| Cloudflare Workflows | P4 替換候選（耐久步驟） | 與 alarm 案實測擇一 |
| D1＋FTS5（＋讀複本） | 產品讀模型與一期搜尋 | 衍生物，batch 投影寫入 |
| R2 | blob、快照 chunk、搜尋 split | 內容定址，與 bundle CDC 對接 |
| CF Containers（Rust） | Tantivy 搜尋行程（觸發後）、重型驗證 | 觸發條件見 253 三點五 |
| Automerge | 僅畫面共編草稿面 | 權威路徑禁用 |
| Workers Logs＋Traces（＋Logpush） | 觀測；行為門與負載閘門的證據來源 | log 不進帳本（觀測≠事實） |
| GitHub Actions＋Alchemy Test | 每 PR 一 stage 部署驗收、關閉即 destroy | CI 證據歸工單 |
| Nix／oikos（既有） | 本地 runner 與 VM 執行面 | 介面不變 |

### 11.5 排程與儲存歸 Rust 系統（邏輯歸屬 vs 宿主分開）

糾正：排程與儲存的**邏輯**歸 Rust 系統實作，不是被 CF 原生服務取代；CF 只提供宿主（Containers／Queues／R2／DO 的運輸與持久原語）。TS Worker 只做邊界（驗形狀、驗簽、轉發），不做排程與儲存邏輯。

| 能力 | 邏輯在哪 | 跑在哪（宿主） |
|---|---|---|
| 排程（佇列、優先級、扇出預算、租約執行、階段推進） | Rust services（`services/scheduler` crate）：耐久狀態機＋公平限流，介面是命令形狀 | 本地 dev：devenv process；生產：CF Containers（或 org 自架機器，介面不變） |
| 儲存（chunk 落點、去重、引用管理） | Rust services（`services/storage` crate）：CDC 切塊、內容定址、引用計數 | R2 當物件落點；本地 dev 用本地目錄／minio 兼容層 |
| 搜尋餵入與查詢 | Rust services（`services/search` crate）：fold→Tantivy 增量索引、權限過濾組裝 | 同上，容器或本地 binary |
| 帳本與判定 | DO Kernel（Effect services） | CF 原生，不進 Rust（內核宿主已定版） |

好處：排程與儲存的演進（限流策略、合併策略、快取鍵）都在 Rust 側迭代，CF 換宿主不動邏輯；Workers 的 CPU／記憶體上限也繞開了（重活本來就不該在 Worker）。

### 11.6 測試棧定版：Vitest，不用 bun test；（devenv 管本地全套）

- **Vitest 定版**：`@effect/vitest` 是 Effect 官方測試集成（TestClock、Layer 測試、Story/Scene 執行器）；Alchemy 的 `Test.make` 部署測試也是 Vitest 形狀；行為場景與負載閘門統一在 Vitest 管理。bun test 的問題：Effect 的 TestClock／Layer 注入與 Alchemy 測試工具鏈不對齊，自己適配等於重造。Bun 只留下作套件管理與小工具直跑，不進測試主線。
- **devenv 的位置（沒忘）**：本地開發的總管——`devenv up` 起 workerd（alchemy dev）＋Rust services（編譯後 binary）＋runner＋oikos 執行面；`devenv tasks` 跑 vitest、型別檢查、lint。生產環境與 devenv 無關（CF 部署），devenv 只鏡像本地開發拓撲。
- **CI**：GitHub Actions 跑同一組 devenv tasks（vitest＋型別＋lint），再加 Alchemy Test 的 stage 部署驗收。

## 十二、倉庫切分：公開展示倉 vs 實際運行倉（2026-12-23 定版）

### 12.1 兩倉各裝什麼

**公開倉（展示用，任何人可 clone 跑）**：

```
public/
  packages/api/          Effect 契約（前後端共用那一份）
  packages/domain/       純值與政策（無框架依賴）
  apps/web/              Effect UI 前端（完整可用，本地 demo 模式）
  apps/server/           Worker 薄層（handler 適配，本地以 workerd 跑）
  kernel-spec/           內核規格＋測試向量＋行為場景（252 十一節八條的可執行版）
  kernel-demo/           本地示範用簡化內核實作（workerd 本地 SQLite，標明非生產）
  plugins/examples/      兼容插件範例（source/dispatcher/module 各一）
  devenv.nix             本地一鍵全套（server+web+demo kernel）
  alchemy.run.ts         Stack 宣告（類別與模板，demo 參數）
  docs/                  251/252/253/254/255/256＋架構說明
  tests/                 行為場景、Story/Scene、負載閘門縮小版
```

**實際運行倉（私有，生產部署）**：

```
private/
  kernel/                生產內核實作（DO KernelDO，Effect services）
  services/
    scheduler/           Rust 排程服務
    storage/             Rust 儲存服務（CDC/引用）
    search/              Rust 搜尋服務（Tantivy→Quickwit 觸發位）
  runner/                本機執行體（oikos 對接、OpenCode 橋、撥入協定）
  deploy/
    alchemy.run.ts       生產 Stack（org 資源、stage、聯邦端點）
    orgs/<org>/          每組織的宣告實例與白名單（資料，不入公開倉）
  secrets/               只放引用（secrets 實際值在 CF secret／本地 env，永不入倉）
  ops/                   監控、備份、恢復演練腳本
```

### 12.2 邊界規則

1. **單向依賴**：實際倉以版本釘選依賴公開倉的 `packages/*` 與 `apps/*`（git tag 或套件版本），不反向改公開倉的形狀；需要改形狀先改公開倉、發版、再升級實際倉。
2. **公開倉可獨立跑**：clone 公開倉＋`devenv up` 即完整 demo（demo kernel 只在本機）；沒有任何生產密鑰、沒有組織資料、沒有內核生產實作——別人跑不出我們的生產態，也偷不走東西。
3. **內核實作只在私有倉**：公開的是規格、向量與行為場景（驗證工具），生產 DOE 實作不公開；形狀仍以公開規格為準，私有實作必須過公開向量集。
4. **組織資料只在私有倉的運行環境**：白名單、簽發記錄、org 設定都不是程式碼，不進任何倉的 git 歷史（運行時資料面管理，倉只放宣告模板）。
5. **同步節奏**：公開倉先行（設計與契約在此凍結），私有倉按里程碑升級依賴（M1–M6 每步升級一次並跑行為門）；私有倉的通用修復回饋公開倉走 PR，不直接改公開分支。

## 十三、Rust 系統放哪裡：機器節點拓撲（2026-12-23 定版）

結論先行：**Rust 系統是裝在每台電腦裡的同一套程式，不是部署在某台伺服器上的服務。** 十台電腦的畫面是十份相同的節點程式，各自就近工作；共用的是雲端帳本與契約，不共用任何一台伺服器。

```
組織（一個部署邊界：自己的 CF 帳號 / 資源前綴）
│
├─ 雲端（控制面，無狀態＋有狀態各一）：
│    Worker（邊界）· DO 分片（帳本真相）· Queues（扇出）· D1/R2（投影與物件）
│
└─ 機器池（執行面，每台跑同一份 Rust 節點程式）：
     機器 A ─┬─ runner（領任務、跑 VM 池）
     機器 B ─┤
     ...     ├─ scheduler worker（拉佇列、推進階段、回報）
             ├─ storage worker（CDC 切塊、chunk 搬運）
             └─ search worker（本地 Tantivy 索引餵入；需要時讀 R2 的 split）
```

要點：

1. **組織是邊界，機器是算力池**：一個組織一套帳本、一組 CF 資源；機器隨意增減（加一台 = 多一個節點，程式一樣、流程一樣），壞一台不丟狀態（任務與快照都在 R2／帳本，節點無狀態）。
2. **節點身分**：每台機器有自己的裝置鑰（登記在組織帳本）；節點程式拿任務要出示它，帳本才認。機器之間不互信，只經帳本與佇列交接。
3. **細分到分片**：帳本依 (org, project) 分片到 DO；機器節點只訂自己參與項目的分片（佇列分片），不訂全域。
4. **Rust 服務的「服務」是邏輯分工不是伺服器**：scheduler、storage、search 三個 crate 可以是同一 binary 的三個角色（同一台機器同時擔任，依負載關開）或拆三個 binary 分散部署，介面不變——本地開發（devenv）同理：一個 process 一個角色方便看日誌，生產可合併。
5. **搜尋的節點化**：Tantivy 索引跟著帳本投影走（split 存 R2）；任一節點可當 searcher 讀 split 應答（無狀態），或在 Containers 裡跑同一份程式——介面不變，宿主隨規模選。
6. **共用一個系統的含義**：同一份程式、同一本帳、同一份契約；不共用一台伺服器、一份資料庫實例或一個運維責任人。每個組織的機器池與 CF 資源都是自己的，互不可見。

## 十四、等價驗證方法與遷移優化（2026-12-23 定版）

### 14.1 保證：過驗證 ⇒ 行為與界面完全一致

「一致」的定義先寫死，驗證只認這一個定義：

- **執行行為等價**：對情境集 S 中的每個情境（輸入操作序），新舊兩邊的可觀察輸出在正規化後全等。正規化只允許：時間戳歸零、隨機 id 依序對映、排序不穩定處先排序。其餘任何差異 = 不等。
- **界面等價**：遷移頁面與舊頁面在同一資料下，(a) 元件樹快照（Effect UI Story 快照＝虛擬 DOM 結構）完全相同，(b) 截圖像素差異為零（不變頁面）／僅允許清單內的已裁示差異項目。

保證的構成（四件缺一不可）：

1. **情境集是窮舉而非抽樣**：從契約的操作面生成矩陣——操作（全部命令）× 狀態（全部狀態）× 角色（owner/writer/第三方）× 邊界（空／剛好滿／過期／重播），每格至少一情境。矩陣總數固定可算，覆蓋率 = 已跑格數／總格數，門檻 100% 才算過。規格改了矩陣自動跟著長（從契約生成），不會漏。
2. **確定性執行**：時鐘與隨機全部由測試框架注入（Effect TestClock＋固定種子），資料庫用種子快照 fixture；同一情境在任何機器、任何時間跑，輸入完全相同 ⇒ 結果可比對。
3. **環境釘版**：devenv 鎖工具鏈＋lockfile；驗證命令一條：`devenv tasks run verify`。結果以內容雜湊存（closure 快取：相同輸入雜湊的情境結果直接命中，不重跑）——這既是 CI 去重也是驗證加速。
4. **增量而非全量**：模組→情境對應表（哪個模組的變更影響哪些情境）由依賴圖算出，只跑受影響集合；每里程碑全量一次（nightly 級），日常跑增量（秒級）。全量的定義歸最終門，增量只歸開發回饋，兩者不可混稱「通過」。

通過的含義（可證明範圍）：情境集是有限窮舉、正規化規則寫死、執行確定性 ⇒ 通過 = 在該矩陣上與舊行為逐格全等。矩陣外行為（未定義操作）一律落「拒絕且零副作用」分支，該分支也在矩陣內。故「過驗證 ⇒ 一致」不是信心話術，是有限集合上的全等判定。

### 14.2 遷移優化：頁面層不用做的、後端第一天就放 Rust

原則：**中間層不做兩遍。** 凡是「先用 TS 臨時頂著、之後再換 Rust」的，一律跳過臨時版，handler 直接調 Rust 服務。

| 層 | 不用做（跳過） | 直接從後端出來（Rust 系統） |
|---|---|---|
| 頁面 | 狀態推導、權限過濾、搜尋組裝、等待估算、通知判斷 | 全部由後端回傳已判定結果（256 頁面純化條款） |
| Worker 薄層 | 不在 TS 裡重寫排程／儲存／索引邏輯 | Worker 只驗形狀與簽名、轉發；重活第一天就在 Rust services |
| 後端遷移 | 不經「TS kernel 過渡版」 | mig-002 契約遷移時，handler 的業務呼叫直接指向 Rust 服務介面（本地 devenv 行程／Containers）；TS 側舊 kernel 只讀對照，雙軌封頂一個里程碑 |

遷移步驟對應調整（覆蓋 256 第十節 10.2 後段）：

1. M1（mig-002）契約遷 Effect 時，順帶把 handler 的重活呼叫改指 Rust 介面；TS 舊邏輯只留讀路徑對照。
2. M3（mig-004）內核照舊（DO），因為內核是 Effect services 的判定核心，不屬於「重型服務」；Rust 系統承接的是排程／儲存／搜尋三件重活。
3. M4（mig-005）Rust 三角色落地驗證以 14.1 的情境集為準（增量門）。

### 14.3 借現成驗證方法（不自研驗證法，2026-12-23 查證增補）

| 我們的需求 | 借誰（現成方法／工具） | 怎麼用在這裡 |
|---|---|---|
| 遷移前先把現況行為釘住 | Characterization Tests（Feathers《Working Effectively with Legacy Code》）＋Golden Master／Approval Testing | 先在舊系統邊界（API 回應、頁面輸出）錄 golden master；批准（approved）必須由人逐條看過才生效，錄影本身不是真值只是證據 |
| 不確定性消除 | ApprovalTests 的 scrubber 慣例 | 注入時鐘而非刪日期、種子隨機而非事後洗值、id 依序對映、無序集合先排序——正規化規則寫明「刪除了什麼、為什麼不屬契約」 |
| 保證測試真的抓得到差異 | Mutation Testing（手動植入小 bug 或 Stryker 類工具） | 每批場景先植入已知錯誤（刪守衛、改邊界條件），測試必須變紅才算數；我們的 minimal-core 已有 mutations_minimal.py 同一精神 |
| 前後端一致性（頁面↔後端） | Pact（consumer-driven contract testing） | 頁面（consumer）產生 pact 檔，後端（provider）重放驗證；`can-i-deploy` 矩陣決定哪個組合可上線——「畫面不變」的正式保證工具 |
| Effect UI 頁面等價 | `@effect/vitest`＋`effect/ui/testing` 的 Story／Scene／Play＋`Story.check`（屬性測試自動生成訊息序並收縮失敗）＋`Story.explore`（窮舉訊息與結果的交錯順序找最短失敗路徑） | 頁面遷移的等價底線：Story 證明 update 行為、Scene 證明 view 可達行為、Play 證明全流程；時間用 TestClock 注入（確定性） |
| API 等價的邊界選取 | Golden Master 放置原則（cuff 邊界） | 只在別人依賴的邊界錄 master（API 回應、匯出檔），不錄內部管線中間物；master 太寬會髒到沒人審得動 |

紀律（借來的教訓）：錄影不等於正確——錄到 bug 的 master 要標記並開單，修 bug 與重構分兩步、各自做贈金 master 更新；批准必須逐條人看，不許整批自動 approve。

## 十五、工程規範：CI 效率與嚴謹兼顧、兩人 PR 不衝突（2026-12-23 定版）

### 15.1 責任分區（兩人各守一邊，幾乎不碰同一批檔案）

| 區 | 檔案邊界 | 守護 |
|---|---|---|
| 他的：頁面＋業務邏輯＋兼容插件 | `apps/web/**`、`packages/product/**`、各兼容插件目錄 | 他專注此區，我們不進（只透過契約） |
| 我們的：內核＋系統＋基座 | `kernel/**`、`services/**`、`packages/api|domain/**`、`alchemy.run.ts`、`devenv.nix`、runner | 他不進（需要跨界改動走工單） |
| 共用邊界（鎖） | `packages/api/**` 契約檔、`devenv.nix`、`alchemy.run.ts` | 一次只有一個人能動，改動單獨成 PR、先合先贏，另一人 rebase |

### 15.2 CI 效率規範（嚴謹不靠全量跑，靠增量與快取）

1. **增量情境選擇**：情境集與模組的對應表由依賴圖自動算；PR 只跑受影響集合（目標秒級），全量只在合併門與 nightly 跑。
2. **Closure 快取**：測試結果按 (env_digest, patch_digest, suite_version) 存 R2 快取（14.1 第 3 點同源）；相同輸入不重跑——兩人改不同檔案時共用快取，衝突不發生在 CI 層。
3. **分片並行**：情境集按模組分片，各片獨立 job；總時長 = 最慢一片，不是總和。
4. **PR 大小**：單 PR 單一目的（jj 一級一個邏輯、五分鐘可讀）；超過即拆。基線分支永遠綠：紅燈不合併，不許「先合再修」。
5. **生成檔不手改**：client、型別、split 檔一律機器生成，CI 驗證「生成後無 diff」。
6. **防 flaky**：時鐘與隨機注入（TestClock、種子），禁止真實時間／真實網路進測試；flaky 單獨開單，不許 ignore 續跑。

### 15.2a 六級管線與零重複／零漏洞（2026-12-23 按超大型項目做法重寫）

規模前提：一小時一千個 PR（agent 生產，理論值）。管線六級，每級只跑自己那一類測試，類別互斥、選擇由依賴圖決定：

| 級 | 跑哪裡 | 跑什麼（唯一類別） | 門檻 |
|---|---|---|---|
| L0 本地測試 | 開發機（devenv tasks） | 受影響單元＋Story/Scene（純函數，秒級，Closure 快取命中直接回放） | push 前必綠 |
| L1 預 PR 測試 | GitHub Actions | 受影響集合＋契約測試（Pact 重放） | 紅燈禁止開 PR |
| L2 分支測試 | GitHub Actions（merge queue 預測執行） | 對「main＋佇列前方全部 PR」的合併態跑受影響集合 | 預測通過才留在佇列；Pending Failure 只踢真兇（Trunk/GitHub 做法） |
| L3 dev 合併測試 | GitHub Actions（rollup） | 一段時間窗内所有 PR 的受影響聯集，在 dev tip 上跑一次（Dropbox rollup 形狀）；失敗自動 bisect 到確切 PR | dev 永遠綠 |
| L4 nightly 測試 | 本機機隊＋GitHub（分片） | 上次全面綠以來全部受影響的聯集全量＋合成負載＋變異抽查（Google FC cycle 形狀） | 全面綠才准進金絲雀 |
| L5 金絲雀測試 | CF stage（Alchemy Test 部署） | 真實部署形態的端到端場景＋量測 | soak 無錯誤預算超限 |
| L6 人工 review→main | 人 | 金絲雀穩定後人工核准；main 門=形式化子集（內核相關必跑、其餘受影響） | 人工一票否決 |

零重複的保證：每個測試在 manifest 標唯一級別（L0–L6 之一），級別由「最便宜能抓到該類錯誤的級」決定；選擇=依賴圖閉包 − 快取命中 − 已在該輸入雜湊跑過者（狀態傳播：測試在 N 跑過、N+1 未受影響則狀態沿用，Dropbox/Google 同法）。零漏洞的保證：依賴圖閉包保證「改了就跑」；nightly 全量聯集兜底選測遺漏；變異抽查驗選擇正確性（定期植入錯誤看哪級抓到）。

執行地點分工：L0 在本機（快）；L1–L3 在 GitHub（並行分片）；L4 本機機隊跑重型（Rust 服務負載）＋GitHub 跑全量聯集；L5 在 CF stage（真實運行時）。快取全程共用一份遠端（R2 內容定址），本機與 GitHub 命中同一鍵。

### 15.2b 他的測試 vs 我們的測試（要求不同，架構先行消掉大部分）

- **我們（內核）**：形式化驗證＋矩陣情境，量少但每條必跑相關級；kernel 一改，受影響閉包自動包含全部依賴它的契約測試。
- **他（業務邏輯）**：數量大且不可控——**用架構消掉而不是用 CI 硬跑**：
  1. 業務規則盡量資料化（宣告式規則表＋Schema 驗證），改規則＝改資料，機器生成情境自動覆蓋，不手寫測試。
  2. 元件純函數化（Effect UI 的 Story/Scene＋`Story.check` 屬性生成）——每改一個元件，測試由 Schema 自動生成屬性情境，不逐案手寫。
  3. 契約 Pact 保證：他改業務邏輯只要不破 pact，L2/L3 自動放行；破 pact 才需要人看。
- 結果：他的改動大多在 L0/L1 以生成式情境結案，CI 成本按「改了什麼」收費，不按「他寫了多少業務邏輯」收費；真正的風險面（內核與契約邊界）由形式化小集合把守。

### 15.2c 同倉雙車道：他的 CI 跑他的、我們的重型驗證自己跑（2026-12-23 查證增補）

現成依據：Nx 官方 CODEOWNERS 驅動測試分發（同一檔同時管 review 路由、測試執行、失敗通知，fail-closed)、GitHub 圖選測（affected）、Pact Broker 的 can-i-deploy 閘門、Bazel 的 hermetic＋remote cache。

| 車道 | 跑什麼 | 跑在哪 | 不跑什麼 |
|---|---|---|---|
| 他的（產品車道） | Story/Scene＋生成屬性測試＋Pact consumer 測試；受影響選測由 CODEOWNERS 解析器決定 owner 矩陣 | GitHub Actions（每 owner 一個 required check） | 不跑形式化、不跑內核矩陣 |
| 我們的（內核車道） | Lean 檢查、變異、矩陣情境、攻擊場景、合成負載閘門 | 本機機隊（devenv tasks，hermetic 釘版）＋nightly GitHub 鏡像跑同一組 | 不跑他的業務測試 |
| 介面閘門（兩邊共用） | Pact：他 publish consumer pact → 我們 provider verification 重放 → `can-i-deploy` 雙向擋部署 | Pact Broker（自架小服務；初期同倉可用檔案代替，兩人分倉後上 broker） | 任一邊破契約，閘門紅燈，雙方都不部署 |

關鍵規則：

1. **CODEOWNERS 單一真值源**：review、測試分發、失敗通知三件事只讀同一份檔；未映射路徑 = 錯誤（fail-closed），不許靜默跳過（靜默跳過的管道會綠燈放行未測變更）。
2. **內核與 oikos 不合併進他的項目**：以版本化依賴消費（contract＋向量；runner 協定）。我們「建造他的項目」是建骨架與接線——他拿到的是能跑的 CAFE 形狀工程，界區分明，他只動他的區。
3. **重型驗證只在我們這邊**：形式化與負載閘門在本機機隊常設跑，結果以簽名 attestation 附件進工單；他的車道不需要也跑不動這些，保證靠介面閘門（pact＋型別）而不是靠他也驗一遍。

**單人單機先行、再向合作調整的順序（對應 9.2 重排）：**

1. **單人單機系統（先建）**：這台機器上跑通 kernel（workerd 本地）＋runner＋oikos 一個任務＋自己派單驗收，全部用舊工單系統管自己（demo-cafe-004 就是這樣運作的）。產出：可執行證據＋踩坑清單。
2. **同機雙節點模擬**：第二台機器（或同機第二 runner 實例）配對、對帳、快照互遷——合作介面（配對流程、pact、can-i-deploy）在自家先驗通。
3. **再調合作**：把已驗通的介面形狀凍結成 api 契約；他的車道（GitHub＋CODEOWNERS＋Pact）接上來跑他的測試；我們的重型驗證留在本機機隊不進他的管道，只用 pact 鏡像進他的 L1/L2。
4. **問題預判（提前寫死對策）**：雙人改同一契約檔→鎖規則（所有權單一，他改形狀先發 pact）；他的生成測試量爆增→生成式情境封頂＋快取；兩邊時鐘／版本漂移→契約帶版本＋can-i-deploy 以版本矩陣判；他的 CI 掛→只影響他的區，內核車道照常（lane 隔離）。

### 15.2d CI 執行場地定版：Nix 定環境，場地分工（2026-12-23 查證增補）

問題：CI 要不要在本機 Nix 沙箱運作？答案：**Nix 沙箱定「環境」，不是定「執行地點」**。

| 選擇 | 查證結論 | 決定 |
|---|---|---|
| 本機 Nix 沙箱跑全部 CI | 環境完全一致（dev=CI 同一 derivation），沙箱隔離好；但單機是瓶頸：1,000 PR/小時的爆發在本機排隊就是新瓶頸，且本地 sandbox 有每-action 開銷 | 只用於我們的車道（重型驗證＋本地開發回饋），量小而固定 |
| GitHub 託管 runner | 彈性擴展、ephemeral 隔離、零運維；冷啟動 20–40s／job、cache 恢復走網路（量大時慢） | 他的車道預設（L1–L3）；量測後可換 Blacksmith（實測 1.6× 快、成本 −52%，CI Bench） |
| Blacksmith／Depot 託管 runner | 同為 ephemeral（Firecracker microVM／單租戶 EC2），換一個 `runs-on` 標籤即可；Depot 按秒計費適合短矩陣 job，Blacksmith 長 job 便宜 | 量起來之後切換的彈性選項，現在不綁 |
| 自架常駐 runner | GitHub 官方警告：常駐 runner 非 ephemeral、會殘留前一 job 資料、不可信程式碼可在上面執行（公開倉尤其危險） | **禁用於不可信程式碼**；只准跑我們自己簽出的可信分支 |
| Garnix 等 Nix 專用 CI | 環境一致＋全域快取，benchmark 佐證；但廠商選項較少 | 不選（Cachix 可自架退出路徑更乾淨） |

執行分工修正版（2026-12-23，使用者裁示＋oikos 文件對照，取代上版）：

1. **環境**：一律 Nix 沙箱釘版（devenv＋npins，不寫 flake——照 oikos 既定路線：npins 唯一鎖＋default.nix 模組形態，flakes 的輸入圖與 lock 不用）。Hermetic 是快取命中的前提。
2. **重的全部上 GitHub**：形式化矩陣、合成負載、nightly 全量全在 GitHub 託管 runner 跑（ephemeral、彈性）——本機機隊只跑開發回饋，不承載重驗證（單機瓶頸已證）。
3. **輕的不重要的順手測**：本地煙霧（30 秒級）隨手跑，不佔管線級別。
4. **輕但重要的最高規格**：內核相關的矩陣子集每次相關變更必跑（Lean 向量＋攻擊場景），不因「輕」而降級。
5. **遠端快取**：照 oikos 既定分發層——CI 建一次 → 推binary cache（Cachix 或自架 Attic，chunk 去重＋簽章）→機器按雜湊自取（substitute）；cache 位址與公鑰走 per-org facts 設定面，空值不啟用。只有可信 job 有寫權（快取毒化是供應鏈風險，fork PR 的 job 只讀）。
6. **安全線**：任何不可信程式碼（外部 PR、生成式 agent 產出未驗證碼）絕不在常駐自架 runner 上執行；ephemeral 或沙箱二選一，必須隔離。他的 CI 目前以機器為主是他的現況（設想層面可優化，現在不做），我們先把自己的部分做對。

驗證順序照 oikos 既定：同機復用確認 → VM 配置確認 → 系統層建置 → CI 雲端多機。

### 15.3 嚴謹底線（效率交換不降此線）

- 黃金錄影（present behavior）只在邊界（API 回應、匯出檔、頁面快照），批准逐條人看。
- 變異抽查常設：每批改動抽檢「刪守衛必紅」（minimal-core 已有 mutations 腳本同精神）。
- 行為門（252 第十一節八條）是合併門，不是建議。

### 15.5 強制驗證與證據紀律（2026-12-23 審計後定版，照 Google 等級）

審計結果（實查）：utree 的 `.env.local` 已正確被 ignore；`.devenv/` 與 `.work-system-rust/`（本地 board 資料）原先未被 ignore，已補入 utree `.gitignore`；本倉 jj 曾堆積約 50 個空提交（gitignore 導致內容未入庫的假提交），已全數 abandon 並將設計文件 force-track 入庫，歷史只剩真實變更。

強制規則（每條都有機器檢查點，不是口頭紀律）：

1. **小 CL 原則**（Google eng-practices）：一 CL 一件事、百行級、測試同 CL、堆疊式連續小提交（jj 堆疊天然對應）；review 者可僅因「太大」退回，無需其他理由。
2. **Presubmit 強制**：送審前自動跑受影響集合（fast subset），紅燈不准送審；自動檢查（lint/型別/場景）由機器代勞，不靠人記性。
3. **證據只存原件**：測試結果、API 回應、log 一律存原始檔＋SHA256SUMS，md 只留路徑與雜湊指標；轉寫的文字描述不作證據（轉寫即失真源）。驗證方式：`sha256sum -c` 可直接核。
4. **本地物不上 GitHub**：`.env*`、`.devenv/`、`.work-system-rust/`、secrets、org 資料一律 ignore 並由 CI 的 ignore 檢查把關（新增檔案未被 ignore 且含 secret 模式 → 紅燈）。
5. **jj 衛生即紀律本身**：空提交、試驗殘留、未拆分的大提交是規範違反，合併前用 `jj diff --stat` 與空提交掃描把關；歷史只留可回放的真實變更。

### 15.4 demo-cafe-004 工單（舊工作系統，已開）

- 依賴鏈：tech（ready）→ engspec → smoke → contract → {oikoscheck、kerneldo、fe-pilot 並行} → rustsvc → final-review → settle
- oikoscheck 的已知阻塞：`oikos/pkgs/oikos-run-task.nix` 含未解 jj 合併衝突標記，run-task 包無法建置——修衝突是該段第一步。

## 十六、編排根源修正：驗證與實作完全解耦（2026-12-23，使用者指出 stage_wait 迴圈問題後定版）

病根：實作會話阻塞等驗證（stage_wait 同步輪詢）→ 工具逾時殺等待 → 再等再被殺，看似永遠在 wait；且驗證結果若在工作中途推回，會打斷實作會話的工作狀態。

根源規則（已寫進插件 `spawnStage` 的單一入口，派工時自動注入每個子會話的 prompt，不是靠會話自律）：

| 邊類型 | 語意 | 誰等誰 |
|---|---|---|
| trigger（觸發邊） | 交件提交 → 非同步觸發驗證會話；實作者不感知、不等待 | 沒人等：觸發即結束 |
| hard（硬邊） | settle／accept 只等**自己的**步驟（交件、證據齊全） | 只等自己，不等驗證 |
| observe（觀察邊） | 板面快照唯讀查詢 | 隨時可看，但不阻塞、不要求回覆 |

配套寫死的約束：

1. **沒有等待工具**：`stage_wait` 已刪除（插件提交 e10d5273）；不存在錯誤用法路徑，只能派完結束、結果自動推回。
2. **驗證結果不打斷**：verifier 裁決只寫板面，禁止直接傳訊實作者；實作者只在主動交件／settle 邊界讀板面——中途推回訊息的行為本身被編排契約禁止。
3. **能等什麼**：只有 settle／accept 邊界的硬邊（自己的交件齊全與否）可以等；其餘一切（驗證進度、他人產出、CI 結果）只能觀察，不能等。
4. **依賴鏈清晰**：每張工單的邊在開單時標類型（trigger／hard／observe），主控派工時照邊執行——trigger 邊自動觸發，hard 邊是唯一阻塞點，observe 邊永遠非阻塞。

## 九、未決（談定前不動工，談定即回填本檔）

1. 命令粒度（完成態 vs 操作級）——第 1 階用真實帳本資料回填。
2. 狀態推導歸屬——第 5 階前一律手動標記。
3. 配對流程正式版——第 0 階先定最小版，第 4 階硬化。
4. 測試版真相落點（單主 vs 對帳）——第 3 階以實測衝突定。
5. 排程引擎（Queues+alarm vs Workflows）——P4 實測擇一。
6. 通知升級合併、搜尋用法分工、匯入衝突、稽核保留、隔離單位（251 第三堆其餘項）。

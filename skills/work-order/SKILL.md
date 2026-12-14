---
name: work-order
description: 把使用者原話落成工單、再讓工單流到 PR 與驗收時讀：鏈路追溯、jj 級拆分預設計、閘門分層、條件種類對應、靜默遺失防線。
---

# 工單寫作（按需讀的技能）

工單是原話變成可驗收工作的唯一通道。寫工單前先跑 `just said find <詞>` 查證原話編號，引用編號不引述全文。

## 鏈路（每一跳都要能指回去）

原話 (said id) → 意圖節點 (classify) → 工單（板面 order） → 段 (stage：plan/offer/take/prove) → 任務條件 (conditions/deliverables/touches) → PR（materialize 產出，內文 `Refs #<工單號>`）→ CI 證據（板面 journal 與 CI run 引用）→ 驗收（accept ≠ 作者，機器強制）→ 對帳（verdict 段：未分類清零、未成單節點處置、覆蓋缺失欄同步）。

任何一跳斷掉就是靜默遺失：原話沒分類進不了工單（prove 閘門會擋）、工單沒上板面等於檔案層存在、段結案但覆蓋缺失欄沒人追蹤——三種都要在 verdict 段對帳清零或明列。

## 工單成立時的預設計義務

- jj 級拆分：每支 PR 單一邏輯、五分鐘可讀（≤200 變更行、≤10 檔為預設，超限要在工單寫明例外與理由），順序與歷史形狀在工單 thinking 段定死。
- 每支 PR 的內容、閘門與分層在工單階段定死：臨時分支只跑必要測試、dev 跑整合集合、nightly 跑慢閘門全套、main 全量加嚴格審核。測試選擇要能回答：這改動會壞在哪、哪個閘門抓得到、殘餘風險是什麼。
- 條件種類對應（cp-lab 內核）：example＝具體案例、property＝隨機形狀恆成立（種子可重播）、invariant＝期望不多不少、trace＝軌跡回放、absence＝禁止內容不存在、manual＝人工演練（寫明為什麼無法自動化）、measure＝量測閘（方向與界限）。選種類依驗證對象，不要全部塞 example。
- why 段引用原話編號；facts 段寫已被查證的事實（檔案、報告、實測數字）；unknowns 段寫未定案項與觸發條件，不裝懂。
- suggestion 段寫順序鐵律（哪一步不可跳、為什麼）。

## 靜默遺失防線

- 每條原話至少落進一張工單的一個段，驗收時逐條對帳（said id → 段 → 證據連結）。
- 工單過時就顯式 supersede 或 retract 並留理由，不允許被新單默默擠兌。
- 段結案不等於覆蓋完成：TESTING.md 或對應總表的缺失欄不清空，就在 verdict 明列為未核銷。
- 基礎設施型缺口（沒有對應機制）要開專單處理機制本身，不逐例補丁（matcher 表、註冊表接 handler、政策表、δ 構造論四版的教訓見六層狀態檔）。

## 自然衍生授權

- 執行者在施工中發現衍生缺口（新問題、相鄰缺陷、設計與現實落差）時，**自行開單**：以既有已分類 said 或新記錄的原話為引用，plan 新段（touches 與本段相交者優先掛同單、不相交者開新單），並在交件報告中明列衍生單號與觸發證據。不必等主會話派工；無原話依據的衍生須先 classify。
- 衍生單的優先級循 159 機制（預設 P1，升級走 PriorityBoost 留痕）；衍生不得無限增生：同段衍生超過 3 單時停手回報主會話檢討拆分。
- 驗收者同樣有權衍生：複驗發現的缺口直接開修復段（不只退回），退回+衍生並行。

## 驗收的真實使用權重

- 大多數真缺口在驗收環節才暴露（本機單測全綠、真實 CI/多程序/新目錄才爆）。verdict 段必須包含至少一格**真實使用重放**：以使用者身分走完整路徑（新會話、新目錄、第二程序、CI 首跑擇一適用者），不只跑作者測試。
- 重放發現的數據（延遲、計數、拒絕原因、落差）寫進 verdict 報告作為下輪設計輸入；無數據的「看起來正常」不算證據。
- 設計來自真實使用數據迭代，不來自臆想：新機制（閘門、隊列、儲存）落地後以真實流量觀測（stats 計數器：拒絕分類、prove 耗時、purify 命中、佇列峰值）驗證假設，假設被數據推翻就改設計，不護短。

## 研究義務與流程順序（使用者歷次原話的要求）

- 開工順序不可跳：先工單 → 設計 → 契約 → 形式化驗證 → 契約（凍結）→ 代碼 → 工程完善 → 優化 → 業務邏輯 → 壓測 → 實際沙盒驗收。跳步被發現視同工作系統失效，要進覆盤而不是補一句話帶過。
- 形式化覆蓋面：非業務邏輯的每一行重要程式碼、每個重要工單都要有（成本不構成豁免；只許原理不可模型化並寫明假設與出處）。業務邏輯與內核分離、頻繁變動，不上形式化，改以真實場景壓測與驗收實測把關。
- 遇問題先查軟體工程哲學、概念與歷史（官方文件、論文、既有系統作法），再談自研作法；禁止憑記憶臆寫規格或 API。執行者派工單必須附研究出處（文件/論文/作法對照），查不到出處的設計不得進實作段。

## 機制現況（與板面同步的摘要，細節以報告為準）

- prove 閘門：根會話尚有未分類原話時拒絕 prove（逃生口留痕）；分類集合讀 checkpoint，落後時先 `work_checkpoint` 刷新。
- 板面啟動：cwd 板面損壞時伺服器 degraded 存活，init/doctor 可用，板面工具回明示錯誤。
- 隊列可見性：`work_next` 為活體真相；`doctor_counts` 的 readyQueue 是 checkpoint 快照（帶落後秒數標示，缺段時以 work_next 為準）。
- 施工中（未生效，不要假設）：工單品質閘（157：矩陣宣告/證據下限/gate-debt）、調度批次與優先級（159）、演進註冊表與複本同步（160）。

## 標題與內文

- PR／提交：Conventional Commits，小寫祈使（feat/fix/refactor/perf/build/ci/test/docs/chore；本倉庫自訂 formal:/storage: 需在計劃明示）。
- PR 內文極簡：標題＋一行聲明＋簡短 What＋Refs。Why、證據、清單都在工單（板面）裡以引用累積更新，不複製內容。
- 程式零注釋：語意由命名、型別、規格與測試承担。

## 驗收紀律

- 作者與驗收者必須是不同會話程序；自驗禁止由憑證範圍拒絕，不靠自覺。
- 證據放板面/報告（CI run 連結、測試名單、量測輸出），不放在 PR 自述裡自報數字。
- 每道持續在跑的檢查都要有該擋與不該擋的預期例並實跑過；加規則沒寫預期就讓它失敗。

<!-- BEGIN GENERATED TOOL INVENTORY -->
MCP server 工具（生成時點 binary 的 tools/list）：
- `micro_create`
- `micro_done`
- `micro_list`
- `observe`
- `work_accept`
- `work_archive`
- `work_checkpoint`
- `work_doctor`
- `work_done`
- `work_init`
- `work_intent_classify`
- `work_intent_import`
- `work_intent_status`
- `work_next`
- `work_offer`
- `work_plan`
- `work_priority_boost`
- `work_prove`
- `work_release`
- `work_seal`
- `work_settle`
- `work_status`
- `work_take`
plugin 工具（自 index.ts 定義掃描）：
- `collect_stage`
- `doctor_counts`
- `spawn_stage`
- `stage_remove`
- `stage_status`
- `stage_wait`
- `verify_stage`
<!-- END GENERATED TOOL INVENTORY -->

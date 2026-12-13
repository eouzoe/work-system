# 測試總表（設計的實作驗證階段）

原則：規格先行。先寫 Quint 規格和不變量，跑 `quint run` 找反例、`quint verify` 穷舉，再寫 Verus 的 requires/ensures，Rust 實作是直譯，最後用 ITF 軌跡當測試餵進去對答案。每一條設計要求至少對應一條測試，對不上的要求就是缺口，明列在缺失欄，不假裝覆蓋。

現況基線（2026-12-13 實查）：產品倉測試共 75 條，`cargo test` 全綠，clippy 乾淨。TS 側 cp-lab 的 76 檔驗收測試是歷史 oracle，只作差分向量來源，不算產品證據。

## 1. 意圖層

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| classified 開/掛/無關三種 verdict 都正確折疊出節點 | Rust 意圖折疊單元測試（移植 TS model 案例） | 已有（`src/intent.rs` 單元） |
| 已分類過的原話再分類被拒絕 | 單元測試斷言拒絕 | 已有 |
| 15 條節點邊全部可走、非法邊全部被拒 | 邊表枚舉測試，逐邊正反例 | 部分：邊表同源 Quint EDGES，已測 requirement 主路徑與非法直達，逐邊枚舉待補 |
| promoted 必須指向存在的 requirement 節點 | 單元測試 | 已有 |
| needs 成圈被拒絕 | 單元測試建環 | 已有（含自環，Quint 模擬器先抓到此反例） |
| 未分類與未完成（requirement 未 ordered、decision 未 recorded、correction 未 learned）被 missing 列出 | 單元測試對三種節點各一 | 已有 |
| IntentSpec 意圖閘門（blocked/defer/ready、模糊詞、freeze 釘版） | TS 案例逐條移植 + 500 隨機形狀屬性測試；Quint intentgate.qnt typecheck+模擬 | 已有（工單 140） |
| Quint 意圖規格 `formal/intent.qnt` typecheck + 模擬無反例 | `quint typecheck` + `quint run`（2000 軌跡） | 已有；TLC 穷舉在 CI verify job |
| cp-lab 意圖事件庫（sqlite intent_event）384 筆匯入後折疊結果與 TS 一致 | 匯入 fixture 差分測試（252 已分類、113 節點、五種 kind 計數、29 未完成） | 已有（`tests/intent_behavior.rs` + `tests/fixtures/intent_events.jsonl`） |

## 2. 規則層：格式判定與轉移表

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 弱定義在 Plan 進門被拒且一次回完所有違規 | `tests/orderdef_behavior.rs` 整合測試 | 已有 |
| 合法定義走完整條到歸檔 | 同上，Plan→Offer→Take→Commit→HandIn→Accept→Merge→Archive | 已有 |
| 舊寫法（無條件申報）仍可過關 | 同上 legacy 測試 | 已有（相容洞，見缺口） |
| 條件序列化往返七種全過 | `orderdef` 單元 roundtrip 測試 | 已有 |
| 每種條件的空欄位都被抓、Property runs 上限 100 | 逐種類型單元測試 | 已有（六種類型逐一 + runs=0 與 runs=1000 兩界） |
| doc-count 量測變體被拒（rg -c、grep --count、-n 混合旗標） | 單元測試枚舉寫法 | 已有（含 -nc 與非 md 的反例） |
| 未知欄位拒絕（ConditionDef flatten 已知限制除外，明列） | 單元測試故意多寫欄位 | 部分：Deliverable/ChangeDef 有 deny，ConditionDef variant 未知欄位目前放行，缺口 |
| 轉移表逐格與凍結黃金表一致 | `product_behavior` golden 測試 | 已有 |
| 拒絕句子與 TS renderRefusal 黃金對照 | 差分測試同一備案樣本逐字比 | 已有（model 黃金測試，抓到並修掉 RepairCauseMissing 多前綴一處分歧） |
| Quint 轉移規格 TLC 穷舉（9 份 .qnt） | CI quint verify job | 已有（formal/*.qnt + verify.yml） |

缺口：舊寫法相容洞。所有呼叫端（MCP micro、CLI、TS 日誌重播）遷移完之前，強度閘只在申報了 deliverables/changeDefs 時生效。

## 3. 執行層：編排、信箱、沙盒

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 一般單 prove 後交件（run 失敗拒、空變更拒） | `product_behavior` async prove 測試 | 已有 |
| 1500 併發 job 全部回覆不丟失（舊版 1024 截斷 bug 回歸） | 壓測整合測試 | 已有（engine 單元 drain + handle 批次 1500 全收） |
| 信箱佇列滿時回型別化拒絕，不 hang | engine 單元測試（填滿 1024 佇列後下一發回 QueueFull） | 已有 |
| LayerFS 多會話寫入隔離評估（branch per task vs 現行 agent-build overlay） | spike：本機無 layerfs 與 docker（2026-12-13 實查），先決條件未備 | 評估項：概念已由 136 落地（overlay+sccache），是否引入產品待 spike 數據 |
| 長依賴鏈行為（功能面） | 200 段鏈完整生命週期整合測試 | 已有（功能面）；<10ms 時間閘仍缺失 |
| offer 時意圖閘門攔截 | `product_behavior` offer intent gate | 已有 |
| 雙 agent 並行建置不互污染、產物雜湊相等 | agent-build 雙複本測試 | 部分（136 在 cp-lab 有據，產品倉待搬） |
| prove 子行程逾時殺掉回拒絕（本地二值檢查走同一管道） | 整合測試 sleep 5 + 1 秒逾時設定 | 已有（orderdef_behavior::prove_timeout_kills_hanging_check，WS_PROVE_TIMEOUT_SECS 可調，預設 120） |

## 4. 驗收層：棘輪、淨化、自驗禁止

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 棘輪退化被拒（掉了的通過項、倒退的指標、消失的量測） | `orderdef` 單元測試 + 修復迴圈整合測試 | 已有：prove 逐條跑條件記錄品質，HandIn 前擋倒退，Accept 前重驗 |
| 好品質通過棘輪（含新增量測、相等值） | 單元測試 | 已有 |
| 未登記方向的指標被拒 | 單元測試 | 已有 |
| 淨化：越權路徑被列出、授權內全過 | `orderdef` 單元測試 + prove 整合測試 | 已有（prove 前以 Take 基線比對，見 §4 purify 整合行） |
| touches 前綴語意（授權一個目錄、變更在目錄下） | 單元測試 + prove 路徑淨化 | 部分：purify 前綴語意已測，Task 已帶 touches，prove 前以 Take 時基線比對；無基線（重啟後）或未宣告 touches 時跳過 |
| 實作者自己 Accept 被拒 | MCP 邊界測試（worker 會話驗收自己段被拒、verifier 會話通過） | 已有（mcp_behavior） |
| 空 changes 交件被拒、未驗證變更標籤誠實 | `product_behavior` / model 測試 | 已有（NoChanges/UnprovenChange） |
| 歸檔前重播不一致被拒 | `product_behavior` archive gated by replay | 已有 |

## 5. 儲存與恢復：日誌、檢查點、快照、ship

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 篡改日誌被檢出不靜默接受 | `product_behavior` tampered journal | 已有 |
| 結構字串往返與序列化拒絕未知欄位 | `mmaplog` 5 條單元 | 已有 |
| checkpoint 失敗浮出錯誤不吞 | `product_behavior` checkpoint failure | 已有 |
| 行程被殺後重開資料在（SIGKILL 兒童行程測試） | `mmaplog` 內建測試 | 已有 |
| 種子化崩潰枚舉，oracle 不變量全過 | `tests/dst_seeded.rs` | 已有 1 條，擴 seed 面待補 |
| committed 水位為 0 時只 append 未 sync 的紀錄不被當已提交 | `mmaplog` 邊界測試 | 已有（scan_records 邊界修復：第一筆不再被放行） |
| 段輪替回收舊段（checkpoint 先落盤同步才輪替） | engine 層整合測試（多次 checkpoint 後索引推進、重開板面完整） | 已有（compat_behavior） |
| 目錄 fsync 三處（secret、rename、segment 建立） | 程式碼審查 + VM 斷電演練 | 已落碼：secret 建立、checkpoint rename 後、segment 建立後三處同步目錄；VM 斷電實測仍缺失 |
| 生產預設檔案日誌（fresh 目錄走 FileJournal，既有 segments 目錄保持 mmap） | compat 整合測試（舊 journal.log 重播保留、segment 目錄輪替） | 已有；checkpoint 帶摘要驗證，篡改檢查點被拒（product_behavior） |
| 快照掃描：gitignore 語意與 git 一致、symlink 迴圈不懸、掃描中被刪改重試 | `snapshot` 2 條單元 + 補整合 | 部分 |
| 空倉庫 ship、ship 中途失敗 HEAD 不變 | `product_behavior` ship materializes | 部分：成功路徑已有，失敗路徑待補 |
| MCP 引擎目錄用絕對路徑、從子目錄啟動讀得到板面 | 整合測試換 cwd 啟動 | 缺失 |

## 6. 歸檔、遷移與自我升級

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| v1 checkpoint 讀回、板面等價 | fixture 整合測試 | 已有（compat_behavior） |
| TS 日誌餵 Rust 重播同板面 | 跨語言差分整合測試 | 部分（`product_behavior` binary agrees with library） |
| 新轉移表對全量歷史日誌重播，影響面報告 | counterfactual 整合測試 | 缺失（133 verdict 段） |
| 演練單 900 與生產板面隔離打標 | 整合測試 | 缺失（§5-6） |
| 日誌缺號重號時歸檔 fail-closed | 整合測試 | 缺失（§5-6） |

## 7. 形式驗證與測試的測試

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| Quint 9 份規格 typecheck + TLC/Apalache | CI verify job | 已有 |
| Kani harness（router route_is_total 等） | CI kani job | 已有 |
| Verus 證明（棘輪算術 + decide 合取核心鏡像） | CI verus job 跑 verus/*.rs | 部分：ratchet_proof 與 decide_proof 已進 CI；fold/intent 全稱證明待補 |
| Miri 跑 unsafe 面（mmaplog raw pointer） | CI miri job（nightly 釘版） | 已有 |
| 突變殺傷：改動行存活突變為零 | cargo-mutants --in-diff | 缺失（guard2 段） |
| 條件強度憲法：每產物/變更至少一執行型條件 | Plan 進門 decide | 已有（申報時生效） |
| INTENT 標籤測試真被執行且通過（syn 解析對帳，非 rg 計次） | xtask intents | 缺失 |

## 8. 效能與資源界

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 板面重複讀同 Arc | 整合測試指標相等斷言 | 已有（compat_behavior）；<1ms 時間斷言待補 |
| 長 stage 1000 事件單步成本不隨歷史成長 | perf 段量測 | 缺失 |
| 1000 依賴鏈 settle <10ms | perf 段量測 | 缺失 |
| 批次模式 <500ms/千任務、逐筆如實標 4.7ms | 分開標口徑量測 | 部分（DESIGN 已標，自動閘待補） |
| 指令數閘門（gungraun Ir） | CI perf job | 缺失（133 verdict 段） |
| 磁碟滿回 log-full 拒絕不 panic、blob GC 水位 | 整合測試 | 缺失 |

## 9. 介面與對抗

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| MCP 握手協議 2026-07-28、tools/list schema 與型別一致 | 協定整合測試 | 部分（binary contract lookup 已有） |
| 未知工具、缺欄位、超大參數回 JSON-RPC 錯誤不 panic | MCP 邊界測試 | 已有（mcp_behavior：未知工具、缺欄位、1MB 參數都回應且服務不死） |
| 會話字串偽造冒名被拒（sender-constrained） | 對抗測試 | 缺失（security2 段） |
| 證據自報數字被拒（measured 必須來自 runner 輸出雜湊） | 對抗測試 | 缺失 |
| 秘鑰檔競態、0600 權限、HMAC 常數時間比較 | `engine` 單元 + 檔案權限斷言 | 部分（security 已落，競態測試待補） |

## 10. 端到端門檻

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 全新目錄 classify→建單→接單→prove→驗收→歸檔→重啟程序自舉恢復 | binary MCP stdio 全程測試 | 已有（mcp_behavior；驗收與實作同會話的分角色拒絕仍缺失） |
| 乾淨克隆複製資料夾可建置、測試在獨立 target 上簽證 | 複本建置實跑（2026-12-13 複製原始碼到乾淨目錄、用複本自己的 target 跑全套全綠） | 部分：手動實證已有，自動化進測試套件仍缺失 |

# 測試總表（設計的實作驗證階段）

原則：規格先行。先寫 Quint 規格和不變量，跑 `quint run` 找反例、`quint verify` 穷舉，再寫 Verus 的 requires/ensures，Rust 實作是直譯，最後用 ITF 軌跡當測試餵進去對答案。每一條設計要求至少對應一條測試，對不上的要求就是缺口，明列在缺失欄，不假裝覆蓋。

現況基線（2026-12-13 實查）：產品倉測試共 145 條，`cargo test` 全綠，clippy 乾淨。TS 側 cp-lab 的 76 檔驗收測試是歷史 oracle，只作差分向量來源，不算產品證據。

## 測試分層與條件種類（對應 cp-lab 工單條件內核）

| 層 | 內容 | 條件種類對應 | 執行處 |
|---|---|---|---|
| T0 單元 | src 內 #[cfg(test)]（純函式、邊表、roundtrip） | example（具體案例）、invariant（枚舉斷言） | cargo test（臨時分支閘門） |
| T1 行為整合 | tests/*_behavior.rs（生命週期、介面邊界、行為等價） | example、trace（binary 重播軌跡） | cargo test（dev 閘門） |
| T2 屬性與故障 | dst_seeded 種子化崩潰枚舉、intent 500 隨機形狀 | property（種子可重播）、absence（竄改必拒） | cargo test（nightly 加嚴） |
| T3 端到端 | mcp_behavior 經 binary stdio 全程（classify→…→archived→重啟） | trace（完整軌跡） | cargo test（nightly） |
| T4 形式化 | Quint TLC（dispatch/eventchain/stepflow/intent/intentgate/mmaplog2）、Verus 鏡像、Kani harness、Miri unsafe 面 | invariant 穷舉、measure（perf 閘，缺失） | CI nightly/main 閘門 |

分層原則：下層快而廣（每次改動都跑），上層慢而深（只在 dev 整合與 nightly 晉升時跑）；同一性質不在兩層重複驗證，證據鏈以本表列號引用，不在測試碼裡複製規格文字。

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
| 舊寫法（無條件申報）仍可過關 | 同上 legacy 測試 | 已有（相容範圍明列：僅 conditions 為空＋run 字串非空的 legacy run 形狀；conditions 空且 run 空在 execute_conditions 回 Condition 拒絕） |
| Manual-only 段零執行證據不得通過（decide/prove 一致） | orderdef 單元（decide 拒絕准入、Absence 計執行證據）＋引擎單元（Manual-only prove 回 Condition）＋orderdef_behavior 整合（Plan 進門拒絕、Absence-only prove 通過） | 已有 |
| dedup 拒絕項 checkpoint 持久化（重啟重送必回同一拒絕） | 引擎單元（拒絕→checkpoint→重開→備妥憑證後重送仍回快取拒絕、歸檔清理後重新評估） | 已有（窗口登記：未及 checkpoint 即 crash 的拒絕可能遺失，journal 不寫拒絕行） |
| 條件序列化往返七種全過 | `orderdef` 單元 roundtrip 測試 | 已有 |
| 每種條件的空欄位都被抓、Property runs 上限 100 | 逐種類型單元測試 | 已有（六種類型逐一 + runs=0 與 runs=1000 兩界） |
| doc-count 量測變體被拒（rg -c、grep --count、-n 混合旗標） | 單元測試枚舉寫法 | 已有（含 -nc 與非 md 的反例） |
| 未知欄位拒絕（ConditionDef flatten 已知限制除外，明列） | 單元測試故意多寫欄位 | 部分：Deliverable/ChangeDef 有 deny，ConditionDef variant 未知欄位目前放行，缺口 |
| 轉移表逐格與凍結黃金表一致 | `product_behavior` golden 測試 | 已有 |
| 拒絕句子與 TS renderRefusal 黃金對照 | 差分測試同一備案樣本逐字比 | 已有（model 黃金測試，抓到並修掉 RepairCauseMissing 多前綴一處分歧） |
| Quint 規格 11 份全 typecheck、TLC 穷舉 9 份 | CI quint verify job（eventchain/stepflow/mmaplog2/intent/intentgate/condstrength/shipdiff/capability/increq） | 已有；其餘 2 份 typecheck-only（dispatch 維持 typecheck-only，驗證分工為 quint test＋生成鏈重生成閘＋Verus fold；mmaplog 舊版維持 typecheck-only，TLC 由 mmaplog2 承擔；increq 為前瞻設計規格、無生產對應，不計入 orderdef 覆蓋） |
| 意圖閘門 gate 狀態 blocked/defer/ready 三態 | intent.rs gate + intent_behavior 案例 | 已有（工單 140） |

缺口：舊寫法相容洞。所有呼叫端（MCP micro、CLI、TS 日誌重播）遷移完之前，強度閘只在申報了 deliverables/changeDefs 時生效。

## 3. 執行層：編排、信箱、沙盒

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 一般單 prove 後交件（run 失敗拒、空變更拒） | `product_behavior` async prove 測試；非同步失敗可見（stats prove_error 含 kind/reason，停 taken 可重試） | 已有 |
| 1500 併發 job 全部回覆不丟失（舊版 1024 截斷 bug 回歸） | 壓測整合測試 | 已有（engine 單元 drain + handle 批次 1500 全收） |
| 信箱佇列滿時回型別化拒絕，不 hang | engine 單元 queue_full_is_typed_refusal_not_block（填滿通道斷言 Err(QueueFull)）；Kani 抽象佇列計數器 harness（len≤cap、Full 充要、Disconnected 恆定、push_blocking 條件終止——「對手終將 pop」公平假設明記於 harness 註解，生產 call_blocking 無界等待的 liveness 不宣稱）；classify_send 三分支完整性由 exhaustive match 的編譯期強制擔保（模型距離：std sync_channel 本體為可信邊界不重證，真 channel 試片經本地 Kani 試跑不可行，結果見 kani-trace 執行報告） | 已有 |
| LayerFS 多會話寫入隔離評估（branch per task vs 現行 agent-build overlay） | spike：本機無 layerfs 與 docker（2026-12-13 實查），先決條件未備 | 評估項：概念已由 136 落地（overlay+sccache），是否引入產品待 spike 數據 |
| 長依賴鏈行為（功能面） | 200 段鏈完整生命週期整合測試 | 已有（功能面）；<10ms 時間閘仍缺失 |
| offer 時意圖閘門攔截 | `product_behavior` offer intent gate | 已有 |
| 雙 agent 並行建置不互污染、產物雜湊相等 | agent-build 雙複本測試 | 部分（136 在 cp-lab 有據，產品倉待搬） |
| prove 子行程逾時殺掉回拒絕（本地二值檢查走同一管道） | 整合測試 sleep 5 + 1 秒逾時設定；Quint stepflow 失敗／逾時非終態不變量（停 taken 可重試）；非同步逾時 kind=timeout 可見（product_behavior） | 已有（orderdef_behavior::prove_timeout_kills_hanging_check，WS_PROVE_TIMEOUT_SECS 可調，預設 120）；executor 段：spawn_timed/run_timed 共用核心（暫存檔排空、setsid 進程群組 SIGKILL），Absence 走同一限時路徑，>64KiB 輸出不死鎖且 stamp 正確，孫行程逾時必殺（pidfile 驗證），begin_prove 在途表拒絕重複證明，ProofDone 丟棄計入 stats 可見欄位；landlock 降級收窄至內核不支持類錯誤（ENOSYS/EOPNOTSUPP/EINVAL，子行程探針判定）＋stats landlock-degraded 計數，其餘建置錯誤 fail-closed，escape 探測門保留 |

## 4. 驗收層：棘輪、淨化、自驗禁止

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 棘輪退化被拒（掉了的通過項、倒退的指標、消失的量測） | `orderdef` 單元測試 + 修復迴圈整合測試 | 已有：prove 逐條跑條件記錄品質，HandIn 前擋倒退，Accept 前以累計最佳基線（best/prev/current 之 join）重驗；三代繞過（10→5→7、passed 兩步遺失）必拒、相等與新增通過、checkpoint 重開後基線不回退 |
| 好品質通過棘輪（含新增量測、相等值） | 單元測試 | 已有 |
| 未登記方向的指標被拒 | 單元測試 | 已有 |
| 淨化：越權路徑被列出、授權內全過 | `orderdef` 單元測試 + prove 路徑整合測試 | 已有：三態 verdict（通過／越權／缺基線／掃描失敗），缺基線與掃描失敗 fail-closed，基線入 checkpoint 重啟不遺失 |
| touches 前綴語意（授權一個目錄、變更在目錄下） | 單元測試 + prove 路徑淨化；Verus fence 鏡像（掩碼包含版：基線在且 touches 非空時，touched 超出 allowed 即拒） | 已有：purify 前綴語意已測，prove 前以 Take 時基線比對，圍欄掃描關閉 gitignore 過濾並明列排除集（.git/.work-system-rust/.wsrust/target），重複 Take 覆寫先驗差分全在授權內才允許；未宣告 touches 仍不過濾（相容登記） |
| 實作者自己 Accept 被拒 | MCP 邊界測試（worker 會話驗收自己段被拒、verifier 會話通過） | 已有（mcp_behavior） |
| 空 changes 交件被拒、未驗證變更標籤誠實 | `product_behavior` / model 測試 | 已有（NoChanges/UnprovenChange） |
| 歸檔前重播不一致被拒 | `product_behavior` archive gated by replay | 已有 |

## 5. 儲存與恢復：日誌、檢查點、快照、ship

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 篡改日誌被檢出不靜默接受 | `product_behavior` tampered journal；Quint eventchain v3 不變量（epoch ring fail-closed、checkpoint tip/fold 雙綁、遷移僅乾淨鏈） | 已有（checkpoint tip/fold 為目標語意，生產還原路徑的對齊見規格 ASSUMPTIONS） |
| 結構字串往返與序列化拒絕未知欄位 | `mmaplog` 10 條單元 | 已有 |
| checkpoint 失敗浮出錯誤不吞 | `product_behavior` checkpoint failure | 已有；另：digest 空值拒絕還原（缺 digest 不跳過驗證）、checkpoint epoch 低於 journal 已見最高 epoch 拒絕還原（防回滾復活舊憑證）、checkpoint 成功後 blob GC 接線（keep 集＝baselines 引用雜湊、錯誤浮出，`storagefix_*` 單測三條） |
| 行程被殺後重開資料在（SIGKILL 兒童行程測試） | `mmaplog` 內建測試 | 已有 |
| 種子化崩潰枚舉，oracle 不變量全過 | `tests/dst_seeded.rs`（WS_DST_SEEDS 環境變數擴充種子面） | 已有 |
| committed 水位為 0 時只 append 未 sync 的紀錄不被當已提交 | `mmaplog` 邊界測試 | 已有（scan_records 邊界修復：第一筆不再被放行） |
| 段輪替回收舊段（checkpoint 先落盤同步才輪替） | engine 層整合測試（多次 checkpoint 後板面完整、checkpoint 不再輪替 active 段）＋`mmaplog` 單元（append 輪替不刪段、未 checkpoint 崩潰重開全 ack 恢復、gc 水位回收與未覆蓋保留、短檔修復不 SIGBUS） | 已有（compat_behavior＋mmaplog 單元；刪除權僅在 checkpoint 覆蓋後經 gc_segments 水位回收） |
| 目錄 fsync 三處（secret、rename、segment 建立） | 程式碼審查 + VM 斷電演練 | 已落碼：secret 建立、checkpoint rename 後、segment 建立後三處同步目錄；VM 斷電實測仍缺失 |
| 舊版 journal.log 重播、checkpoint 遷移進 segments | v1 fixture 整合測試（斷言 segment 存在、舊檔移除、板面保留） | 已有（compat_behavior） |
| 快照掃描與 touched/GC 代數 | touched 與 GC keep-set 代數：Quint TLC（`formal/shipdiff.qnt`，含 absent 擴充）；scan 走訪（gitignore、symlink 迴圈）、mtime reuse、blob 寫入：`snapshot` Rust 單元 manual | 部分：掃描中被刪改重試未覆蓋，維持「部分」，不因本段升級 |
| 空倉庫 ship、ship 中途失敗 HEAD 不變 | `product_behavior` ship materializes | 部分：成功路徑已有，失敗路徑待補 |
| MCP 引擎目錄用絕對路徑、從子目錄啟動讀得到板面 | mcp_behavior spawn 換 cwd＋prove 工作目錄回歸測試 | 已有 |

## 6. 歸檔、遷移與自我升級

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| v1 checkpoint 讀回、板面等價 | fixture 整合測試 | 已有（compat_behavior） |
| TS 日誌餵 Rust 重播同板面 | 跨語言差分整合測試 | 部分（`product_behavior` binary agrees with library） |
| 新轉移表對全量歷史日誌重播，影響面報告 | counterfactual 整合測試 | 缺失（133 verdict 段） |
| 演練單 900 與生產板面隔離打標 | 整合測試 | 缺失（§5-6） |
| 日誌缺號重號時 fail-closed | engine 單元 journal_seq_gap_and_duplicate_fail_closed（中段缺號與重號皆在重播斷鏈被拒）；歸檔前 verify_replay 另有重播閘；Kani seq_advance 全稱 harness（跳過/max 語意）與 next_seq 遞增 harness（單 actor 擁有假設、epoch 輪替不重置 seq，見 engine.rs cfg(kani) mod proofs 註解） | 已有（鏈檢測以 Rust 測試為主證，Kani 只證計數器算術） |

## 7. 形式驗證與測試的測試

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| Quint 11 份規格 typecheck + TLC 9 份 | CI verify job | 已有；2 份 typecheck-only（dispatch、mmaplog 舊版依設計維持 typecheck-only）；capability/eventchain 已於 gen7 同步 security2 credential 形狀（epoch/pubkey_fp 綁定、SessionRegistered/SealedCommit kind 域） |
| ITF 軌跡回放（eventchain/stepflow fixtures 逐態比對） | `cargo test --test itf_replay` | 已有（fixtures 由 `QUINT_BIN=quint node scripts/gen_itf_traces.mjs` 以 CI 釘版 quint v0.35.0 生成，種子寫死於 tests/fixtures/itf/manifest.json；逐態比對 transitions 表合法性、第一不一致步即失敗訊號。模型距離：stepflow 驗轉移表合法性、eventchain 以 spec 純函式重算替代（其幀無 stage 狀態），皆不證 apply_fold 業務效果） |
| Kani harness（router route_is_total 等） | CI kani job | 已有：Kani 在生產樹內跑真 route_anomaly，證 totality 與五分支條件斷言（route_is_total、route_holdask_strict_branch、route_holdask_compensation_branch、route_undo_branch、route_proceed_assumed_branch、route_proceed_branch，288 組合 Arbitrary 域；模型距離：生產真函式全稱，不含 engine Offer 接線映射）；seq_advance_properties、seq_advance_monotone_chain、seq_next_increments（純函式算術，單 actor 與不溢位假設明記）；queue_invariants_hold、queue_full_reachable_and_recovers、queue_push_blocking_conditional（抽象計數器模型；真 channel 試片經本地 Kani 0.68 試跑不可行——kani-compiler ICE 與 CBMC futex 不termin，依設計備案全程採抽象模型，std channel 本體為可信邊界、真 channel 行為由 Rust 單元測試守，見 §1 佇列行）；Verus 鏡像另證六分支分類意圖（見下行），兩者互補，接線映射歸 Rust 測試 |
| Verus 證明（棘輪算術 + decide 合取核心鏡像 + fold 生成式等價） | CI verus job 跑 verus/*.rs | 部分：fold 生成式 iff（逐列雙向蘊含、全狀態正反例）已進 base 與發佈樹 CI，兩樹一致；dedup 決策核心案例鏡像與 fence 掩碼鏡像已進 CI（不變量範圍見各檔頭 ASSUMPTIONS，持久面與字串前綴不歸 Verus）；ratchet 集版三維已證（passed/proofs 集合包含 subset_of，trigger 落 old.contains(id)，雙向：包含傳遞與遺失 witness；metrics 映射 metrics_ok 含登記、缺失、方向三分支，違規 witness 可分類為未登記/缺失/退化），算術鏡像保留為計數層陳述；decide 鏡像已進 CI；router 意圖六分支蘊含已釘死（含 Proceed 落地、cls/clarity ≤2 碼域 requires，288 組合域全稱），手寫 is_legal 複本已刪（合法性表只留生成版 fold_proof）；intent 集邏輯全稱證明待補（143 verus-kernel） |
| Miri 跑 unsafe 面（mmaplog raw pointer） | CI miri job（nightly 釘版） | 已有 |
| 突變殺傷：改動行存活突變為零 | cargo-mutants --in-diff | CI nightly mutants job（cargo-mutants 27.1.0 釘版，本機僅取樣/--in-diff）；missed 清單對 `dev-archive/mutants-baseline.txt` 採棘輪：新增存活為零，基線僅得以逐條處置更新（報告 153/160） |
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
| 磁碟滿回 log-full 拒絕不 panic、blob GC 水位 | GC keep-set 代數：Quint TLC（`formal/shipdiff.qnt`）；刪檔遍歷：`snapshot` 單元 manual（`collect_garbage_keeps_referenced_blobs`）；磁碟滿注入待補 | 部分 |

## 9. 介面與對抗

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| MCP 握手協議 2026-07-28、tools/list schema 與型別一致 | 協定整合測試 | 部分（binary contract lookup 已有） |
| 未知工具、缺欄位、超大參數回 JSON-RPC 錯誤不 panic | MCP 邊界測試 | 已有（mcp_behavior：未知工具、缺欄位、1MB 參數都回應且服務不死） |
| 會話字串偽造冒名被拒（sender-constrained） | 對抗測試 | 已有（security2 PR-2/PR-3：客戶端 Ed25519 驗簽→憑證授權→dedup 順序、Take 簽發 v2 短命憑證、legacy HMAC 雙驗遷移窗、Accept/Settle 入口驗簽與公鑰自驗拒絕含空簽名路徑、公開鍵綁定 owner，`auth_behavior` 用例 1、2、3、4、8；稽核 P0 修正：會話種子由引擎 secret 衍生（重啟同名會話可操作）、註冊失敗浮出拒絕命令、Take 淨化基線掃描失敗拒絕接單；gen7 TOFU 綁定：未註冊會話僅當 capability pubkey_fp 相符才註冊、Plan/Offer 不觸發註冊） |
| 證據自報數字被拒（measured 必須來自 runner 輸出雜湊） | 對抗測試 | 已有（security2 PR-3/PR-4：`record_quality` 採集 EvidenceStamp 輸出雜湊並以引擎 Ed25519 簽署，replay/Accept/checkpoint 三處驗簽，checkpoint sha256 digest；held-out 密封條件承諾鎖＋Accept 前密封執行＋板面與 journal 遮蔽，`auth_behavior` 用例 5、6。語義誠實邊界：公開 `echo` 假數字仍被如實簽收，靠密封條件與棘輪覆蓋。PR-5 legacy 退役未做） |
| 秘鑰檔競態、0600 權限、HMAC 常數時間比較 | `engine` 單元 + 檔案權限斷言 | 已有（flock 串行首啟、空檔判損壞、既有檔權限收緊至 0600，`secret_` 單元測試；引擎 Ed25519 金鑰自 secret 種子派生） |

## 10. 端到端門檻

| 測試 | 怎麼測 | 現況 |
|---|---|---|
| 全新目錄 classify→建單→接單→prove→驗收→歸檔→重啟程序自舉恢復 | binary MCP stdio 全程測試 | 已有（mcp_behavior 全程含 self-accept 拒絕與 verifier 通過） |
| 乾淨克隆複製資料夾可建置、測試在獨立 target 上簽證 | 複本建置實跑（2026-12-13 複製原始碼到乾淨目錄、用複本自己的 target 跑全套全綠） | 部分：手動實證已有，自動化進測試套件仍缺失 |

# MVP 系統架構（迷你工業級系統原型）— 工單 263 草案

> 狀態：draft，待使用者確認需求、範圍與基線後凍結。
> 定位：不是「純內核 + 文件」，也不是重寫一套新系統；是**基於既有 `work-system-rust` 迭代**的迷你工業級系統原型。內核不是單一東西，而是散在系統裡的六個種子（A–F），被同一個 Rust 原生閘門守住。

## 0. 依據（來源）

- 使用者 2026-12-26 最新指示（原文）：
  > 基於現有rust系統迭代 還是如何 然後現在就應該要有系統架構圖了 因為這個mvP不可能是純內核 充其量只能說內核蘊含多個種子 有不同的部分 算是一個迷你工業級系統原型 而且工單要額外在掛載使用之後 再安排一部分真實任務 透過完成後去自行在真實任務上使用來收集數據 確認效果 然後形式化驗證可以你先寫 同樣地 性能閘門 正確任務測試 錯誤任務測試 預期效果 要達成什麼 不應該做到什麼 的測試 rust那一套測試 型別 都應該在我們定好的基線下具備
- 使用者 2026-12-26 對 262 失敗模式的追問（原文）：
  > 那你現在這樣的工單 你能保證不會繼續重現剛才262的 設計很大 實作瞬間靜默縮水 回來之後你還講三小屁話說 沒問題了 的問題了
  這問句直接對應 §6.5「反靜默縮水」硬約束；不靠實作者口頭保證，靠會失敗的閘門與獨立重跑。
- 先前原話（`dev-archive/design/lab/corpus.jsonl`）：`43b6af1f`（意圖工程／形式化最怕定義錯誤）、`f5b33b99`（先有需求才有設計）、`4531cac7`（宣稱必須跑在證據後面）、`30985328`（單一事實、全通路統一、可驗證）、`6d1fef3f`（可對賬、可審計、可追溯）、`fe861536`（先寫成文件、入隊前確認）、`e432b9f1`（只在必要時意圖工程）、`14535fff`（先讓單一任務穩定可用）。
- 既有程式與報告：`src/`（engine/actor/execute/fold/store/auth/prove/orderdef/intent/journal/mmaplog/snapshot/mcp/main）、`dev-archive/research/236-performance-audit.md`、`dev-archive/design/intent-contract/`、`dev-archive/design/lean/WorkKernel/IntentContract.lean`、`dev-archive/design/minimal-core/`。

## 1. 迭代決策：基於既有 Rust 系統迭代，不重寫

- 基底是既有 `work-system-rust`：引擎狀態機、`Engine`/actor、append-only journal、fold、orderdef、intent、MCP 工具面、既有測試與 CI 全部保留。
- 262 的 Lean 規格與 `intent-contract` Rust 程式碼不是另一套產品，而是**被吸收進主 crate 的種子**（移入 `src/contract/` 並以主 crate 的 `cargo test` 為唯一閘門；獨立的 `dev-archive/design/intent-contract/` 不再當成品）。
- 262 的限制「不改生產 `src/`」取消：要掛載就一定要改引擎與 MCP 的閘門路徑；改動必須遵守既有狀態機/事件帳不變量，既有測試不得退化。
- 不做大爆炸重寫；不另開一個作業系統；不做純內核臆測。這個 MVP 是能實際運行、被掛載、被使用、會收集數據的迷你系統原型。

## 2. 系統架構圖

```mermaid
flowchart TB
  subgraph EXT["來源（唯讀）"]
    DB[("opencode.db / corpus.jsonl<br/>原話 sid8")]
    MEM[("記憶與決策帳<br/>cid · ledger · 研究報告")]
  end

  USER["使用者<br/>意圖工程確認"]

  subgraph WS["既有 work-system-rust（迭代，不重寫）"]
    SURF["MCP / CLI 介面<br/>work_plan · work_take · work_prove<br/>work_done · work_accept · work_settle · work_archive"]

    subgraph SEEDS["MVP 種子（內核的多個部分，分散在系統內）"]
      SA["種子 A 來源與意圖<br/>SourceRef(said/cid) · Intent · 歧義閘門"]
      SB["種子 B 契約與工單<br/>work-order/v0 · RawContract → CheckedContract"]
      SC["種子 C 形式規格<br/>Lean WorkKernel · 定理 · conformance vectors"]
      SD["種子 D 執行與證據<br/>AcceptanceRunner · EvidenceBundle(sha256)"]
      SE["種子 E 判定與棘輪<br/>verdict · RejectionCode · Baseline"]
      SF["種子 F 掛載與資料回收<br/>engine/MCP 掛載點 · dogfood 資料"]
    end

    ENG["既有引擎核心<br/>actor · execute 閘門 · orderdef · intent<br/>fold · auth · store · prove"]
    J[("append-only journal（真相）<br/>checkpoint 只是快取")]
  end

  subgraph EXEC["執行邊界"]
    RUN["runner 在 stage workspace 執行<br/>sh -c · timeout · exit/stdout/sha256"]
    DATA[("dogfood 資料<br/>真實任務 JSONL：時間·嘗試·拒因·hash")]
  end

  subgraph GATE["Rust 原生基線閘門（cargo test）"]
    GF["形式閘門<br/>lake build · 無 sorry · 定理數棘輪 · 變異"]
    GT["型別／schema 閘門<br/>封閉型別 · deny_unknown_fields · forbid unsafe"]
    GP["正確任務測試（正例）"]
    GN["錯誤任務測試（負例／過去失敗）"]
    GE["預期效果測試<br/>必須達成／不得做到"]
    GPERF["性能閘門<br/>基線 JSON · 不回歸"]
    GR["報告可重跑閘門<br/>claim → command/hash"]
  end

  USER -->|確認意圖與來源| SA
  DB --> SA
  MEM --> SA
  SA --> SB
  SC -.->|先寫規格，Rust 對接| SB
  SC -.->|判定／閘門定理| SE
  SURF -->|work_plan：契約先過 check| SB
  SB --> ENG
  SURF -->|work_prove / work_done| SD
  SD --> RUN
  RUN --> SD
  SD -->|evidence| SE
  SE -->|只有 ACCEPT 才放行| ENG
  SURF -->|work_accept / settle / archive 只認 verdict| SE
  ENG --> J
  RUN --> DATA
  SE --> DATA
  DATA -->|效果確認與摩擦回寫| GATE
  GATE -->|棘輪只升不降| SE
```

### 文字版（同一張圖）

```text
原話/記憶 → [種子A 來源與意圖] → [種子B 契約與工單]
                                      │  (種子C Lean 規格先寫、conformance)
                                      ▼
使用者/MCP → work_plan ──check──► [既有引擎 execute/fold/journal]
                                      │
                  work_take(workspace) ▼
                     [種子D runner 執行 acceptance] → stage workspace
                                      │
                                      ▼ EvidenceBundle (exit/stdout/sha256)
                     [種子E verdict] ──ACCEPT only──► work_accept / archive
                                      │ REJECT（零狀態副作用，可重跑）
                                      ▼
                     [種子F dogfood 真實任務資料] → 基線/閘門 → 回寫棘輪
```

## 3. 內核種子與既有基底

| 部分 | 內容 | 主要型別／產物 | 掛在哪 | 由哪個閘門守 |
|---|---|---|---|---|
| 既有引擎基底（非新種子） | 板面狀態機、actor 信箱、命令閘門、fold、journal、auth、prove、MCP、CLI | 既有 `src/*` 與 `tests/*` | 原本就在運作 | 既有 `cargo test --locked`、clippy、fmt 與 CI |
| 種子 A 來源與意圖 | 原話/記憶 → 確認過的意圖；缺來源或歧義拒絕 | `SourceRef`（said/cid/path/url）、`Intent`、`Derivation` | 契約/工單前、`work_plan` check | 型別／schema、負例測試 |
| 種子 B 契約與工單 | `work-order/v0` 與 IntentContract 的封閉 schema、靜態檢查 | `RawContract` → `CheckedContract`、`OrderSpec`、`ValidatedOrder` | `src/contract/`；`work_plan` 進門 | 形式規格鏡像＋conformance＋負例 |
| 種子 C 形式規格 | 先寫 Lean：契約、判定、掛載閘門、棘輪；無 sorry；指定定理棘輪 | `dev-archive/design/lean/WorkKernel/*.lean`、conformance vectors | 規格權威；Rust 對接 | 形式閘門（`cargo test --test formal_gate`） |
| 種子 D 執行與證據 | 在 stage workspace 跑 required command acceptance，記 run/exit/stdout/sha256/timeout | `AcceptanceRunner`、`EvidenceBundle`、`EvidenceEntry` | `work_prove`／`work_done`；runner 子命令 | 正例／負例／證據重算測試 |
| 種子 E 判定與棘輪 | 只依證據判定 ACCEPT/REJECT；基線只升不降 | `VerdictOutcome`、`RejectionCode`、`Baseline`/`Ratchet` | `work_accept`、`work_settle`、`work_archive` | verdict soundness（Lean＋Rust）、棘輪測試 |
| 種子 F 掛載與資料回收 | 把 A–E 接進既有引擎/MCP；真實任務跑完後收集資料確認效果 | journal 新事件、MCP 參數、dogfood JSONL、報告 | `src/engine/*`、`src/mcp.rs`、dogfood 流程 | 掛載整合測試、效果測試、報告重跑 |
| TCB（不保證） | 命令真的被執行、無自洽偽造、無 sandbox/eBPF 隔離；SHA-256 無碰撞；Lean/rustc/OS | — | 明列在報告與契約 | 不假裝覆蓋；若要保證需另做 microVM/eBPF |

## 4. 主流程與掛載點（必須真的接進既有系統）

| 步驟 | 既有／新增入口 | 行為（fail-closed） | 拒絕時 |
|---|---|---|---|
| 1 意圖工程 | 使用者＋原話/記憶 | 產出 `Intent`（`confirmed`）與 `SourceRef`；必要時回問 | 未確認／缺來源／有歧義：不得進下一步 |
| 2 工單／契約 | `work-order/v0` JSON ＋ IntentContract | 封閉 schema；`check`（來源、confirmed、無歧義、可執行 acceptance、唯一 id、引用存在、無環） | 不建段、不改板面 |
| 3 開單 | `work_plan`（MCP）→ `PlanCmd` | 契約必須先過 `check`；把契約摘要與來源綁到 stage，寫入 journal | 拒絕並回可見原因；零狀態副作用 |
| 4 接單 | `work_take`（既有 workspace） | 工作根＝stage workspace；runner 只在此執行 | 無 workspace/越權拒絕 |
| 5 執行與證據 | `work_prove`／`work_done` | runner 跑該段所有 required command acceptance；產 `EvidenceBundle`（run/exit/stdout/sha256）並記入 journal | 超時、exit≠0、缺證據皆不得交件 |
| 6 判定 | `verdict()`（Lean 鏡像） | 只有每條 required acceptance 恰有一份良證據才 ACCEPT；否則 REJECT 並附代碼 | REJECT 不改板面、不發效果、可重跑 |
| 7 驗收 | `work_accept` | 非作者（既有非自驗）＋ verdict ACCEPT ＋ evidence digest 相符 | 拒絕 |
| 8 收尾 | `work_settle`／`work_archive` | `work_settle` 不得再繞過：一律走同一 check/runner/verdict 閘門；archive 需已驗收 | 拒絕；不得靠 settle 跳過 |
| 9 資料回收 | dogfood 流程 | 真實任務結果、時間、拒因、嘗試次數、雜湊寫入 JSONL；報告可重跑 | 無證據不得宣稱效果 |

## 5. 真實任務與資料收集（掛載使用之後）

掛載完成且基本使用（同一條 MCP 路徑）走通後，**同一張工單**再安排一批真實任務：

- 數量與性質：5 張真實任務（優先取 repo 真實待辦／使用者確認過的原話需求），不是為了測試捏造的假任務；至少涵蓋 2 種以上工作類型（例如：修 bug／補測試／小工具改進／形式規格補強），每張都要有可追溯來源（said sid8 或經確認的意圖節點）與可執行 acceptance（不接受只有 `grep` 自己寫的檔案這種空轉條件）。
- 執行方式：用已掛載的 MCP/引擎路徑在真實 repo 上跑：`work_plan`（綁契約）→ `work_take`（stage workspace）→ 實作 → `work_prove`/`work_done`（runner 產證據）→ `verdict` → `work_accept` → `work_archive`。dogfood 使用獨立 engine/board 目錄，避免污染正式板面，但任務本身與工作區是真的。
- 至少 1 張要包含「第一次被拒（例如缺證據、exit≠0、驗收條件未達）→ 修正 → 重跑 ACCEPT」的真實失敗過程，作為冤錯／重試資料，不是全綠樣板。
- 收集欄位（`dev-archive/design/mvp-dogfood-data.jsonl`）：task_id、來源 refs、契約 digest、attempt 次數、每次 verdict 與 rejection codes、每條 acceptance 的 run/exit/sha256/duration_ms、整段 wall time、MCP 呼叫次數、摩擦點、人工確認結果。
- 效果確認（寫進 `mvp-dogfood-report.md`，每條 claim 附 command／輸出／hash／重跑方式）：
  1. 5/5 真實任務最終經掛載路徑 ACCEPT 並歸檔；1/5 以上有真實 reject→rework 紀錄。
  2. 負向探針（缺證據、竄改、部分通過、自驗、settle 繞過等）全數被拒，零 false accept。
  3. 拒絕時零板面狀態變更、零效果外洩。
  4. 量到的開銷落在性能基線內；摩擦清單回寫成下一版閘門或修正，不口頭帶過。

## 6. 基線與閘門（定好的基線，全部 Rust 原生 `cargo test`）

| 基線 | 定義（先訂死） | 怎麼守 |
|---|---|---|
| **形式基線** | 先寫 Lean：既有 IntentContract 47 定理＋新 MvpGate 定理（`plan_requires_checked_contract`、`accept_requires_verdict_accept`、`reject_leaves_state_unchanged`、`self_accept_blocked`、`settle_no_bypass`、`ratchet_monotonic` 等）；`lake build` 成功、0 sorry、定理數只升不降、關鍵定理名存在；移除守衛的變異必使 build 失敗；Rust 以同一批 vectors 對接 | `cargo test --test formal_gate`；正式閘門納入 `cargo test --locked` |
| **型別／schema 基線** | 封閉型別（`deny_unknown_fields`）：`SourceRef`、`Intent`、`Requirement`、`Acceptance`、`Task`、`RawContract`→`CheckedContract`、`OrderSpec`/`ValidatedOrder`、`EvidenceEntry`/`EvidenceBundle`、`VerdictOutcome`、`RejectionCode`、`Baseline`/`Ratchet`、`DogfoodRecord`；`#![forbid(unsafe_code)]`；未知欄位／未知 kind 拒絕 | `tests/contract_types.rs`、既有測試、`cargo clippy -D warnings` |
| **正確任務測試（正例）** | 合法契約過 check；完整 MCP 路徑（plan→take→run→evidence→verdict ACCEPT→accept→archive）成功；證據 hash 與 stdout 重算相符；重放一致；至少涵蓋一般任務與拒絕後重試成功 | `tests/mvp_correct.rs` |
| **錯誤任務測試（負例）** | 262 靜態 13 案＋執行期 10 案，加上掛載路徑過去事故：無契約開單、未確認、缺來源、歧義、manual-only、空 run、無證據、竄改 stdout/hash/exit、部分通過、未知 aid、超時、exit≠0、自我驗收、跳過 check/verdict、`work_settle` 繞過、未驗收歸檔、重複／循環／未知引用 — 全部必須拒，且斷言結構化拒因 | `tests/mvp_negative.rs` |
| **預期效果測試（要達成／不該做到）** | 要達成：ACCEPT 後狀態合法前進、效果只透過驗收釋放、archive 可重播。不得做到：拒絕不得改板面或發效果；未驗收不得 hand-in/accept/archive；不得自驗；不得以 settle/done 繞過；不得降低既有基線；不得把自然語言自述當證據 | `tests/mvp_effect.rs` |
| **性能基線** | 在固定主機/建置下先量測並存 `dev-archive/design/mvp-perf-baseline.json`；閘門（debug 測試環境、取中位數，避免單次負載 flake）：`check`（20 task × 20 acc）p99 ≤ 5ms；`verdict`（20 required）p99 ≤ 5ms；runner 單條 `true` 額外開銷中位數 ≤ 200ms；完整掛載流程（plan→take→prove→accept→archive）中位數 ≤ 2000ms；既有 `perflong`：`handinUs < 50000`、`chainPlanMs < 5000`、`boardFirstUs < 50000`；`bench1000` tier2 ≤ 1000ms。記錄實測後只允許變好（棘輪） | `tests/mvp_perf.rs` |
| **報告／棘輪基線** | `dev-archive/design/mvp-baseline.json` 記定理數、向量數、正／負／效果測試數、性能數字；規則：只升不降。最終報告每條 claim 必須是 command＋輸出＋hash＋重跑方式，`tests/mvp_final_gate.rs` 驗證結構與對帳 | `cargo test --test mvp_final_gate`、`cargo test --locked`、clippy、fmt |

性能門檻為本草案的初始上限；若 T9 初測發現主機差異，只能在第一次基線記錄前調整並公開寫明，之後依棘輪只能持平或變好。

## 6.5 反靜默縮水（防止 262 重演）

262 的失敗不是程式寫錯，而是「設計時承諾的 R/G 沒有被機械綁到驗收；實作時把做不到的部分靜默移出範圍、驗收只測自己寫的弱條件、回來只講『沒問題』」。本工單把這條路堵成會直接失敗：

1. **需求→任務→驗收→測試對帳**：`R1–R22`、`G1–G18`、`A1–A14`（263 實作）與 `failure-register.json` 64 條、`A15–A18`（264 驗證）每一條都必須在 `dev-archive/design/mvp-baseline.json` 具名映射到 task、acceptance 與實際測試名稱；`tests/mvp_final_gate.rs`（263）與 `tests/mvp_antishrink.rs`／`tests/mvp_failure_matrix.rs`／`tests/mvp_reuse.rs`／`tests/mvp_source_matrix.rs`（264）解析凍結清單與 `cargo test -- --list` 對帳，缺任何一條即失敗。不得用「差不多」「代表測過了」交差。
2. **凍結鎖（`dev-archive/orders/plan/263-lock.json`）**：使用者確認後，把 263 的 R/G/A、baselines、non_goals、known_gaps、TCB、failure-register 清單的內容做 SHA-256 鎖定；263 只到 T11/A1–A14。之後任何「把需求降級成非目標／TCB／v2／下一單」「刪弱驗收」「調鬆性能門檻」都必須有使用者確認的 amendment 條目並更新鎖；偷改即 264 的 `mvp_antishrink` 失敗，不得結案。
3. **突變必須被殺**：對關鍵守衛做變異（`check` 的來源／確認守衛、verdict 必要條件、掛載閘門、`work_settle` 不繞過、自驗拒絕、棘輪檢查），各自對應測試必須 FAIL；若移除守衛測試仍綠，視同驗收沒咬住，閘門失敗（正式紀錄存進基線，只增不減）。
4. **非實作者獨立重跑（264，由設計會話執行）**：263 的工作單沒有 T12 任務——不是靠自然語言叫實作者別做，而是驗證任務根本不在 263 裡；獨立驗證另立工單 264（`dev-archive/orders/plan/264-verify-263.json`），只由設計會話（非 T1–T11 實作者）執行：驗 lock hash、重跑 A1–A14、撰寫並跑 A15–A18、寫 `mvp-independent-verify.md`。實作者自述、總結式「全綠」不算驗收。
5. **報告只收原始證據**：`mvp-report.md`／`mvp-dogfood-report.md` 每條 claim 必須有 command、exit code、原始輸出（或保存檔路徑＋SHA-256）、重跑方式；`mvp_final_gate` 機械檢查每條 A、R 都有對應條目，缺即失敗。禁止用「應該沒問題」「大致完成」這類自然語言代替。
6. **棘輪＋測試清單基線**：定理數、向量數、正／負／效果測試數、性能基線與具名測試清單都寫入基線，只升不降；刪測試、改名逃避、降 count 都會紅。
7. **停止規則**：實作時發現做不到或有取捨，狀態改 `blocked`，附證據回報使用者並等裁決；不得自己把需求搬到 non_goals/TCB/v2，也不得用「簡化處理」偷偷縮水。
8. **誠實界線**：若實作者惡意偽造證據且獨立重跑者也被騙，那仍屬 TCB；本機制保證的是「靜默縮水／靠嘴巴結案在流程上走不通」，不是讀心術。

## 6.6 先抄現成與原話來源矩陣（2026-12-26 修正）

使用者追問：「不是說要儘可能抄現成的 怎麼沒看到；有多少前面的原話根本沒有被分類沒有被處理沒有被記憶」。實查並補入兩份硬基線：

- **先抄現成（`mvp-reuse-matrix.json`，R21/G17，264 A17）**：RE-01..RE-12 指定重用既有 `src/engine/prove.rs` 執行/逾時/Landlock/stdout、`journal/fold/store/execute/auth/crypto`、`mcp.rs`＋`rmcp`、262 種子（47 定理/vectors/13+10 案例/order validator/runner/verdict/evidence-v0）、`minimal-core` Lean 32 定理與 `Ratchet.lean` 模式、既有 Cargo 依賴、`bench1000`/`perflong`、`usage_simulation`/`mcp_behavior` harness、`corpus`/sid8 工具；REJ-01..05 明列不用（Temporal/CF/SQLite memory store/舊 Quint-Verus-Kani-ITF/microVM-eBPF-Reel/.py 當閘門）。不能重用才准自寫，且必須寫理由。
- **原話不得靜默失憶（`mvp-source-matrix.json`＋`mvp-source-snapshot.jsonl`，R22/G18，264 A18）**：現行 DB root 原話 **1,257 則／13 sessions**（至 2026-12-26T14:21Z）；checkpoint 只有 **476** 有效已分類、**781 未分類（62.1%）**、**1,972 ghost keys**；vault 只有 **521/1,257（缺 736）**；lab corpus 只有 **1,212（缺 45）**。263 初版 sources 只引 **8 則（0.66%）**、全部設計文件合計只引 16 則（1.3%）——確實是靜默失憶。現建立 1,257 快照與 R1–R22→87 則真實 said 的來源矩陣，並如實列帳未清償數字；全量清償另立 **265-corpus-clearance.json（draft）**，263/264 不宣稱已清償。

## 7. 工單 263 任務地圖（詳見 `dev-archive/orders/plan/263-mvp-redeclaration.json`）

> 失敗清冊與工單哲學已納入：`dev-archive/design/failure-register.json`（64 條）、`FAILURE-REVIEW.md`、`WORK-ORDER-PHILOSOPHY.md`。263 實作：R1–R22／G1–G18／A1–A14；獨立驗證 264：A15–A18（設計會話執行）；partial/deferred 舊缺口明列 `known_gaps`，不冒充已修。

| 波次 | 任務 | 內容 | 依賴 |
|---|---|---|---|
| wave 0 | T1 | Lean 形式規格＋形式閘門（先寫） | — |
| wave 1 | T2 | 吸收 262 種子進主 crate；釘死型別/schema/來源 | T1 |
| wave 2 | T3 | runner／evidence／verdict Rust 鏡像、conformance、修掉 flaky 時序斷言 | T2 |
| wave 3 | T4 | 引擎掛載：journal/fold/plan check、prove runner+verdict、accept 只認 verdict、settle 不繞過 | T3 |
| wave 4 | T5 | MCP/CLI 工具面掛載（實際可用的入口） | T4 |
| wave 5（並行） | T6／T7／T8／T9 | 正例測試／負例測試／效果（必須達成–不得做到）測試／性能閘門＋基線 | T5（T9 另依 T3） |
| wave 6 | T10 | 5 張真實任務走掛載路徑＋資料收集＋效果報告 | T5, T6, T7, T8, T9 |
| wave 7 | T11 | 總閘門、棘輪基線、可重跑報告、提交 | T1–T10 |
| 外部 | 264 | 非實作者獨立驗證（設計會話執行；不在 263 任務內）：lock、重跑 A1–A14、A15–A18（反縮水/失敗矩陣/重用/來源矩陣）、原始證據 | 263 T11 |

## 8. TCB 與不做（本單不宣稱）

- TCB：命令真的被執行且 stdout 未被自洽偽造（沒有 sandbox/eBPF/microVM 隔離，host runner 誠實為假設）；SHA-256 無碰撞；Lean kernel/toolchain、rustc、OS/Nix；意圖語意是否正確由使用者意圖工程確認。
- 不做：microVM／eBPF／Reel 正式協定、多機／網路／UI／utree 接入、調度最佳化／embedding、常駐意圖 agent 全貌、形式化全覆蓋。

## 9. 待使用者確認

1. 就照這條路線：**基於既有 `work-system-rust` 迭代、262 種子吸收進主 crate、允許改 `src/` 掛載閘門**？
2. 「命令真的被執行／無自洽偽造」這次仍放 TCB（不保證，明列），還是要納入保證集（那就要做 microVM/eBPF）？
3. 真實任務 5 張（含至少 1 張真實 reject→rework）＋用獨立 dogfood engine 目錄，這樣夠嗎？
4. 性能初始門檻照 §6 可以嗎？或有哪一項要更嚴／放寬？

# 工單的哲學（= MVP 要造出來的東西，規格化制式化版）

> 來源：使用者 2026-12-26 定調——「其實工單的哲學也就是我們之後要造出來的，只是規格化制式化而已」。
> 本檔把工單從「文件格式」提升為**可執行契約**；MVP 的 Rust 型別、閘門、基線與報告，就是這套哲學的第一版參考實作。

## 1. 工單不是便條，是有界可執行契約

一張工單必須能回答九個問題，缺一即不算工單：

| # | 工單問題 | 欄位／性質 | MVP 的型別／機制 |
|---|---|---|---|
| 1 | 從誰的話、哪份證據來？ | `sources`（said sid8／cid／path／url）＋推導 | `SourceRef`、`Intent(confirmed)`、source resolver（無 ghost） |
| 2 | 到底要什麼結果？ | `goal`、`why`、`requirements` | `Requirement`、`Intent`、契約 `check` |
| 3 | 這次保證到哪裡？ | `guarantees` G（全稱、可反駁、對應測試／證明） | `Guarantee`、Lean 定理／Rust 測試／閘門對帳 |
| 4 | 哪裡不保證／假設是什麼？ | `tcb`、`assumptions`（明列） | `TcbItem`、報告 TCB 節（不得偷藏） |
| 5 | 哪些不做？ | `non_goals`、`known_gaps`（舊缺口也要明列，不靜默消失） | `NonGoal`、`KnownGap`、deferred 清冊 |
| 6 | 怎麼拆、誰先誰後？ | `tasks`、`depends_on`、`wave`、`lane`、`execution_plan` | `Task`、`Wave`、`Lane`、`ExecutionPlan`（Rust 驗證器） |
| 7 | 怎樣才算過？怎樣算不過？ | `acceptance`（可執行 command；禁 placeholder）、失敗案例矩陣 | `Acceptance`、Fail-closed `check`、負例測試、突變擊殺 |
| 8 | 憑什麼說做完了？ | `evidence`（command／exit／stdout／sha256）、`verdict`、獨立驗證 | `AcceptanceRunner`、`EvidenceBundle`、`VerdictOutcome`、`IndependentVerify` |
| 9 | 通過後留下什麼、下次怎麼更嚴？ | `report` claim→evidence、`baseline` 棘輪、`dogfood` 資料、失敗回寫 | `Baseline`、`Ratchet`、`DogfoodRecord`、`failure-register` → 新閘門／新工單 |

## 2. 十條硬性質（規格化）

1. **來源不可偽**：沒有可解析來源的意圖／需求／驗收不得存在；來源要能指回真實原話或已確認決策，不是事後補的編號。
2. **有界完美**：完美 = 保證集 G 全部成立且有證據；不是「感覺差不多」。G 之外由 TCB／non_goals／known_gaps 誠實界定。
3. **可解化**：不可解的總需求拆成有界子問題；每個任務只承諾它能證明的部分。
4. **任務是偏序不是清單**：depends_on／wave／lane 明列；同 wave 可並行，不得跨 wave 搶跑。
5. **驗收先於實作、證據先於宣稱**：驗收條件是可執行的外部觀察；placeholder（`true`、`exit 0`、`test -s`、自寫檔 grep…）不算驗收。
6. **角色分離**：寫者不等於驗收者；實作者不能自己宣告工單完成；必須非實作者獨立重跑。
7. **反靜默縮水**：R/G/A/baseline 有凍結鎖；任何降級（移到 non_goals／TCB／v2／下一單）都要有明示 amendment，不能偷偷發生。
8. **失敗即閘門**：每個過去失敗案例都要有可執行負例或明列 deferred 理由；事故→測試→閘門→棘輪。
9. **棘輪只升不降**：定理數、測試數、負例數、性能基線只允許變好；降低即失敗。
10. **真實使用回流**：完成不是流程結束；真實任務資料與摩擦回寫成下一版基線或新工單。

## 3. 工單流程（同時是系統流程）

```text
原話／記憶 → 意圖工程（人確認）→ 工單草案（來源＋G/TCB/non_goals）
  → 使用者確認 → 凍結鎖（SHA-256）＋ready
  → 形式化先行（Lean 規格／定理）
  → 分波實作（Rust 鏡像／掛載／測試／效能）
  → 證據（runner/verdict/journal）
  → 非實作者獨立重跑
  → 棘輪基線更新＋報告 claim→evidence
  → 真實任務使用（dogfood 資料）
  → 失敗／摩擦回寫 → 下一張工單
```

## 4. 欄位即型別（MVP 對應）

- `work-order/v0`：嚴格封閉型別（`deny_unknown_fields`），欄位包含 `sources`、`goal`、`why`、`guarantees`、`tcb`、`non_goals`、`known_gaps`、`constraints`、`deliverables`、`tasks`、`acceptance`、`execution_plan`、`baselines`、`failure_register`、`real_task_plan`、`report`、`open_questions`。
- 契約與工單分離但同構：工單是給人與排程用的有界承諾；IntentContract 是可交給 Lean/Rust 判定的子集。
- 每個 `acceptance` 都是可執行命令或明確 manual 補償；每個 `task` 都引用 deliverable／acceptance；每個 `G` 都要有對應測試／證明；每個失敗案例都要有 `controls` 或 `deferred_reason`。
- 263 自己必須先通過新的 Rust 工單驗證器（自舉）：不能只用 Python 或人眼說格式對。

## 5. 263 的自我要求

- 263 的工作單本身就是這個哲學的實例：有六個種子、有失敗清冊、有反縮水鎖、有基線、有獨立驗證、有真實任務資料。
- 角色分離做成結構，不靠提醒：實作工單 263 只到 T1–T11（A1–A14），沒有驗證任務；獨立驗證是另一張工單 264，只由非實作者的設計會話執行（lock 驗證、A15–A18、重跑 A1–A14）。
- 先抄現成、原話不失憶：263 必須先過 `mvp-reuse-matrix.json`（R21）與 `mvp-source-matrix.json`（R22）；來源要指回 1,257 則快照的真實 said，未清償 web 原話如實列帳不冒充。
- 後續每個工單都應沿用同一組欄位與同一個 Rust 驗證器；工單格式的演進走版本化（v1、v2），不靜默改動舊欄位語意。

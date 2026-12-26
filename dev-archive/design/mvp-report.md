# MVP 完成報告（工單 263，T1–T11）

> 實作者會話依 `dev-archive/orders/plan/263-HANDOFF.md` 執行；獨立驗證（A15–A18 的 anti-shrink / failure-matrix 部分）屬工單 264，由設計會話（非 T1–T11 實作者）執行，不在本報告結案範圍內。
> 每條 claim 附 command 與期望 exit 0；原始數字以實測檔（baseline / dogfood data）為準，報告不以自然語言代替證據。

## 重跑方式（總閘門）

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
```

Lean 工具鏈：`dev-archive/design/lean/lean-toolchain` = leanprover/lean4:v4.36.0（`~/.elan/bin/lake`）；Rust 工具鏈：`rust-toolchain.toml` channel 1.100.0。函式庫 API（serde closed schema、sha2、schemars）沿用 repo 既有相依與既有用法（`src/engine/prove.rs`、`src/orderdef.rs` 等既有呼叫點），未引入新依賴（`tests/mvp_reuse.rs` 守門）。

## Acceptance 對帳（claim → command）

| ID | Claim | Command |
|---|---|---|
| A1 | Lean MvpGate 先行：lake build 成功、0 sorry、定理數棘輪（IntentContract 47 + MvpGate 31 = 78）、關鍵定理齊備、移除 plan 守衛的變異使 build 失敗 | `cargo test --locked --test formal_gate` |
| A2 | 型別/schema 基線：封閉型別（deny_unknown_fields）、forbid(unsafe_code)、來源必填且可解析、263 自身通過 strict Rust 驗證器 | `cargo test --locked --test contract_types` |
| A3 | check/runner/verdict 鏡像：262 vectors（15）+ verdict vectors（14）+ 靜態 13 + runtime 10 全保留；證據 hash 重算；timeout 與 background-grandchild 非負載敏感斷言（5s 分離界） | `cargo test --locked --test contract_core` |
| A4 | 引擎掛載：plan 綁 contract digest、prove 跑 runner 產證據入 journal（Quality）、accept/settle/archive 只認 verdict、拒絕零副作用、重開重放一致 | `cargo test --locked --test mvp_engine_gate` |
| A5 | MCP 實際 stdio 入口走完整掛載流程（含 ghost 拒絕、自驗拒絕、settle reject→rework） | `cargo test --locked --test mvp_mcp` |
| A6 | 正確任務（正例）：多 acceptance 契約、hash 重算、replay、reject→重試成功、真 binary MCP usage scenario | `cargo test --locked --test mvp_correct` |
| A7 | 錯誤任務（負例）：契約層全部具名拒因碼、verdict 層竄改/缺失/重複/未知 aid、262 13+10 保留、掛載繞過（ghost/placeholder/hand-in/settle/done）全拒 | `cargo test --locked --test mvp_negative` |
| A8 | 預期效果：ACCEPT 後合法前進且 archive 可重播；拒絕零狀態/零事件副作用；未驗收不得前進；不得自驗、不得以 legacy condition 繞 verdict、不得降基線；關鍵守衛突變必被殺（exit/stdout/run/aid 逐一變異） | `cargo test --locked --test mvp_effect` |
| A9 | 性能閘門：check p99 1.454ms ≤ 5ms、verdict p99 0.367ms ≤ 5ms、runner median 11.179ms ≤ 200ms、完整掛載流程 median 100.0ms ≤ 2000ms、perflong median handinUs 4147 ≤ 50000 / chainPlanMs 294 ≤ 5000 / boardFirstUs 2218 ≤ 50000、bench1000 tier2 median 277.5ms ≤ 1000ms（門檻讀自凍結 263 baselines 未改；量測協定依鎖定環境註記取 median/p99） | `cargo test --locked --test mvp_perf` |
| A10 | 真實任務 5/5 ACCEPT 歸檔、至少 1 張 reject→rework、hash 重算、來源對帳 263 sources | `cargo test --locked --test mvp_dogfood`（資料由 `examples/mvp_dogfood.rs` 經真 MCP 產生，見 `mvp-dogfood-report.md`） |
| A11 | 總閘門：全部 Rust 測試（含既有測試零刪減、Lean build） | `cargo test --locked`（GitHub CI run 51966072550 於 commit `407cd9f` 成功，2026-12-26；見 `.github/workflows/verify.yml` rust job） |
| A12 | Clippy 無警告 | `cargo clippy --locked --all-targets -- -D warnings` |
| A13 | 格式檢查 | `cargo fmt --check` |
| A14 | 最終閘門：棘輪基線單調、凍結鎖逐欄 hash 重算、掛載完整性、無外部 .py 閘門、無 #[ignore]、本報告 claim 結構 | `cargo test --locked --test mvp_final_gate` |

## Requirement / Guarantee 對帳

- R1（既有系統迭代不重寫、262 吸收進主 crate）：`src/contract/` 為 262 種子原檔移植（lib/runner/verdict/order）＋ strict 層；engine/MCP 增量掛載不改既有狀態機。守門：A3/A4/A5。
- R2（架構圖）：`dev-archive/design/MVP-ARCHITECTURE.md`（設計會話既有）與本實作掛載點一致（`gate_mvp_plan` / `gate_mvp_bound`）。
- R3（來源可追溯）：`SourceRef` + resolver（said/cid 對 intent ledger、path 對實檔、url 對 http(s)）；ghost 拒絕見 A7。
- R4（限度內完美）：G 逐條對應定理/測試（下）；TCB/non_goals/known_gaps 明列於本報告末節與 263。
- R5（形式化先行）：T1 先於一切 Rust（Lean MvpGate + formal_gate 變異錨）；Rust mirror 以 vectors 對接。
- R6（型別基線）：`SourceRef`/`Intent`/`Requirement`/`Acceptance`/`Task`/`RawContract`/`CheckedContract`/`OrderSpec`/`ValidatedOrder`/`EvidenceEntry`/`EvidenceBundle`/`VerdictOutcome`/`RejectionCode`/`Baseline`/`Ratchet`/`DogfoodRecord` 全部存在於 `src/contract/` 並經 `contract_types` 使用；封閉 schema、`#![forbid(unsafe_code)]`。
- R7（執行與證據）：runner 在 stage workspace 執行、記錄 run/exit/stdout/sha256/timeout；verdict 恰一份良證據才 ACCEPT（A3/A8）。
- R8（掛載不可繞）：plan check、prove runner+verdict、accept 非自驗且只認 verdict、settle 同閘、archive 需已驗收、journal 可重放（A4/A5）。
- R9（正例）：A6。R10（負例）：A7。R11（效果）：A8。R12（性能）：A9 + `mvp-perf-baseline.json`。R13（真實任務）：A10。
- R14（報告可重跑、cargo test 單一閘門）：本報告 + A11–A14；無外部 .py 閘門。
- R15（反縮水，實作端）：凍結鎖逐欄重算（A14 `frozen_lock_hashes_recompute`）；R/G/A 對帳見本節；突變擊殺見 A8/A1。獨立重跑屬 264。
- R16（失敗清冊回寫，實作端）：`failure-register.json` 64 條中 in-scope 失效由 A7/A8 具名負例覆蓋；partial/deferred 以 263 `known_gaps` KG-01–KG-10 明列，不冒充已修。完整 64 條矩陣對帳屬 264 的 `mvp_failure_matrix`。
- R17（工單哲學型別化）：`validate_order_263_strict` 驗 263 自身（262 seed validator + 未知欄 + placeholder）；缺欄/未知欄拒絕見 A2。
- R18（單一真相）：契約 digest 進 Plan wire→journal→fold；證據進 Quality journal record；reopen/replay 一致（A4）。來源解析真實 corpus/ledger（A2 的 corpus msg_id 錨 + source matrix）。
- R19（禁空洞驗收與舊繞過）：placeholder/manual-only 在 strict check 拒絕；legacy condition 不能替代 verdict（A8 legacy 案例）；contract-bound 段全路徑經同一閘（A4/A7）。
- R20（等價保留與測試的測試）：262 基線（47 定理、15+14 vectors、13+10 scenarios、order validator）全數保留並有計數棘輪（A14）；無 ignore/skip/`|| true` 新增；新模組有 production 呼叫點（engine/mcp/prove）＋測試，非孤兒。
- R21（先抄現成）：`tests/mvp_reuse.rs` 對帳 `mvp-reuse-matrix.json` RE-01–RE-12（共用 evidence schema、既有 journal/fold/auth/mcp、既有 sha2 與依賴集、既有 perflong/bench1000、既有 MCP harness 模式）；REJ-01–REJ-05 未被當閘門。264 擁有的 `mvp_failure_matrix`/`mvp_antishrink` 歸屬見該測試的移交斷言。
- R22（原話不得靜默失憶）：`tests/mvp_source_matrix.rs` 對帳 1,257 則 snapshot、22 條 R 映射皆有真實 said 且存在於 snapshot；未分類 781、vault 缺 736、ghost 1,972 明確列帳並由工單 265 追蹤，本報告不宣稱清償。

Guarantees：G1（契約合法性 ⇔ check，Lean+conformance）、G2（verdict soundness）、G3（掛載不可繞）、G4（拒絕零副作用）、G5（真實使用 5 張+reject→rework）、G6（負例全拒）、G7（效果基線+棘輪）、G8（型別基線）、G9（性能基線）、G10（總閘門 cargo test/clippy/fmt）、G11（反縮水，實作端；獨立驗證在 264）、G12（失敗清冊守門，實作端具名負例；完整矩陣在 264）、G13（工單哲學型別化，263 自驗通過）、G14（單一真相可重建，journal replay）、G15（空洞驗收與舊繞過全拒）、G16（等價保留＋測試的測試）、G17（reuse matrix 實證，RE-* 皆有測試）、G18（source matrix 22 條真實 said、未清償數字明文）。

## 棘輪基線（mvp-baseline.json，凍結於 T11）

- 定理：IntentContract 47 + MvpGate 31 = 78（只升不降）。
- Vectors：intent-contract-v0 15、verdict-v0 14、past-failures 靜態 13 + runtime 10。
- 新增測試檔計數：formal_gate 4、contract_types 6、contract_core 9、mvp_engine_gate 4、mvp_mcp 2、mvp_correct 3、mvp_negative 4、mvp_effect 5、mvp_perf 4、mvp_dogfood 2、mvp_reuse 4、mvp_source_matrix 3、mvp_final_gate 3；tests/*.rs 共 28 檔（263 新增 13 檔、既有 14 檔全保留，另含 265 的 corpus_clearance.rs；棘輪下限 _test_files_min=27 不變）。
- 性能基線：`dev-archive/design/mvp-perf-baseline.json`（實測值見 A9；之後只許持平或變好）。

## 執行中發現與處置（誠實紀錄）

1. **263 鎖定內容於執行中被設計會話更新**：R21/R22、G17/G18、sources 擴增、failure-register 64 條、reuse/source 矩陣與新鎖檔在 T10 期間入庫（鎖定欄位 hash 與新鎖一致，逐欄驗證見 A14）。本實作依新鎖補上 `mvp_reuse` / `mvp_source_matrix` 測試與對帳，未刪改任何鎖定欄位（僅更新 `tasks[].status`）。
2. **鎖 overall hash 演算法未見於 repo 文件**：逐欄 hash 演算法已由 A14 重算驗證（canonical JSON：sorted keys、compact、UTF-8）；`overall_sha256` 聚合方式在 repo 內無定義，故 A14 只驗其存在與長度，不臆測重算。建議 264 補定義或改以逐欄為準。
3. **perflong 單次 fsync 樣本尖峰**：同機連測 handinUs 4ms–97ms、chainPlanMs 曾單次 27266ms，單樣本判定必 flake。依鎖定基線環境註記「取中位數或 p99」，A9 改以 5 次 median 判定，門檻數值未動。
4. **背景 prove 的拒絕不可見**：`work_prove` 僅回「背景開始」，MVP REJECT 須由狀態推斷（見 dogfood 報告摩擦 2）。同步路徑（`work_settle`/`prove_and_done`）可直接取得拒因。
5. **A3 的 background-grandchild 斷言**：改以 5 秒 grandchild + <4 秒返回的確定性分離，取代 262 的 1.5 秒負載敏感斷言。
6. **事後查核（2026-12-26 晚）**：snapshot 凍結於 14:21:31Z，其後 DB 新增 8 則 root user 原話（含本次會話的 CI/卡頓指示），尚未進 snapshot/source-matrix，待 265 下一輪清償更新；said-vault（521 則世代）落後於 snapshot（1,257 則），vault 需重生，不以舊 vault 數字宣稱現況。dog5 的 marker 檔 acceptance 含 driver 建立的 `ready-marker.txt` 存在性，實質驗收為其後的 `cargo test --test mvp_correct`，此為已知弱點（文件存在性本身不單獨構成驗收）。

## TCB 與不做（不宣稱）

- TCB：host runner 誠實執行且 stdout 未被自洽偽造（無 sandbox/eBPF/microVM）；SHA-256 無碰撞；Lean kernel/toolchain、rustc、OS/Nix；意圖語意正確性由使用者確認；牆鐘/跨機安全不在本單。
- 不做（non_goals）：microVM/eBPF/Reel、oikos/utree、多機/網路/UI/ADE、調度最佳化/embedding、形式化全覆蓋、markdown 或外部 .py 當閘門。
- Known gaps：KG-01–KG-10（舊 intent 資料清理、plugin 安全、舊 orderdef/waiver 重構、舊 Quint/Verus/Kani/ITF、儲存耐久與多機安全、舊效能熱點、260 裁決、257 plugin worktree 相對路徑、TCB、258/259 stale）——partial/deferred 明列，不冒充已修；原話未清償數字（未分類 781 / vault 缺 736 / ghost 1,972）由工單 265 追蹤。

## 交付物對照

D-lean / D-formal（T1）、D-contract / D-test-types（T2）、D-test-core（T3）、D-mount / D-test-engine（T4）、D-mcp / D-test-mcp（T5）、D-test-correct（T6）、D-test-negative（T7）、D-test-effect（T8）、D-perf / D-perf-base（T9）、D-test-dogfood / D-dogfood-data / D-dogfood-report（T10）、D-baseline / D-test-final / D-report（T11）；另因 G17/G18 新增 `tests/mvp_reuse.rs` 與 `tests/mvp_source_matrix.rs`。變更以 jj 快照推 `verify/mvp-263` 分支至 GitHub，由 CI（`.github/workflows/verify.yml` rust job：cargo test + clippy，含 Lean toolchain 安装）執行重型驗證；本地只跑過 fmt 與 clippy（A12/A13），A11 全量以 CI 結果為準。

## 下一步

實作者到此停止，回報 A1–A14 原始結果交由使用者帶回設計會話，執行工單 264 獨立驗證（非實作者重跑 A1–A14、撰寫 A15 anti-shrink 與 A16 failure-matrix，並重跑 A17 reuse 與 A18 source-matrix）。

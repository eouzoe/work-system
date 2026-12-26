# MVP Dogfood 真實任務效果確認報告（工單 263 / T10）

> 資料：`dev-archive/design/mvp-dogfood-data.jsonl`（5 筆，SHA-256 `8deb2722d601147924fb2d4b5cc49e80ee98ff390ac4562f580d862551331db8`）
> 驅動：`examples/mvp_dogfood.rs`（真實 binary `target/debug/work-system-rust` 的 MCP stdio 路徑；獨立 dogfood engine 在 `/tmp/opencode/mvp-dogfood-263-r2/.work-system-rust`，絕對 `WS_ENGINE_DIR`；每 task 以絕對路徑 `work_take.workspace` 指向本 repo，runner 即在此執行）
> 驗證：`cargo test --locked --test mvp_dogfood`
> 重跑驅動：`cargo build --locked && cargo run --locked --example mvp_dogfood -- /tmp/opencode/mvp-dogfood-263-r3`（新 engine 目錄；舊目錄的段已歸檔不可重 plan）

## Claim → Evidence

| # | Claim | Evidence（原始） | 重跑 |
|---|---|---|---|
| 1 | 5/5 真實任務經掛載路徑 ACCEPT 並歸檔 | data.jsonl：`dog1-formal-gate`（formal，digest `f053e441…`）、`dog2-contract-core`（core）、`dog3-contract-types`（types）、`dog4-engine-gate`（engine）、`dog5-reject-rework`（correct）；每筆 `verdicts` 含最終 `accept`，`exit_code=0`；驅動端逐 task 斷言狀態 `archived` | `cargo test --locked --test mvp_dogfood`（schema/hash/來源對帳） |
| 2 | 至少 1 張真實 reject→rework | `dog5-reject-rework`：`attempts=2`，`verdicts=["reject","accept"]`，`rejection_codes=["UNKNOWN_REF"]`；friction 原文：`first settle rejected as designed: MVP verdict REJECT：UNKNOWN_REF a1: exit_code 1`（首批 acceptance `test -f ready-marker.txt && cargo test --locked --test mvp_correct` 因 marker 不存在 exit 1，被 verdict 拒絕且段停在 `taken`；建立 marker 後同路徑 `work_settle` 成功） | 同上 driver 重跑 |
| 3 | 證據不可自述：每筆 acceptance_runs 是 runner 實跑輸出且 hash 可重算 | 每筆 `acceptance_runs[].stdout_sha256` 由 `mvp_dogfood` 測試逐條以 SHA-256 重算比對；`run` 為契約原字串，`duration_ms` 為 runner 量測（dog1 8303ms≫其餘，因含 Lean lake build） | `cargo test --locked --test mvp_dogfood` |
| 4 | 來源可追溯、無 ghost | 每筆 `sources` 皆為工單 263 `sources` 清單內的 said sid8（dog1 `43b6af1f`、dog2 `f5b33b99`、dog3 `4531cac7`、dog4 `30985328`、dog5 `6d1fef3f`），且在 dogfood engine 內先經 `work_intent_classify` 分類才可 plan（resolver 對帳在測試內） | 同上 |
| 5 | 契約摘要與引擎綁定一致 | 每筆 `contract_digest` 與驅動端以 `contract_digest()` 重算之值相等（驅動內斷言），且與 checkpoint/journal 內 `mvp_digest` 相等（驅動由引擎目錄讀回證據時斷言） | driver 內建斷言 |
| 6 | 開銷在基線內 | wall_time：dog1 8769ms（含 formal_gate 的 lake build）、dog2 1549ms、dog3 417ms、dog4 626ms、dog5 749ms；acceptance 本體 `duration_ms` 合計見 data.jsonl。性能總閘見 `mvp-perf-baseline.json` / `cargo test --locked --test mvp_perf` | `cargo test --locked --test mvp_perf` |

## 摩擦清單（回寫）

1. **巢狀 cargo test 內容**：acceptance 直接跑 `cargo test --locked --test <gate>`，與外層 build 共用同一 `target/`；目前無鎖衝突（外層 cargo 在執行 example 前已釋放鎖），但並行跑多個 dogfood driver 會互搶 target lock。回寫：下一版 dogfood 若並行，acceptance 應使用隔離 `CARGO_TARGET_DIR`。
2. **背景 prove 的拒絕不可見性**：`work_prove` 是背景模式；MVP REJECT 發生在 ProofDone 處理（`prove_error`），MCP 呼叫端只看到「證明已在背景開始」，須靠狀態未進 `handed_in` 推斷。本次 dog5 改走同步 `work_settle` 才直接取得拒因。回寫：`work_prove` 回傳應帶可查詢的 prove 結果/拒因（下一版閘門候選，登記於 `mvp-report.md` 遺留）。
3. **MCP 呼叫次數含輪詢**：dog1 `mcp_call_count=50` 大部分是 driver 每 200ms 輪詢 `work_status` 等待背景 prove；不是引擎固定成本。回寫：觀察型輪詢應改等待通知或拉長間隔（下一版）。
4. **dog5 的 marker 檔**：rework 以建立/刪除 repo 根的 `ready-marker.txt` 完成，驅動結束已刪除（驗證：repo 根無此檔）。若驅動中途被殺會殘留，屬一次性 dogfood 摩擦，已記錄於此。

## 效果結論（只依上表證據）

- 掛載路徑（plan→offer→take→prove/settle→verdict→accept→archive）在真實 repo 任務上 5/5 走通，含 1 次真實拒絕→修正→通過；0 false accept（拒絕案例確實被拒且狀態零推進）。
- 本報告不宣稱路徑外之保證（host runner 誠實、SHA-256、Lean/rustc/OS 為 TCB，見 263 `tcb`）。

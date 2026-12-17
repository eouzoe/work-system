# work-system pi adapter

pi（free-pi CLI）的 host 相容層；業務邏輯留在 work-system 引擎與 MCP server，本目錄只做 pi 端事件與資源接線，不改內核、形式化驗證或 Rust 原始碼。

## 功能

- 註冊 `work-system` MCP server（stdio，deferred，逾時 180 秒），板面由 `work-system-rust` 持有唯一寫鎖。伺服器只在找得到執行檔時註冊，避免在無關專案啟動雜散引擎。
- 註冊 `work_said` 工具：由目前 pi 會話讀出使用者原話，回傳 work-system 的 said id（`sha256(pi message entry id) 前 8 碼`），與 opencode 直查 `opencode.db` 的跨界鍵一致。
- `context`：每次呼叫模型前檢查目前分支的最新原話；said id 或會話變了才以隱藏訊息附進 context（同一輪不重複注入），供 `work_plan`、`work_intent_classify` 直接引用。pi 的 `before_agent_start` 早於使用者訊息落地，當下取不到本輪 message id，所以不掛該事件。
- `session_start`：若在 work-system 專案目錄卻找不到執行檔，發出一次警告。

## 執行檔與板面解析

1. `WORK_SYSTEM_BIN`：明確指定執行檔。
2. `<cwd>/target/debug/work-system-rust`、`<cwd>/target/release/work-system-rust`。
3. `PATH` 上的 `work-system-rust`。

板面目錄：`WS_ENGINE_DIR`（相對 cwd 解析），否則 `<cwd>/.work-system-rust`。

## 安裝

在專案 `.pi/settings.json` 的 `extensions` 加入本目錄；settings 內的資源路徑是相對 `.pi` 目錄解析（不是 cwd），所以從專案根目錄指向本目錄要寫 `../adapters/pi`，或直接使用絕對路徑，例如：

```json
{
  "extensions": ["../adapters/pi"]
}
```

或將本目錄連結到 `.pi/extensions/work-system`（本專案已建立 `../../adapters/pi` 連結）。pi 以 jiti 直接載入 TypeScript，不需要建置。

**free-pi CLI 注意事項**：0.6.36 的 `DefaultModelStorage` 只保留硬編碼的全域設定，沒有讀取 `.pi/settings.json` 或 `~/.free-pi/agent/settings.json`，所以 `extensions` 設定在 free-pi 不會生效；free-pi 仍會自動發現 `.pi/extensions/` 下的擴展目錄（含 symlink）。因此 free-pi 專案應使用 `.pi/extensions/work-system` 連結，而不是只寫 `.pi/settings.json`。

不要在全域安裝，避免其他專案啟動雜散引擎；若一定要全域安裝，adapter 只會在該專案找得到執行檔時才註冊 MCP server。

不使用擴展時，等價的專案 `.pi/mcp.json` 片段：

```json
{
  "mcpServers": {
    "work-system": {
      "command": "target/debug/work-system-rust",
      "args": [],
      "env": { "WS_ENGINE_DIR": ".work-system-rust" },
      "cwd": ".",
      "exposure": "deferred",
      "timeout": 180,
      "description": "work-system 板面：工單、階段、意圖、證明與結算"
    }
  }
}
```

## 測試

```bash
bun test adapters/pi
```

測試分四層：

| 檔案 | 層級 | 內容 |
|---|---|---|
| `said.test.ts` | 純函數 | said id 雜湊、session 標籤、文字區塊解析、過濾／去重／排序、JSONL 容錯 |
| `index.test.ts` | 模組單元 | 執行檔解析優先序、MCP 設定形狀、分支優先的 said 收集與檔案退回、`work_said` 截斷與 limit、`context` 單次注入、`session_start` 警告 |
| `host-contract.test.ts` | pi 宿主契約 | 用真實 pi 的 `SettingsManager`／`DefaultResourceLoader` 驗證 `.pi/settings.json` 的 `../adapters/pi` 可載入、`validateMcpServerConfig` 接受設定；找不到 pi 套件時自動跳過 |
| `mcp-integration.test.ts` | 真實引擎 | 用 adapter 產生的設定啟動 `work-system-rust`，驗證初始化、tools/list、`work_init` 與 `WS_PROJECTS_FILE` 隔離登記、新板面引擎開啟與 `observe`；找不到執行檔或 jj/git 時自動跳過 |

執行檔尋找順序：`WORK_SYSTEM_BIN`、`target/debug/work-system-rust`、`target/release/work-system-rust`。宿主套件可用 `PI_CODING_AGENT_ROOT` 指定；否則由 PATH 上的 `free-pi-cli` 推導。

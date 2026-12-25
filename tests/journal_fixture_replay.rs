use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand};
use std::sync::atomic::{AtomicU64, Ordering};

use work_system_rust::engine::Engine;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn fixture_dir(name: &str, journal: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "ws-journal-fixture-{name}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("journal.log"), journal).unwrap();
    dir
}

fn flip_hash_char(line: &str) -> String {
    let anchor = "\"hash\":\"";
    let start = line.find(anchor).expect("hash field") + anchor.len();
    let mut bytes = line.as_bytes().to_vec();
    bytes[start] = if bytes[start] == b'a' { b'b' } else { b'a' };
    String::from_utf8(bytes).unwrap()
}

// ---- 語料矩陣：每份 fixture 在「直接 replay」與「migrate 後 replay」兩路徑各斷言一格 ----
// dec13 v2（三型行齊全：intent/command/credential）

#[test]
fn journal_fixture_dec13_v2_replays_and_migrates() {
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let dir = fixture_dir("dec13", journal);
    let mut engine =
        Engine::open_no_sync(&dir, 1_000_000_000).expect("dec13 v2 journal must replay");
    let board = engine.board("141");
    let tech = board.get("tech").expect("141/tech on board");
    assert_ne!(tech.state.as_str(), "taken");
    drop(engine); // 不經 close/checkpoint：journal.log 保持原文供 migrate 路徑
    // migrate 後：備份逐字等於原 fixture，重開全鏈通過。
    let n = Engine::migrate_journal(&dir).expect("dec13 migrate must succeed");
    assert_eq!(n, 13);
    let bak = std::fs::read(dir.join("journal.log.v2.bak")).expect("backup written");
    assert_eq!(
        bak,
        journal.as_bytes(),
        "backup must be byte-identical to the fixture"
    );
    let migrated = std::fs::read_to_string(dir.join("journal.log")).unwrap();
    assert!(
        migrated.lines().all(|l| l.contains("\"v\":3")),
        "all migrated lines are v3"
    );
    let mut reopened =
        Engine::open_no_sync(&dir, 1_000_000_000).expect("migrated journal must replay");
    assert!(reopened.board("141").contains_key("tech"));
    let _ = reopened.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journal_fixture_tampered_credential_rejected_both_paths() {
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let tampered = journal.replacen(
        "eb68e943b67ddf0f6762667628e8dd71",
        "eb68e943b67ddf0f6762667628e8dd72",
        1,
    );
    assert_ne!(tampered, journal);
    let dir = fixture_dir("tampered", &tampered);
    let err = match Engine::open_no_sync(&dir, 1_000_000_000) {
        Ok(_) => panic!("tampered credential payload must break the chain"),
        Err(e) => e,
    };
    let msg = err.to_string();
    assert!(msg.contains("seq 11"), "breakpoint named: {msg}");
    assert!(
        msg.contains("journal-migrate"),
        "old-shape guidance attached: {msg}"
    );
    let merr = Engine::migrate_journal(&dir).expect_err("tampered journal must not migrate");
    assert!(
        merr.to_string().contains("seq 11"),
        "migrate breakpoint named: {merr}"
    );
    assert!(
        !dir.join("journal.log.v2.bak").exists(),
        "failed validation writes no backup"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("journal.log")).unwrap(),
        tampered,
        "original untouched on failure"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journal_fixture_v1_credential_replays_and_migrates() {
    let journal = include_str!("fixtures/journal/v1-credential.log");
    let dir = fixture_dir("v1", journal);
    let engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("v1 credential line must replay");
    drop(engine);
    let n = Engine::migrate_journal(&dir).expect("v1 migrate must succeed");
    assert_eq!(n, 1);
    let bak = std::fs::read(dir.join("journal.log.v2.bak")).expect("backup written");
    assert_eq!(
        bak,
        journal.as_bytes(),
        "backup must be byte-identical to the fixture"
    );
    let mut reopened =
        Engine::open_no_sync(&dir, 1_000_000_000).expect("migrated v1 journal must replay");
    let _ = reopened.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journal_fixture_v3_epoch1_ring_rejected_then_migrated() {
    // epoch=1 行在 engine epoch=0 的金鑰環外：直接 replay 拒絕；migrate 以目錄 secret
    // 驗 raw 雜湊後重寫 epoch=0 的 v3 鏈，再 replay 成功。
    let journal = include_str!("fixtures/journal/v3-epoch1-plan.log");
    let dir = fixture_dir("v3e1", journal);
    std::fs::write(dir.join("secret"), format!("{}\n", "07".repeat(32))).unwrap();
    let err = match Engine::open_no_sync(&dir, 1_000_000_000) {
        Ok(_) => panic!("epoch outside ring must refuse"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("epoch"),
        "epoch refusal named: {err}"
    );
    let n = Engine::migrate_journal(&dir).expect("epoch1 migrate must succeed");
    assert_eq!(n, 2);
    let bak = std::fs::read(dir.join("journal.log.v2.bak")).expect("backup written");
    assert_eq!(
        bak,
        journal.as_bytes(),
        "backup must be byte-identical to the fixture"
    );
    let mut reopened =
        Engine::open_no_sync(&dir, 1_000_000_000).expect("migrated v3 journal must replay");
    let board = reopened.board("900");
    assert!(
        board.contains_key("s1") && board.contains_key("s2"),
        "both planned stages on board"
    );
    let _ = reopened.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journal_fixture_checkpoint_skip_tolerates_tampered_prefix_but_migrate_refuses() {
    // checkpoint 已涵蓋的前段行在 replay 時跳段（不驗雜湊）；migrate 仍全鏈驗證並 fail-closed。
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let dir = fixture_dir("cpskip", journal);
    {
        let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("seed engine opens");
        engine.close().expect("seed checkpoint written");
    }
    assert!(dir.join("checkpoint.json").is_file());
    let mut lines: Vec<String> = journal.lines().map(str::to_string).collect();
    lines[2] = flip_hash_char(&lines[2]);
    let tampered = lines.join("\n") + "\n";
    std::fs::write(dir.join("journal.log"), &tampered).unwrap();
    let mut reopened = Engine::open_no_sync(&dir, 1_000_000_000)
        .expect("checkpoint-skipped prefix is not re-verified");
    assert!(
        reopened.board("141").contains_key("tech"),
        "state rides the checkpoint"
    );
    drop(reopened);
    let merr = Engine::migrate_journal(&dir).expect_err("migrate validates the whole chain");
    assert!(
        merr.to_string().contains("seq 3"),
        "migrate breakpoint named: {merr}"
    );
    assert!(!dir.join("journal.log.v2.bak").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- 啟動隔離：cwd 板面 replay 失敗時 server degraded 繼續服務 ----

fn binary_path() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_work-system-rust") {
        return PathBuf::from(p);
    }
    if let Ok(p) = std::env::var("WS_PRODUCT_BINARY") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().expect("current exe");
    for anc in exe.ancestors() {
        let cand = anc.join("work-system-rust");
        if cand.is_file() {
            return cand;
        }
    }
    let manifest_cand = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/work-system-rust");
    assert!(
        manifest_cand.is_file(),
        "product binary not found at {manifest_cand:?}"
    );
    manifest_cand
}

struct McpChild {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpChild {
    fn rpc(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.next_id += 1;
        let id = self.next_id;
        writeln!(
            self.stdin,
            "{}",
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .expect("write rpc");
        self.stdin.flush().expect("flush rpc");
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).expect("read rpc response");
            assert!(read > 0, "server closed stdout waiting for id {id}");
            let value: serde_json::Value =
                serde_json::from_str(line.trim()).expect("response is json");
            if value.get("id").and_then(|v| v.as_i64()) == Some(id) {
                return value;
            }
        }
    }

    fn call_text(&mut self, name: &str, arguments: serde_json::Value) -> String {
        let response = self.rpc(
            "tools/call",
            serde_json::json!({"name": name, "arguments": arguments}),
        );
        let result = response
            .get("result")
            .unwrap_or_else(|| panic!("{name} answered: {response}"));
        result["content"][0]["text"]
            .as_str()
            .expect("text content")
            .to_string()
    }
}

#[test]
fn journal_fixture_broken_board_startup_degrades_but_init_works() {
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let tampered = journal.replacen(
        "eb68e943b67ddf0f6762667628e8dd71",
        "eb68e943b67ddf0f6762667628e8dd72",
        1,
    );
    let broken_dir = fixture_dir("broken-board", &tampered);
    let fresh_root = fixture_dir("fresh-root", "");
    let cwd = fixture_dir("cwd", "");
    let projects_file = fixture_dir("broken-board-projects", "").join("projects.json");
    let mut child = ProcessCommand::new(binary_path())
        .current_dir(&cwd)
        .env("WS_ENGINE_DIR", &broken_dir)
        .env("WS_PROJECTS_FILE", &projects_file)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn product binary");
    let mut mcp = McpChild {
        stdin: child.stdin.take().expect("stdin"),
        stdout: BufReader::new(child.stdout.take().expect("stdout")),
        next_id: 0,
        child,
    };
    let init = mcp.rpc(
        "initialize",
        serde_json::json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "fixture-test", "version": "0"}}),
    );
    assert!(
        init.get("result").is_some(),
        "degraded server still initializes: {init}"
    );
    writeln!(
        mcp.stdin,
        "{}",
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})
    )
    .expect("initialized notify");
    mcp.stdin.flush().expect("flush notify");
    // 顯式 root 的工具正常可用。
    let inited = mcp.call_text("work_init", serde_json::json!({"root": fresh_root.display().to_string(), "name": "fresh", "lines": ["一則原話"]}));
    assert!(
        inited.contains("initialized"),
        "work_init on explicit root works while degraded: {inited}"
    );
    let doctor = mcp.call_text(
        "work_doctor",
        serde_json::json!({"root": fresh_root.display().to_string()}),
    );
    assert!(!doctor.is_empty(), "work_doctor answers while degraded");
    // 板面綁定工具回明示錯誤而非斷線。
    let status = mcp.call_text("work_status", serde_json::json!({"order": "141"}));
    assert!(
        status.contains("板面啟動失敗"),
        "board tool names the startup failure: {status}"
    );
    // 進程仍活著：再呼一次 doctor。
    let again = mcp.call_text(
        "work_doctor",
        serde_json::json!({"root": fresh_root.display().to_string()}),
    );
    assert!(
        !again.is_empty(),
        "server still alive after board-tool refusal"
    );
    let _ = mcp.child.kill();
    let _ = mcp.child.wait();
    let _ = std::fs::remove_dir_all(&broken_dir);
    let _ = std::fs::remove_dir_all(&fresh_root);
    let _ = std::fs::remove_dir_all(&cwd);
    if let Some(parent) = projects_file.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}

#[test]
fn ready_lines_cli_readonly_prints_ready_without_secret() {
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let dir = fixture_dir("ready-lines", journal);
    let output = ProcessCommand::new(binary_path())
        .args(["ready-lines", dir.to_str().expect("utf8 dir")])
        .output()
        .expect("run ready-lines");
    assert!(
        output.status.success(),
        "ready-lines exit ok: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        stdout.contains("141:tech ready"),
        "ready segment printed: {stdout}"
    );
    assert!(
        stdout.contains("priority=P1"),
        "effective priority printed: {stdout}"
    );
    assert!(
        !dir.join("secret").exists(),
        "ready-lines creates no secret"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

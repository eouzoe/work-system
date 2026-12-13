//! MCP surface behavior through the real binary over stdio:
//! handshake, tool listing with the new intent/plan tools,
//! boundary errors that must not kill the server, and a full
//! self-hosted lifecycle (classify -> plan -> offer -> take ->
//! prove -> accept -> archive) driven only by tool calls.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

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
    assert!(manifest_cand.is_file(), "product binary not found at {manifest_cand:?}");
    manifest_cand
}

fn tempdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ws-mcp-test-{}-{}-{}", std::process::id(), tag, n));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Mcp {
    fn spawn(engine_dir: &Path, cwd: &Path) -> Self {
        let mut child = ProcessCommand::new(binary_path())
            .current_dir(cwd)
            .env("WS_ENGINE_DIR", engine_dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn product binary");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut mcp = Mcp { child, stdin, stdout, next_id: 0 };
        let init = mcp.rpc(
            "initialize",
            serde_json::json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "behavior-test", "version": "0"}
            }),
        );
        assert!(init.get("result").is_some(), "initialize answered: {init}");
        mcp.notify("notifications/initialized", serde_json::json!({}));
        mcp
    }

    fn send_line(&mut self, value: serde_json::Value) {
        writeln!(self.stdin, "{value}").expect("write rpc line");
        self.stdin.flush().expect("flush rpc line");
    }

    fn notify(&mut self, method: &str, params: serde_json::Value) {
        self.send_line(serde_json::json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn rpc(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send_line(serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).expect("read rpc response");
            assert!(read > 0, "server closed stdout waiting for id {id}");
            let value: serde_json::Value = serde_json::from_str(line.trim()).expect("response is json");
            if value.get("id").and_then(|v| v.as_i64()) == Some(id) {
                return value;
            }
        }
    }

    fn call(&mut self, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        self.rpc("tools/call", serde_json::json!({"name": name, "arguments": arguments}))
    }

    fn call_text(&mut self, name: &str, arguments: serde_json::Value) -> String {
        let response = self.call(name, arguments);
        let result = response.get("result").unwrap_or_else(|| panic!("{name} answered: {response}"));
        assert_ne!(result.get("isError"), Some(&serde_json::Value::Bool(true)), "{name} isError: {response}");
        result["content"][0]["text"].as_str().expect("text content").to_string()
    }

    fn shutdown(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn mcp_stdio_full_self_hosted_lifecycle() {
    let base = tempdir("e2e");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("elsewhere");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);

    let listed = mcp.rpc("tools/list", serde_json::json!({}));
    let tools: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in ["work_intent_classify", "work_intent_status", "work_plan", "work_offer", "work_take", "work_prove", "work_accept", "work_archive", "work_status"] {
        assert!(tools.contains(&expected), "tool {expected} listed in {tools:?}");
    }

    // Boundary: unknown tool and missing fields are answered, server stays alive.
    let unknown = mcp.call("work_no_such_tool", serde_json::json!({}));
    assert!(
        unknown.get("error").is_some() || unknown["result"]["isError"] == serde_json::Value::Bool(true),
        "unknown tool is an error, not a crash: {unknown}"
    );
    let missing = mcp.call("work_plan", serde_json::json!({"order": "boot-1"}));
    assert!(
        missing.get("error").is_some() || missing["result"]["isError"] == serde_json::Value::Bool(true),
        "missing fields are an error, not a crash: {missing}"
    );

    // Boundary: a 1MB outcome field must get an answer, not a dead server.
    let huge = "x".repeat(1_000_000);
    let huge_response = mcp.call(
        "work_plan",
        serde_json::json!({
            "order": "boot-1", "stage": "huge", "line": "feature", "run": "true",
            "outcome": huge, "needs": [], "said": [], "conditions": [],
            "deliverables": [], "changeDefs": []
        }),
    );
    assert!(
        huge_response.get("result").is_some() || huge_response.get("error").is_some(),
        "oversized call answered: {huge_response:?}"
    );
    let still_alive = mcp.rpc("tools/list", serde_json::json!({}));
    assert!(still_alive.get("result").is_some(), "server alive after oversized call");

    // Intent side first: classify the said this order answers.
    let classified = mcp.call_text(
        "work_intent_classify",
        serde_json::json!({
            "said": "bbbb0002",
            "reading": "自舉一張真單",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "boot-req"}]}
        }),
    );
    assert_eq!(classified, "ok");

    let planned = mcp.call_text(
        "work_plan",
        serde_json::json!({
            "order": "boot-1",
            "stage": "impl",
            "line": "feature",
            "run": "true",
            "outcome": "deliver",
            "needs": [],
            "said": ["bbbb0002"],
            "conditions": [{"id": "c-test", "kind": "example", "run": "echo hello-from-proof && true"}],
            "deliverables": [{"path": "src/lib.rs", "conditions": ["c-test"]}],
            "changeDefs": [{"title": "落碼", "conditions": ["c-test"]}]
        }),
    );
    assert_eq!(planned, "ok", "plan through MCP gate");

    assert_eq!(mcp.call_text("work_offer", serde_json::json!({"order": "boot-1", "stage": "impl", "session": "worker-1"})), "ok");
    let taken = mcp.call_text("work_take", serde_json::json!({"order": "boot-1", "stage": "impl", "session": "worker-1"}));
    assert!(taken.starts_with("taken"), "take mints capability: {taken}");
    let proving = mcp.call_text("work_prove", serde_json::json!({"order": "boot-1", "stage": "impl"}));
    assert!(proving.contains("背景"), "prove starts in background: {proving}");

    let mut status = String::new();
    for _ in 0..100 {
        status = mcp.call_text("work_status", serde_json::json!({"order": "boot-1"}));
        if status.contains("handed_in") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(status.contains("handed_in"), "background prove handed in: {status}");

    let self_accept = mcp.call_text("work_accept", serde_json::json!({"order": "boot-1", "stage": "impl", "session": "worker-1"}));
    assert!(self_accept.contains("不能自己驗收"), "self-accept refused through MCP: {self_accept}");
    assert_eq!(mcp.call_text("work_accept", serde_json::json!({"order": "boot-1", "stage": "impl", "session": "verifier-1"})), "ok");
    assert_eq!(mcp.call_text("work_archive", serde_json::json!({"order": "boot-1", "stage": "impl", "session": "verifier-1"})), "ok");
    let status = mcp.call_text("work_status", serde_json::json!({"order": "boot-1"}));
    assert!(status.contains("archived"), "archived through MCP: {status}");

    let intent = mcp.call_text("work_intent_status", serde_json::json!({"spoken": ["bbbb0002"]}));
    assert!(intent.contains("classified=1"), "intent side visible through MCP: {intent}");
    assert!(intent.contains("nodes=1"), "intent nodes visible: {intent}");

    // Restart the binary on the same engine dir: self-bootstrap recovery.
    mcp.shutdown();
    let mut mcp2 = Mcp::spawn(&engine_dir, &work_cwd);
    let status = mcp2.call_text("work_status", serde_json::json!({"order": "boot-1"}));
    assert!(status.contains("archived"), "board recovered by fresh process: {status}");
    let intent = mcp2.call_text("work_intent_status", serde_json::json!({"spoken": []}));
    assert!(intent.contains("classified=1"), "intent recovered by fresh process: {intent}");
    mcp2.shutdown();
}

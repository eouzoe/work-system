//! A5 MCP surface (order 263, T5): real stdio path through
//! work_plan (with mvpContract) -> offer -> take -> prove -> accept ->
//! archive, plus a synchronous reject->rework through work_settle.

use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

fn binary_path() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_work-system-rust") {
        return PathBuf::from(p);
    }
    let cand = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/work-system-rust");
    assert!(cand.is_file(), "product binary not found at {cand:?}");
    cand
}

fn tempdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mvp-mcp-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Mcp {
    fn spawn(engine_dir: &Path, cwd: &Path, projects_file: &Path) -> Self {
        let mut child = ProcessCommand::new(binary_path())
            .current_dir(cwd)
            .env("WS_ENGINE_DIR", engine_dir)
            .env("WS_PROJECTS_FILE", projects_file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn product binary");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp {
            child,
            stdin,
            stdout,
            next_id: 0,
        };
        let init = mcp.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "mvp-mcp-test", "version": "0"}
            }),
        );
        assert!(init.get("result").is_some(), "initialize answered: {init}");
        mcp.notify("notifications/initialized", json!({}));
        mcp
    }

    fn send_line(&mut self, value: serde_json::Value) {
        writeln!(self.stdin, "{value}").expect("write rpc line");
        self.stdin.flush().expect("flush rpc line");
    }

    fn notify(&mut self, method: &str, params: serde_json::Value) {
        self.send_line(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn rpc(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send_line(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).expect("read rpc response");
            assert!(read > 0, "server closed stdout waiting for id {id}");
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line.trim())
                && value.get("id").and_then(|v| v.as_i64()) == Some(id)
            {
                return value;
            }
        }
    }

    fn call_text(&mut self, name: &str, arguments: serde_json::Value) -> String {
        let response = self.rpc("tools/call", json!({"name": name, "arguments": arguments}));
        let result = response
            .get("result")
            .unwrap_or_else(|| panic!("{name} answered: {response}"));
        assert_ne!(
            result.get("isError"),
            Some(&serde_json::Value::Bool(true)),
            "{name} isError: {response}"
        );
        result["content"][0]["text"]
            .as_str()
            .expect("text content")
            .to_string()
    }

    fn status(&mut self, order: &str) -> String {
        self.call_text("work_status", json!({"order": order}))
    }

    fn wait_state(&mut self, order: &str, stage: &str, expected: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let status = self.status(order);
            if stage_state(&status, stage).as_deref() == Some(expected) {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting {order}:{stage}={expected}; last: {status}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn stage_state(text: &str, stage: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        if parts.next() == Some(stage) {
            parts.next().map(str::to_string)
        } else {
            None
        }
    })
}

fn mvp_contract(said: &str, run: &str) -> serde_json::Value {
    json!({
        "sources": [{"kind": "said", "ref": said}],
        "intentStatement": "MVP MCP mount",
        "confirmed": true,
        "ambiguities": [],
        "requirements": [{
            "id": "r1",
            "statement": "mounted flow works",
            "sourceRefs": [{"kind": "said", "ref": said}],
            "acceptanceIds": ["a1"]
        }],
        "acceptances": [{
            "id": "a1",
            "kind": {"kind": "command", "run": run},
            "desc": "contract acceptance"
        }],
        "tasks": [{
            "id": "t1",
            "requirementIds": ["r1"],
            "acceptanceIds": ["a1"],
            "deps": []
        }]
    })
}

fn plan_args(
    order: &str,
    stage: &str,
    said: &str,
    contract: serde_json::Value,
) -> serde_json::Value {
    json!({
        "order": order,
        "stage": stage,
        "line": "feature",
        "run": "printf done",
        "outcome": "deliver out.txt",
        "needs": [],
        "said": [said],
        "conditions": [{"id": "c1", "kind": "example", "run": "printf done"}],
        "deliverables": [{"path": "out.txt", "conditions": ["c1"]}],
        "changeDefs": [{"title": "deliver", "conditions": ["c1"]}],
        "mvpContract": contract
    })
}

fn classify(mcp: &mut Mcp, said: &str, node: &str) {
    let r = mcp.call_text(
        "work_intent_classify",
        json!({
            "said": said,
            "reading": "MVP MCP mount",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": node}]}
        }),
    );
    assert_eq!(r, "ok", "classify {said}: {r}");
}

#[test]
fn mcp_mounted_flow_plan_prove_accept_archive() {
    let base = tempdir("happy");
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let engine_dir = base.join(".work-system-rust");
    let projects = base.join("projects.json");
    let mut mcp = Mcp::spawn(&engine_dir, &ws, &projects);
    let said = "cccc2631";
    classify(&mut mcp, said, "mvp-mcp-req");

    // Ghost-source plan refuses and builds nothing.
    let ghost = mvp_contract(
        "dddd9999",
        "printf mvp-ok > out.txt && grep -q mvp-ok out.txt",
    );
    let refused = mcp.call_text("work_plan", plan_args("mvp1", "ghost", said, ghost));
    assert!(
        refused.contains("SOURCE_UNRESOLVED"),
        "ghost plan refusal: {refused}"
    );
    assert_eq!(stage_state(&mcp.status("mvp1"), "ghost"), None);

    let contract = mvp_contract(said, "printf mvp-ok > out.txt && grep -q mvp-ok out.txt");
    let planned = mcp.call_text("work_plan", plan_args("mvp1", "s1", said, contract));
    assert_eq!(planned, "ok", "contract plan: {planned}");

    let offered = mcp.call_text(
        "work_offer",
        json!({"order": "mvp1", "stage": "s1", "session": "worker"}),
    );
    assert_eq!(offered, "ok", "offer: {offered}");
    let taken = mcp.call_text(
        "work_take",
        json!({"order": "mvp1", "stage": "s1", "session": "worker", "workspace": ws.to_string_lossy()}),
    );
    assert!(taken.starts_with("taken"), "take: {taken}");

    let proving = mcp.call_text("work_prove", json!({"order": "mvp1", "stage": "s1"}));
    assert!(
        proving.contains("背景"),
        "prove starts background: {proving}"
    );
    mcp.wait_state("mvp1", "s1", "handed_in");
    assert!(
        ws.join("out.txt").is_file(),
        "contract acceptance ran in take workspace"
    );

    // Self-accept refused; verifier accept succeeds.
    let self_accept = mcp.call_text(
        "work_accept",
        json!({"order": "mvp1", "stage": "s1", "session": "worker"}),
    );
    assert_ne!(self_accept, "ok", "self accept must refuse: {self_accept}");
    assert_eq!(
        stage_state(&mcp.status("mvp1"), "s1").as_deref(),
        Some("handed_in")
    );
    let accepted = mcp.call_text(
        "work_accept",
        json!({"order": "mvp1", "stage": "s1", "session": "verifier"}),
    );
    assert_eq!(accepted, "ok", "verifier accept: {accepted}");
    let archived = mcp.call_text(
        "work_archive",
        json!({"order": "mvp1", "stage": "s1", "session": "verifier"}),
    );
    assert_eq!(archived, "ok", "archive: {archived}");
    assert_eq!(
        stage_state(&mcp.status("mvp1"), "s1").as_deref(),
        Some("archived")
    );
    drop(mcp);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn mcp_settle_reject_then_rework() {
    let base = tempdir("rework");
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let engine_dir = base.join(".work-system-rust");
    let projects = base.join("projects.json");
    let mut mcp = Mcp::spawn(&engine_dir, &ws, &projects);
    let said = "eeee2632";
    classify(&mut mcp, said, "mvp-mcp-rework");

    let contract = mvp_contract(said, "test -f ready.txt && printf ok");
    let planned = mcp.call_text("work_plan", plan_args("mvp2", "s1", said, contract));
    assert_eq!(planned, "ok", "plan: {planned}");
    assert_eq!(
        mcp.call_text(
            "work_offer",
            json!({"order": "mvp2", "stage": "s1", "session": "worker"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        json!({"order": "mvp2", "stage": "s1", "session": "worker", "workspace": ws.to_string_lossy()}),
    );
    assert!(taken.starts_with("taken"), "take: {taken}");

    // work_settle runs prove synchronously here: MVP REJECT is visible.
    let settled = mcp.call_text(
        "work_settle",
        json!({"order": "mvp2", "stage": "s1", "session": "verifier"}),
    );
    assert_ne!(settled, "ok", "failing settle must not succeed: {settled}");
    assert!(
        settled.contains("MVP verdict REJECT"),
        "settle reject reason must name MVP verdict: {settled}"
    );
    assert_eq!(
        stage_state(&mcp.status("mvp2"), "s1").as_deref(),
        Some("taken"),
        "rejected settle leaves stage taken (zero side effects)"
    );

    // Rework and settle again through the same mounted path.
    std::fs::write(ws.join("ready.txt"), "ready").unwrap();
    let settled2 = mcp.call_text(
        "work_settle",
        json!({"order": "mvp2", "stage": "s1", "session": "verifier"}),
    );
    assert_eq!(settled2, "ok", "rework settle: {settled2}");
    assert_eq!(
        stage_state(&mcp.status("mvp2"), "s1").as_deref(),
        Some("archived")
    );
    drop(mcp);
    let _ = std::fs::remove_dir_all(&base);
}

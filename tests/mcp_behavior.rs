mod common;
use common::tempdir;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand};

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

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    init_response: serde_json::Value,
}

impl Mcp {
    fn spawn_env(cwd: &Path, envs: &[(&str, &Path)]) -> Self {
        let mut command = ProcessCommand::new(binary_path());
        command
            .current_dir(cwd)
            .env_remove("WS_ENGINE_DIR")
            .env("WS_PROJECTS_FILE", cwd.join("projects.json"));
        for (k, v) in envs {
            command.env(k, v);
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn product binary");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut mcp = Mcp {
            child,
            stdin,
            stdout,
            next_id: 0,
            init_response: serde_json::Value::Null,
        };
        let init = mcp.rpc(
            "initialize",
            serde_json::json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "behavior-test", "version": "0"}
            }),
        );
        mcp.init_response = init.clone();
        assert!(init.get("result").is_some(), "initialize answered: {init}");
        mcp.notify("notifications/initialized", serde_json::json!({}));
        mcp
    }

    fn spawn(engine_dir: &Path, cwd: &Path) -> Self {
        let projects_file = engine_dir
            .parent()
            .map(|p| p.join("projects.json"))
            .unwrap_or_else(|| cwd.join("projects.json"));
        let mut child = ProcessCommand::new(binary_path())
            .current_dir(cwd)
            .env("WS_ENGINE_DIR", engine_dir)
            .env("WS_PROJECTS_FILE", projects_file)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn product binary");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut mcp = Mcp {
            child,
            stdin,
            stdout,
            next_id: 0,
            init_response: serde_json::Value::Null,
        };
        let init = mcp.rpc(
            "initialize",
            serde_json::json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "behavior-test", "version": "0"}
            }),
        );
        mcp.init_response = init.clone();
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
        self.send_line(
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        );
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

    fn call(&mut self, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        self.rpc(
            "tools/call",
            serde_json::json!({"name": name, "arguments": arguments}),
        )
    }

    fn call_text(&mut self, name: &str, arguments: serde_json::Value) -> String {
        let response = self.call(name, arguments);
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
    for expected in [
        "work_intent_classify",
        "work_intent_status",
        "work_plan",
        "work_offer",
        "work_take",
        "work_prove",
        "work_accept",
        "work_archive",
        "work_status",
    ] {
        assert!(
            tools.contains(&expected),
            "tool {expected} listed in {tools:?}"
        );
    }

    let unknown = mcp.call("work_no_such_tool", serde_json::json!({}));
    assert!(
        unknown.get("error").is_some()
            || unknown["result"]["isError"] == serde_json::Value::Bool(true),
        "unknown tool is an error, not a crash: {unknown}"
    );
    let missing = mcp.call("work_plan", serde_json::json!({"order": "boot-1"}));
    assert!(
        missing.get("error").is_some()
            || missing["result"]["isError"] == serde_json::Value::Bool(true),
        "missing fields are an error, not a crash: {missing}"
    );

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
    assert!(
        still_alive.get("result").is_some(),
        "server alive after oversized call"
    );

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

    assert_eq!(
        mcp.call_text(
            "work_offer",
            serde_json::json!({"order": "boot-1", "stage": "impl", "session": "worker-1"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        serde_json::json!({"order": "boot-1", "stage": "impl", "session": "worker-1"}),
    );
    assert!(taken.starts_with("taken"), "take mints capability: {taken}");
    let proving = mcp.call_text(
        "work_prove",
        serde_json::json!({"order": "boot-1", "stage": "impl"}),
    );
    assert!(
        proving.contains("背景"),
        "prove starts in background: {proving}"
    );

    let mut status = String::new();
    for _ in 0..100 {
        status = mcp.call_text("work_status", serde_json::json!({"order": "boot-1"}));
        if status.contains("handed_in") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        status.contains("handed_in"),
        "background prove handed in: {status}"
    );

    let self_accept = mcp.call_text(
        "work_accept",
        serde_json::json!({"order": "boot-1", "stage": "impl", "session": "worker-1"}),
    );
    assert!(
        self_accept.contains("不能自己驗收"),
        "self-accept refused through MCP: {self_accept}"
    );
    assert_eq!(
        mcp.call_text(
            "work_accept",
            serde_json::json!({"order": "boot-1", "stage": "impl", "session": "verifier-1"})
        ),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_archive",
            serde_json::json!({"order": "boot-1", "stage": "impl", "session": "verifier-1"})
        ),
        "ok"
    );
    let status = mcp.call_text("work_status", serde_json::json!({"order": "boot-1"}));
    assert!(
        status.contains("archived"),
        "archived through MCP: {status}"
    );

    let intent = mcp.call_text(
        "work_intent_status",
        serde_json::json!({"spoken": ["bbbb0002"]}),
    );
    assert!(
        intent.contains("classified=1"),
        "intent side visible through MCP: {intent}"
    );
    assert!(intent.contains("nodes=1"), "intent nodes visible: {intent}");

    mcp.shutdown();
    let mut mcp2 = Mcp::spawn(&engine_dir, &work_cwd);
    let status = mcp2.call_text("work_status", serde_json::json!({"order": "boot-1"}));
    assert!(
        status.contains("archived"),
        "board recovered by fresh process: {status}"
    );
    let intent = mcp2.call_text("work_intent_status", serde_json::json!({"spoken": []}));
    assert!(
        intent.contains("classified=1"),
        "intent recovered by fresh process: {intent}"
    );
    mcp2.shutdown();
}

#[test]
fn prove_runs_in_server_cwd_and_board_reads_from_any_cwd() {
    let base = tempdir("cwd");
    let engine_dir = base.join("engine");
    let cwd_a = base.join("a");
    let cwd_b = base.join("b");
    std::fs::create_dir_all(&cwd_a).unwrap();
    std::fs::create_dir_all(&cwd_b).unwrap();
    std::fs::write(cwd_a.join("marker.txt"), "x").unwrap();

    let mut mcp = Mcp::spawn(&engine_dir, &cwd_a);
    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "cccc0003",
            "reading": "cwd 回歸單",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "cwd-req"}]}
        })),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_plan",
            serde_json::json!({
                "order": "boot-2", "stage": "impl", "line": "feature",
                "run": "test -f marker.txt",
                "outcome": "deliver", "needs": [], "said": ["cccc0003"],
                "conditions": [{"id": "c-cwd", "kind": "example", "run": "test -f marker.txt"}],
                "deliverables": [{"path": "src/lib.rs", "conditions": ["c-cwd"]}],
                "changeDefs": [{"title": "落碼", "conditions": ["c-cwd"]}]
            })
        ),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_offer",
            serde_json::json!({"order": "boot-2", "stage": "impl", "session": "worker-9"})
        ),
        "ok"
    );
    assert!(
        mcp.call_text(
            "work_take",
            serde_json::json!({"order": "boot-2", "stage": "impl", "session": "worker-9"})
        )
        .starts_with("taken")
    );
    let proving = mcp.call_text(
        "work_prove",
        serde_json::json!({"order": "boot-2", "stage": "impl"}),
    );
    assert!(proving.contains("背景"), "prove starts: {proving}");

    let mut status = String::new();
    for _ in 0..100 {
        status = mcp.call_text("work_status", serde_json::json!({"order": "boot-2"}));
        if status.contains("handed_in") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        status.contains("handed_in"),
        "relative-path prove ran in server cwd: {status}"
    );
    mcp.shutdown();

    let mut mcp2 = Mcp::spawn(&engine_dir, &cwd_b);
    let status = mcp2.call_text("work_status", serde_json::json!({"order": "boot-2"}));
    assert!(
        status.contains("handed_in"),
        "board readable from another cwd via absolute engine dir: {status}"
    );
    mcp2.shutdown();
}

#[test]
fn async_prove_failure_visible_in_status() {
    let base = tempdir("async-fail");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("elsewhere");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);

    let classified = mcp.call_text(
        "work_intent_classify",
        serde_json::json!({
            "said": "cccc0007",
            "reading": "背景 prove 失敗要看得見",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "fail-req"}]}
        }),
    );
    assert_eq!(classified, "ok");

    let planned = mcp.call_text(
        "work_plan",
        serde_json::json!({
            "order": "boot-2",
            "stage": "impl",
            "line": "feature",
            "run": "true",
            "outcome": "deliver",
            "needs": [],
            "said": ["cccc0007"],
            "conditions": [{"id": "c-test", "kind": "example", "run": "false"}],
            "deliverables": [{"path": "src/lib.rs", "conditions": ["c-test"]}],
            "changeDefs": [{"title": "落碼", "conditions": ["c-test"]}]
        }),
    );
    assert_eq!(planned, "ok", "plan through MCP gate: {planned}");

    assert_eq!(
        mcp.call_text(
            "work_offer",
            serde_json::json!({"order": "boot-2", "stage": "impl", "session": "worker-9"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        serde_json::json!({"order": "boot-2", "stage": "impl", "session": "worker-9"}),
    );
    assert!(taken.starts_with("taken"), "take mints capability: {taken}");
    let proving = mcp.call_text(
        "work_prove",
        serde_json::json!({"order": "boot-2", "stage": "impl"}),
    );
    assert!(
        proving.contains("背景"),
        "prove starts in background: {proving}"
    );

    let mut observed = String::new();
    for _ in 0..50 {
        observed = mcp.call_text("observe", serde_json::json!({"order": "boot-2"}));
        if observed.contains("kind=condition") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        observed.contains("kind=condition"),
        "async failure visible through observe, not dropped: {observed}"
    );

    let status = mcp.call_text("work_status", serde_json::json!({"order": "boot-2"}));
    assert!(
        status.contains("taken"),
        "failed async prove leaves the stage taken: {status}"
    );
    assert!(
        !status.contains("handed_in"),
        "failed async prove does not hand in: {status}"
    );
    mcp.shutdown();
}

#[test]
fn gate_matrix_matches_tools_list() {
    let base = tempdir("gate-matrix");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    let listed = mcp.rpc("tools/list", serde_json::json!({}));
    let tools = listed["result"]["tools"]
        .as_array()
        .expect("tools list array");
    let listed_names: std::collections::BTreeSet<&str> =
        tools.iter().filter_map(|t| t["name"].as_str()).collect();
    let matrix_names: std::collections::BTreeSet<&str> = work_system_rust::orderdef::GATE_MATRIX
        .iter()
        .map(|r| r.tool)
        .collect();
    assert_eq!(
        listed_names, matrix_names,
        "GATE_MATRIX must diff-clean against tools/list"
    );
    for row in work_system_rust::orderdef::GATE_MATRIX {
        assert!(
            !row.gates.is_empty(),
            "gate row {} declares no gates",
            row.tool
        );
    }
    mcp.shutdown();
}

#[test]
fn project_routing_cwd_lookup_param_and_all_projects() {
    use work_system_rust::engine::{Command, Engine, Job, PlanCmd};
    let base = tempdir("project-routing");
    let root_a = base.join("alpha");
    let root_b = base.join("beta");
    let seed = |root: &Path, stage: &str| {
        let eng_dir = root.join(".work-system-rust");
        let mut engine = Engine::open_no_sync(&eng_dir, 1_000_000_000).expect("seed engine");
        let job = Job {
            command_id: "p1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: stage.into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![work_system_rust::orderdef::ConditionDef {
                    id: "c1".into(),
                    kind: work_system_rust::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                deliverables: vec![work_system_rust::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["c1".into()],
                }],
                touches: vec!["src/".into()],
                ..Default::default()
            }),
        };
        assert!(engine.send(job).unwrap().is_none(), "seed plan accepted");
        engine.close().expect("seed close");
        std::fs::canonicalize(root).expect("canonical root")
    };
    let canon_a = seed(&root_a, "sa");
    let canon_b = seed(&root_b, "sb");
    let registry_path = base.join("projects.json");
    let registry = serde_json::json!({
        "projects": [
            {"key": "keyalpha1", "name": "alpha", "dir": canon_a.to_string_lossy(), "board_dir": canon_a.join(".work-system-rust").to_string_lossy(), "last_seen": 1},
            {"key": "keybeta99", "name": "beta", "dir": canon_b.to_string_lossy(), "board_dir": canon_b.join(".work-system-rust").to_string_lossy(), "last_seen": 1},
        ]
    });
    std::fs::write(&registry_path, serde_json::to_string(&registry).unwrap()).unwrap();
    let mut mcp = Mcp::spawn_env(&canon_a, &[("WS_PROJECTS_FILE", registry_path.as_path())]);
    let home = mcp.call_text("work_status", serde_json::json!({"order": "900"}));
    assert!(
        home.contains("sa"),
        "cwd registry lookup binds alpha board: {home}"
    );
    let beta = mcp.call_text(
        "work_status",
        serde_json::json!({"order": "900", "project": "beta"}),
    );
    assert!(
        beta.contains("sb"),
        "project param routes to beta board: {beta}"
    );
    assert!(
        !beta.contains(" sa "),
        "beta board does not leak alpha stage: {beta}"
    );
    let missing = mcp.call_text(
        "work_status",
        serde_json::json!({"order": "900", "project": "gamma"}),
    );
    assert!(
        missing.contains("未登記"),
        "unknown project names the miss: {missing}"
    );
    let all = mcp.call_text("work_next", serde_json::json!({"allProjects": true}));
    assert!(
        all.contains("alpha: 900:sa ready"),
        "all-projects includes alpha ready: {all}"
    );
    assert!(
        all.contains("beta: 900:sb ready"),
        "all-projects includes beta ready: {all}"
    );
    mcp.shutdown();
}

#[test]
fn doctor_reports_replica_divergence_fail_closed() {
    let base = tempdir("doctor-replica");
    let root = base.join("proj");
    let eng_dir = root.join(".work-system-rust");
    let replica_dir = root.join(".work-system-rust-replica");
    std::fs::create_dir_all(root.join(".work-system")).unwrap();
    std::fs::write(root.join(".work-system/config.toml"), "name = \"p\"\n").unwrap();
    let mut main_log = work_system_rust::mmaplog::MmapLog::open(&eng_dir).unwrap();
    let mut replica_log = work_system_rust::mmaplog::MmapLog::open(&replica_dir).unwrap();
    for payload in [b"one".as_slice(), b"two"] {
        main_log.append(payload).unwrap();
    }
    replica_log.append(b"one").unwrap();
    replica_log.append(b"forked").unwrap();
    main_log.sync_key().unwrap();
    replica_log.sync_key().unwrap();
    drop(main_log);
    drop(replica_log);
    let report = work_system_rust::mcp::doctor_report_pub(root.to_str().unwrap());
    assert!(
        report.contains("replica 分叉於 seq 1"),
        "divergence named fail-closed: {report}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn mcp_plan_verdict_with_matrix_fields_admitted_and_without_refused() {
    let base = tempdir("mcp-verdict-plan");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    let base_plan = serde_json::json!({
        "order": "900", "stage": "verdict", "line": "feature",
        "run": "true", "outcome": "deliver", "needs": [], "said": [],
        "conditions": [{"id": "cv", "kind": "example", "run": "true"}],
        "deliverables": [{"path": "src/lib.rs", "conditions": ["cv"]}],
        "stageKind": "verdict",
        "touches": ["src/"]
    });
    let refused = mcp.call_text("work_plan", base_plan.clone());
    assert!(
        refused.contains("矩陣"),
        "verdict plan without matrix refused via MCP: {refused}"
    );
    let mut compliant = base_plan;
    compliant["matrix"] = serde_json::json!([{"id": "m1", "env": "local", "scenario": "replay", "expect": "pass", "condition": "cv"}]);
    compliant["verifyEnvs"] = serde_json::json!([{"cwd_rel": "elsewhere", "engine_dir_rel": "engine2", "binary": "just"}]);
    let admitted = mcp.call_text("work_plan", compliant);
    assert_eq!(
        admitted, "ok",
        "verdict plan with matrix admitted via MCP: {admitted}"
    );
    let status = mcp.call_text("work_status", serde_json::json!({"order": "900"}));
    assert!(
        status.contains("verdict ready"),
        "verdict stage on board: {status}"
    );
    mcp.shutdown();
}

#[test]
fn locked_board_serves_readonly_snapshot_and_refuses_writes() {
    use work_system_rust::engine::{Command, EngineHandle, Job, PlanCmd};
    let base = tempdir("locked-snapshot");
    let engine_dir = base.join(".work-system-rust");
    let cwd = base.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    // 種子：以 MmapJournal 寫入 dec13 journal 成 segments，drop 後由 holder 引擎持 flock。
    {
        let mut seed_journal = work_system_rust::journal::MmapJournal::open(&engine_dir).unwrap();
        use work_system_rust::journal::Journal as _;
        seed_journal
            .append(include_str!("fixtures/dec13-v2-journal.log"))
            .unwrap();
        seed_journal.sync().unwrap();
    }
    let mut holder = EngineHandle::open_no_sync(&engine_dir, 1_000_000_000)
        .expect("holder engine takes segment lock");
    let plan_job = |cid: &str, order: &str, stage: &str| Job {
        command_id: cid.into(),
        order: order.into(),
        command: Command::Plan(PlanCmd {
            stage: stage.into(),
            line: "feature".into(),
            run: "true".into(),
            outcome: "done".into(),
            conditions: vec![work_system_rust::orderdef::ConditionDef {
                id: "c1".into(),
                kind: work_system_rust::orderdef::ConditionKind::Example { run: "true".into() },
            }],
            deliverables: vec![work_system_rust::orderdef::Deliverable {
                path: "src/lib.rs".into(),
                conditions: vec!["c1".into()],
            }],
            touches: vec!["src/".into()],
            ..Default::default()
        }),
    };
    assert!(
        holder
            .send(plan_job("p-sa", "900", "sa"))
            .unwrap()
            .is_none(),
        "holder plans sa under lock"
    );
    let registry_path = base.join("projects.json");
    let mut mcp = Mcp::spawn_env(
        &cwd,
        &[
            ("WS_ENGINE_DIR", engine_dir.as_path()),
            ("WS_PROJECTS_FILE", registry_path.as_path()),
        ],
    );
    let status = mcp.call_text("work_status", serde_json::json!({"order": "141"}));
    assert!(
        status.contains("tech"),
        "snapshot status serves board: {status}"
    );
    let next = mcp.call_text("work_next", serde_json::json!({}));
    assert!(
        next.contains("141:tech ready"),
        "snapshot next serves ready lines: {next}"
    );
    let observed = mcp.call_text("observe", serde_json::json!({}));
    assert!(
        observed.contains("seq="),
        "snapshot observe serves stats: {observed}"
    );
    let write_refused = mcp.call_text(
        "work_plan",
        serde_json::json!({
            "order": "900", "stage": "sz", "line": "feature", "run": "true", "outcome": "done",
            "needs": [], "said": [],
            "conditions": [{"id": "c1", "kind": "example", "run": "true"}],
            "deliverables": [{"path": "src/lib.rs", "conditions": ["c1"]}]
        }),
    );
    assert!(
        write_refused.contains("另一伺服器持有此板面寫鎖"),
        "write names locked holder: {write_refused}"
    );
    assert!(
        holder
            .send(plan_job("p-sb", "900", "sb"))
            .unwrap()
            .is_none(),
        "holder plans sb"
    );
    let refreshed = mcp.call_text("work_status", serde_json::json!({"order": "900"}));
    assert!(
        refreshed.contains("sb"),
        "snapshot refresh sees holder's new event: {refreshed}"
    );
    let fresh_root = base.join("fresh");
    let inited = mcp.call_text("work_init", serde_json::json!({"root": fresh_root.to_str().unwrap(), "name": "fresh", "lines": ["一則原話"]}));
    assert!(
        inited.contains("initialized"),
        "init still works in snapshot mode: {inited}"
    );
    mcp.shutdown();
    let _ = holder.close();
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn initialize_reports_binary_version_with_git_sha() {
    let base = tempdir("init-version");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mcp = Mcp::spawn(&engine_dir, &work_cwd);
    let version = mcp.init_response["result"]["serverInfo"]["version"]
        .as_str()
        .expect("serverInfo.version present");
    assert!(
        version.starts_with("0.1.0+"),
        "version is crate version + git sha: {version}"
    );
    assert!(
        version.len() > "0.1.0+".len(),
        "git sha suffix present: {version}"
    );
    mcp.shutdown();
}

#[test]
fn disposition_tool_writes_node_disposition_with_parked_reason_gate() {
    let base = tempdir("disposition");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "dddd0004",
            "reading": "處置工具測試",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "disp-req"}]}
        })),
        "ok"
    );
    let no_reason = mcp.call_text(
        "work_disposition",
        serde_json::json!({"node": "disp-req", "disposition": "parked", "reason": ""}),
    );
    assert!(
        no_reason.contains("必須附理由"),
        "parked without reason refused: {no_reason}"
    );
    assert_eq!(
        mcp.call_text(
            "work_disposition",
            serde_json::json!({"node": "disp-req", "disposition": "parked", "reason": "等外部證據"})
        ),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_disposition",
            serde_json::json!({"node": "disp-req", "disposition": "archived", "reason": ""})
        ),
        "ok"
    );
    let missing = mcp.call_text(
        "work_disposition",
        serde_json::json!({"node": "nope-node", "disposition": "archived", "reason": ""}),
    );
    assert!(
        missing.contains("沒有節點"),
        "unknown node named: {missing}"
    );
    mcp.shutdown();
}

#[test]
fn roster_tools_genesis_register_and_post_genesis_refusals() {
    let base = tempdir("roster-tools");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    assert_eq!(
        mcp.call_text("work_member_register", serde_json::json!({"member": "alice", "pubkeyFp": "fp-alice-x", "roles": ["admin"], "session": "genesis-admin"})),
        "ok"
    );
    let rogue = mcp.call_text("work_member_register", serde_json::json!({"member": "mallory", "pubkeyFp": "fp-mallory", "roles": ["admin"], "session": "mallory"}));
    assert!(
        rogue.contains("權限"),
        "non-admin register refused: {rogue}"
    );
    let late_genesis = mcp.call_text(
        "work_member_revoke",
        serde_json::json!({"member": "alice", "session": "genesis-admin"}),
    );
    assert!(
        late_genesis.contains("權限"),
        "genesis-admin bootstrap does not persist as admin: {late_genesis}"
    );
    mcp.shutdown();
}

#[test]
fn classify_carries_session_into_coverage() {
    let base = tempdir("classify-session");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "dddd0005",
            "reading": "session baggage 測試",
            "session": "sess-alpha",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "sess-req"}]}
        })),
        "ok"
    );
    let status = mcp.call_text("work_intent_status", serde_json::json!({"spoken": []}));
    assert!(
        status.contains("session_cov=1/1"),
        "session coverage visible: {status}"
    );
    mcp.shutdown();
}

#[test]
fn work_expand_full_tree_unshaped_states_and_collision() {
    let base = tempdir("expand");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    let spec = |node: &str, said: &str| {
        serde_json::json!({
            "id": "901", "topic": "expand demo", "appetite": "2027-01-01", "level": 1,
            "acceptance": [{"id": "AC-01", "item": "core"}],
            "items": [
                {"id": "core", "after": [], "systems": ["engine", "course"]},
                {"id": "docs", "after": ["core"], "systems": ["plan"]}
            ],
            "nodes": [node], "said": [said],
            "constraints": [], "guarantees": [],
            "line": "feature",
            "paramFloor": {"importance": 0, "urgency": 0}
        })
    };
    let processes = serde_json::json!({"plan": ["true"], "engine": ["true"], "course": ["true"], "fullstack": ["true"], "art": ["true"]});
    let expand = |mcp: &mut Mcp, s: &serde_json::Value| {
        mcp.call_text("work_expand", serde_json::json!({"spec": s, "processes": processes, "mode": "plan", "allowedTouches": ["src/"]}))
    };
    // unshaped 三態：節點不存在。
    let missing = expand(&mut mcp, &spec("exp-req", "eeee0006"));
    assert!(
        missing.contains("未形成"),
        "missing node unshaped: {missing}"
    );
    // 開節點但無 ordered 歷史。
    for (said, node) in [("eeee0006", "exp-req"), ("eeee0007", "exp-req2")] {
        assert_eq!(
            mcp.call_text("work_intent_classify", serde_json::json!({
                "said": said, "reading": "展開測試",
                "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": node}]}
            })),
            "ok"
        );
    }
    let unordered = expand(&mut mcp, &spec("exp-req", "eeee0006"));
    assert!(
        unordered.contains("未形成"),
        "unordered node unshaped: {unordered}"
    );
    // ordered 指向他單仍屬 unshaped（對本單而言）。
    let imp1 = mcp.call_text("work_intent_import", serde_json::json!({"events": [
        {"_tag": "advanced", "at": "2026-12-16T00:00:00.000Z", "by": "plan", "node": "exp-req", "step": {"_tag": "specified", "conditions": [{"id": "c1", "run": "true"}], "prior": []}},
        {"_tag": "advanced", "at": "2026-12-16T00:01:00.000Z", "by": "plan", "node": "exp-req", "step": {"_tag": "ordered", "order": "902:impl"}}
    ]}));
    assert!(imp1.starts_with("ok"), "import ordered-to-other: {imp1}");
    let wrong_order = expand(&mut mcp, &spec("exp-req", "eeee0006"));
    assert!(
        wrong_order.contains("未形成"),
        "ordered to other order unshaped: {wrong_order}"
    );
    // 本單節點 ordered 指向本單後展開成功。
    let imp2 = mcp.call_text("work_intent_import", serde_json::json!({"events": [
        {"_tag": "advanced", "at": "2026-12-16T00:00:00.000Z", "by": "plan", "node": "exp-req2", "step": {"_tag": "specified", "conditions": [{"id": "c1", "run": "true"}], "prior": []}},
        {"_tag": "advanced", "at": "2026-12-16T00:02:00.000Z", "by": "plan", "node": "exp-req2", "step": {"_tag": "ordered", "order": "901:impl"}}
    ]}));
    assert!(imp2.starts_with("ok"), "import ordered-to-901: {imp2}");
    let good_spec = spec("exp-req2", "eeee0007");
    let expanded = expand(&mut mcp, &good_spec);
    assert!(
        expanded.starts_with("expanded 901:"),
        "expand succeeds: {expanded}"
    );
    assert!(
        expanded.contains("core-engine")
            && expanded.contains("final-review")
            && expanded.contains("settle"),
        "tree stages listed: {expanded}"
    );
    // 指紋不符：規格已存，參數不同即拒。
    let mut tweaked = good_spec.clone();
    tweaked["topic"] = serde_json::json!("changed topic");
    let mismatch = mcp.call_text("work_expand", serde_json::json!({"spec": tweaked, "processes": processes, "mode": "plan", "allowedTouches": ["src/"]}));
    assert!(
        mismatch.contains("指紋不符"),
        "spec fingerprint mismatch named: {mismatch}"
    );
    let status = mcp.call_text("work_status", serde_json::json!({"order": "901"}));
    assert!(
        status.contains("core-engine") && status.contains("docs-plan") && status.contains("settle"),
        "board holds full tree: {status}"
    );
    // 撞號：plan 模式重跑同規格因段名已存在被拒。
    let collision = expand(&mut mcp, &good_spec);
    assert!(
        collision.contains("撞號"),
        "name collision refused: {collision}"
    );
    mcp.shutdown();
}

#[test]
fn work_init_ensures_jj_colocate_and_idempotent() {
    if std::process::Command::new("jj")
        .arg("--version")
        .output()
        .is_err()
    {
        return; // jj 不在 PATH 時跳過（CI 已釘版安裝，此為本機缺失保護）
    }
    let base = tempdir("init-vcs");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("cwd");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);
    let fresh = base.join("fresh-proj");
    let first = mcp.call_text("work_init", serde_json::json!({"root": fresh.display().to_string(), "name": "fresh", "lines": ["一則原話"]}));
    assert!(first.contains("initialized"), "init fresh project: {first}");
    assert!(
        first.contains("vcs=jj-init"),
        "jj initialized noted: {first}"
    );
    assert!(fresh.join(".jj").is_dir(), ".jj exists after init");
    let again = mcp.call_text("work_init", serde_json::json!({"root": fresh.display().to_string(), "name": "fresh", "lines": ["一則原話"]}));
    assert!(
        again.contains("initialized") && again.contains("skipped-existing"),
        "repeat init idempotent: {again}"
    );
    // 既有 git 倉：colocate 後 jj log 可見歷史。
    let repo = base.join("git-proj");
    std::fs::create_dir_all(&repo).unwrap();
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status()
            .expect("git init")
            .success()
    );
    std::fs::write(repo.join("a.txt"), "x").unwrap();
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "add", "."])
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args([
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-qm",
                "init"
            ])
            .status()
            .expect("git commit")
            .success()
    );
    let colo = mcp.call_text("work_init", serde_json::json!({"root": repo.display().to_string(), "name": "colo", "lines": ["一則原話"]}));
    assert!(colo.contains("vcs=jj-colocated"), "colocated: {colo}");
    assert!(repo.join(".jj").is_dir(), ".jj colocated");
    let log = std::process::Command::new("jj")
        .arg("-R")
        .arg(&repo)
        .args(["log", "--no-graph", "-r", "::@", "-T", "1"])
        .output()
        .expect("jj log");
    assert!(log.status.success(), "jj log sees colocated history");
    mcp.shutdown();
}

#[test]
fn work_settle_accepts_taken_stage() {
    let base = tempdir("settle-taken");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("elsewhere");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);

    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "ffff0001",
            "reading": "work_settle Taken 路徑",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "settle-taken-req"}]}
        })),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_plan",
            serde_json::json!({
                "order": "910",
                "stage": "impl",
                "line": "feature",
                "run": "true",
                "outcome": "deliver",
                "needs": [],
                "said": ["ffff0001"],
                "conditions": [{"id": "c-test", "kind": "example", "run": "true"}],
                "deliverables": [{"path": "src/lib.rs", "conditions": ["c-test"]}],
                "changeDefs": [{"title": "落碼", "conditions": ["c-test"]}]
            })
        ),
        "ok"
    );
    let too_early = mcp.call_text(
        "work_settle",
        serde_json::json!({"order": "910", "stage": "impl", "session": "verifier-1"}),
    );
    assert!(
        too_early.contains("只接受 taken 或 handed_in"),
        "ready stage refused explicitly: {too_early}"
    );
    assert_eq!(
        mcp.call_text(
            "work_offer",
            serde_json::json!({"order": "910", "stage": "impl", "session": "worker-1"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        serde_json::json!({"order": "910", "stage": "impl", "session": "worker-1"}),
    );
    assert!(taken.starts_with("taken"), "take succeeds: {taken}");
    let settled = mcp.call_text(
        "work_settle",
        serde_json::json!({"order": "910", "stage": "impl", "session": "verifier-1"}),
    );
    assert_eq!(
        settled, "ok",
        "settle handles taken stage via done_stage then accept/archive: {settled}"
    );
    let status = mcp.call_text("work_status", serde_json::json!({"order": "910"}));
    assert!(
        status.contains("archived"),
        "taken stage archived through work_settle: {status}"
    );
    mcp.shutdown();
}

#[test]
fn work_settle_accepts_handed_in_stage_after_prove() {
    let base = tempdir("settle-handed-in");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("elsewhere");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);

    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "ffff0002",
            "reading": "work_settle HandedIn 路徑",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "settle-handed-req"}]}
        })),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_plan",
            serde_json::json!({
                "order": "911",
                "stage": "impl",
                "line": "feature",
                "run": "true",
                "outcome": "deliver",
                "needs": [],
                "said": ["ffff0002"],
                "conditions": [{"id": "c-test", "kind": "example", "run": "true"}],
                "deliverables": [{"path": "src/lib.rs", "conditions": ["c-test"]}],
                "changeDefs": [{"title": "落碼", "conditions": ["c-test"]}]
            })
        ),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_offer",
            serde_json::json!({"order": "911", "stage": "impl", "session": "worker-2"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        serde_json::json!({"order": "911", "stage": "impl", "session": "worker-2"}),
    );
    assert!(taken.starts_with("taken"), "take succeeds: {taken}");
    let proving = mcp.call_text(
        "work_prove",
        serde_json::json!({"order": "911", "stage": "impl"}),
    );
    assert!(
        proving.contains("背景"),
        "prove runs in background: {proving}"
    );
    let mut status = String::new();
    for _ in 0..100 {
        status = mcp.call_text("work_status", serde_json::json!({"order": "911"}));
        if status.contains("handed_in") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        status.contains("handed_in"),
        "prove handed in stage before settle: {status}"
    );
    let settled = mcp.call_text(
        "work_settle",
        serde_json::json!({"order": "911", "stage": "impl", "session": "verifier-2"}),
    );
    assert_eq!(
        settled, "ok",
        "handed-in stage settles without reusing hand-in capability: {settled}"
    );
    assert!(
        !settled.contains("憑證已用過"),
        "must not refuse handed-in stage with spent hand-in credential: {settled}"
    );
    let status = mcp.call_text("work_status", serde_json::json!({"order": "911"}));
    assert!(
        status.contains("archived"),
        "handed-in stage archived through work_settle: {status}"
    );
    mcp.shutdown();
}

#[test]
fn work_take_meta_includes_touches_for_edit_binding() {
    let base = tempdir("take-meta");
    let engine_dir = base.join("engine");
    let work_cwd = base.join("elsewhere");
    std::fs::create_dir_all(&work_cwd).unwrap();
    let mut mcp = Mcp::spawn(&engine_dir, &work_cwd);

    assert_eq!(
        mcp.call_text("work_intent_classify", serde_json::json!({
            "said": "ffff0003",
            "reading": "work_take meta for edit gate",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "take-meta-req"}]}
        })),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_plan",
            serde_json::json!({
                "order": "912",
                "stage": "impl",
                "line": "feature",
                "run": "true",
                "outcome": "deliver",
                "needs": [],
                "said": ["ffff0003"],
                "conditions": [{"id": "c-test", "kind": "example", "run": "true"}],
                "deliverables": [{"path": "src/lib.rs", "conditions": ["c-test"]}],
                "touches": ["src/lib.rs"],
                "changeDefs": [{"title": "落碼", "conditions": ["c-test"]}]
            })
        ),
        "ok"
    );
    assert_eq!(
        mcp.call_text(
            "work_offer",
            serde_json::json!({"order": "912", "stage": "impl", "session": "worker-3"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        serde_json::json!({"order": "912", "stage": "impl", "session": "worker-3", "role": "engineer"}),
    );
    assert!(
        taken.starts_with("taken attempt=1 meta="),
        "take includes meta: {taken}"
    );
    let meta_json = taken.split("meta=").nth(1).expect("meta marker");
    let meta: serde_json::Value = serde_json::from_str(meta_json).expect("meta is valid json");
    assert_eq!(meta["order"], "912");
    assert_eq!(meta["stage"], "impl");
    assert_eq!(meta["attempt"], 1);
    assert_eq!(meta["owner"], "worker-3");
    assert_eq!(meta["touches"], serde_json::json!(["src/lib.rs"]));

    let refused_plan = mcp.call_text(
        "work_plan",
        serde_json::json!({
            "order": "912",
            "stage": "impl",
            "line": "feature",
            "run": "true",
            "outcome": "deliver",
            "needs": [],
            "said": ["ffff0003"],
            "conditions": [{"id": "c-test", "kind": "example", "run": "true"}],
            "deliverables": [{"path": "src/lib.rs", "conditions": ["c-test"]}],
            "changeDefs": [{"title": "落碼", "conditions": ["c-test"]}]
        }),
    );
    assert_ne!(refused_plan, "ok", "duplicate stage is refused");
    let refused_take = mcp.call_text(
        "work_take",
        serde_json::json!({"order": "912", "stage": "impl", "session": "worker-4"}),
    );
    assert!(
        !refused_take.starts_with("taken"),
        "refused take has no meta: {refused_take}"
    );
    assert!(
        !refused_take.contains("meta="),
        "refused take does not leak meta: {refused_take}"
    );
    mcp.shutdown();
}

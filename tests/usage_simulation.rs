mod common;

use common::tempdir;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

const PROVE_TIMEOUT: Duration = Duration::from_secs(10);

fn binary_path() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_work-system-rust") {
        return PathBuf::from(p);
    }
    if let Ok(p) = std::env::var("WS_PRODUCT_BINARY") {
        return PathBuf::from(p);
    }
    let manifest_cand = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/work-system-rust");
    assert!(
        manifest_cand.is_file(),
        "product binary not found at {manifest_cand:?}"
    );
    manifest_cand
}

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(tag: &str) -> Self {
        Self { path: tempdir(tag) }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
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
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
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
                "clientInfo": {"name": "usage-simulation-test", "version": "0"}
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
            let value: serde_json::Value =
                serde_json::from_str(line.trim()).expect("response is json");
            if value.get("id").and_then(|v| v.as_i64()) == Some(id) {
                return value;
            }
        }
    }

    fn call(&mut self, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        self.rpc("tools/call", json!({"name": name, "arguments": arguments}))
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

    fn status(&mut self, order: &str) -> String {
        self.call_text("work_status", json!({"order": order}))
    }

    fn observe_text(&mut self, order: &str) -> String {
        self.call_text("observe", json!({"order": order}))
    }

    fn observe_seq(&mut self, order: &str) -> u64 {
        let text = self.observe_text(order);
        text.split_whitespace()
            .find_map(|tok| tok.strip_prefix("seq=").and_then(|v| v.parse::<u64>().ok()))
            .unwrap_or_else(|| panic!("observe has seq: {text}"))
    }

    fn wait_for_stage_state(
        &mut self,
        order: &str,
        stage: &str,
        expected: &str,
        timeout: Duration,
    ) -> String {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.status(order);
            if status_stage_state(&status, stage).as_deref() == Some(expected) {
                return status;
            }
            if Instant::now() >= deadline {
                let observe = self.observe_text(order);
                panic!(
                    "timed out waiting for {order}:{stage} {expected}; last status: {status}; observe: {observe}"
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_for_observe_contains(
        &mut self,
        order: &str,
        needle: &str,
        timeout: Duration,
    ) -> String {
        let deadline = Instant::now() + timeout;
        loop {
            let text = self.observe_text(order);
            if text.contains(needle) {
                return text;
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for observe containing {needle:?}; last observe: {text}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn status_stage_state(text: &str, stage: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        if parts.next() == Some(stage) {
            parts.next().map(str::to_string)
        } else {
            None
        }
    })
}

fn status_stage_line(text: &str, stage: &str) -> Option<String> {
    text.lines()
        .find(|line| line.split_whitespace().next() == Some(stage))
        .map(str::to_string)
}

fn plan_args(
    order: &str,
    stage: &str,
    needs: Vec<String>,
    said: Vec<String>,
    condition_run: &str,
    deliverable_path: &str,
) -> serde_json::Value {
    json!({
        "order": order,
        "stage": stage,
        "line": "feature",
        "run": condition_run,
        "outcome": format!("deliver {deliverable_path}"),
        "needs": needs,
        "said": said,
        "conditions": [{"id": "c-file", "kind": "example", "run": condition_run}],
        "deliverables": [{"path": deliverable_path, "conditions": ["c-file"]}],
        "changeDefs": [{"title": "交付", "conditions": ["c-file"]}]
    })
}

fn verdict_plan_args(order: &str, stage: &str) -> serde_json::Value {
    json!({
        "order": order,
        "stage": stage,
        "line": "feature",
        "run": "true",
        "outcome": "verify",
        "needs": [],
        "said": [],
        "touches": ["src/lib.rs"],
        "stageKind": "verdict",
        "conditions": [
            {"id": "cv", "kind": "example", "run": "true"},
            {"id": "c-res", "kind": "manual", "why": "殘餘風險對照 m1"}
        ],
        "deliverables": [{"path": "src/lib.rs", "conditions": ["cv", "c-res"]}],
        "changeDefs": [{"title": "對帳", "conditions": ["cv"]}],
        "matrix": [{"id": "m1", "env": "local", "scenario": "replay", "expect": "pass", "condition": "cv"}],
        "waivers": [{"id": "w-env", "scope": "env", "reason": "同機 harness 無異環境指紋可達，聯署豁免", "signed_by": "verifier", "at": "2026-12-18"}],
        "verifyEnvs": [{"cwd_rel": "elsewhere", "engine_dir_rel": "engine2", "binary": "just"}],
        "propositions": [{"condition": "cv", "domain": ["m1"], "falsifiers": ["replay diverges"], "residual_risk": "env waiver residual"}]
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StageState {
    Absent,
    Ready,
    Blocked,
    Offered,
    Taken,
    HandedIn,
    Merging,
    Done,
    Archived,
}

impl StageState {
    fn name(self) -> &'static str {
        match self {
            StageState::Absent => "absent",
            StageState::Ready => "ready",
            StageState::Blocked => "blocked",
            StageState::Offered => "offered",
            StageState::Taken => "taken",
            StageState::HandedIn => "handed_in",
            StageState::Merging => "merging",
            StageState::Done => "done",
            StageState::Archived => "archived",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Plan,
    Offer,
    Take,
    Release,
    MarkDone,
    Prove,
    Accept,
    Archive,
    Settle,
    Retract,
}

const ALL_ACTIONS: [Action; 10] = [
    Action::Plan,
    Action::Offer,
    Action::Take,
    Action::Release,
    Action::MarkDone,
    Action::Prove,
    Action::Accept,
    Action::Archive,
    Action::Settle,
    Action::Retract,
];

const SEQUENCE_ALPHABET: [Action; 9] = [
    Action::Offer,
    Action::Take,
    Action::Release,
    Action::MarkDone,
    Action::Prove,
    Action::Accept,
    Action::Archive,
    Action::Settle,
    Action::Retract,
];

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Plan => "plan",
            Action::Offer => "offer",
            Action::Take => "take",
            Action::Release => "release",
            Action::MarkDone => "done",
            Action::Prove => "prove",
            Action::Accept => "accept",
            Action::Archive => "archive",
            Action::Settle => "settle",
            Action::Retract => "retract",
        }
    }
}

#[derive(Clone, Debug)]
enum ExpectedOutcome {
    Ok,
    Taken,
    Proved,
    Refused(&'static [&'static str]),
}

fn model_step(state: StageState, action: Action) -> (ExpectedOutcome, StageState) {
    use Action::*;
    use StageState::*;
    let refused = |keywords: &'static [&'static str]| (ExpectedOutcome::Refused(keywords), state);
    match (state, action) {
        (Absent, Plan) => (ExpectedOutcome::Ok, Ready),
        (Ready, Offer) => (ExpectedOutcome::Ok, Offered),
        (Offered, Take) => (ExpectedOutcome::Taken, Taken),
        (Offered, Release) | (Taken, Release) => (ExpectedOutcome::Ok, Ready),
        (Taken, Prove) => (ExpectedOutcome::Proved, HandedIn),
        (HandedIn, Accept) => (ExpectedOutcome::Ok, Merging),
        (HandedIn, Archive) | (Merging, Archive) => (ExpectedOutcome::Ok, Archived),
        (Archived, Archive) => (ExpectedOutcome::Ok, Archived),
        (Taken, Settle) | (HandedIn, Settle) => (ExpectedOutcome::Ok, Archived),
        (Ready, Retract) | (Blocked, Retract) => (ExpectedOutcome::Ok, Absent),
        (_, Plan) => refused(&["已經存在"]),
        (Absent, _) => refused(&["沒有 st 這一段"]),
        (_, Offer) => refused(&["不能派"]),
        (_, Take) => refused(&["不能接"]),
        (Ready, Release) | (Blocked, Release) => refused(&["沒有憑證", "不能退件"]),
        (_, Release) => refused(&["不能退件"]),
        (Ready | Blocked | Offered | Taken, MarkDone) => refused(&["交不了"]),
        (_, MarkDone) => refused(&["憑證"]),
        (_, Prove) => refused(&["還不能證明"]),
        (_, Accept) => refused(&["不能驗收"]),
        (Ready | Blocked | Offered | Taken, Archive) => refused(&["還不能歸檔"]),
        (Done, Archive) => refused(&["缺回饋宣告"]),
        (_, Settle) => refused(&["只接受 taken 或 handed_in"]),
        (_, Retract) => refused(&["不能收回"]),
    }
}

fn assert_outcome(outcome: &ExpectedOutcome, response: &str, context: &str) {
    match outcome {
        ExpectedOutcome::Ok => {
            assert_eq!(response, "ok", "{context}: expected ok, got {response:?}")
        }
        ExpectedOutcome::Taken => {
            assert!(
                response.starts_with("taken attempt=") && response.contains(" meta="),
                "{context}: expected taken capability response, got {response:?}"
            );
        }
        ExpectedOutcome::Proved => {
            assert!(
                response.contains("背景"),
                "{context}: expected background prove start, got {response:?}"
            );
        }
        ExpectedOutcome::Refused(keywords) => {
            assert!(!response.is_empty(), "{context}: empty refusal");
            assert_ne!(response, "ok", "{context}: expected refusal, got ok");
            assert!(
                !response.starts_with("taken"),
                "{context}: expected refusal, got {response:?}"
            );
            assert!(
                !response.contains("背景"),
                "{context}: expected refusal, got {response:?}"
            );
            assert!(
                keywords.iter().any(|kw| response.contains(kw)),
                "{context}: expected refusal containing one of {keywords:?}, got {response:?}"
            );
        }
    }
}

fn assert_status_state(mcp: &mut Mcp, order: &str, stage: &str, expected: &str) {
    let status = mcp.status(order);
    let actual = status_stage_state(&status, stage);
    assert_eq!(
        actual.as_deref(),
        Some(expected),
        "expected {order}:{stage} {expected}; status: {status}"
    );
}

fn run_action(mcp: &mut Mcp, order: &str, stage: &str, action: Action) -> String {
    match action {
        Action::Plan => mcp.call_text(
            "work_plan",
            plan_args(
                order,
                stage,
                Vec::new(),
                Vec::new(),
                "true",
                "deliverable.txt",
            ),
        ),
        Action::Offer => mcp.call_text(
            "work_offer",
            json!({"order": order, "stage": stage, "session": "worker"}),
        ),
        Action::Take => mcp.call_text(
            "work_take",
            json!({"order": order, "stage": stage, "session": "worker"}),
        ),
        Action::Release => mcp.call_text(
            "work_release",
            json!({"order": order, "stage": stage, "session": "worker", "reason": "退回重做"}),
        ),
        Action::MarkDone => mcp.call_text("work_done", json!({"order": order, "stage": stage})),
        Action::Prove => mcp.call_text("work_prove", json!({"order": order, "stage": stage})),
        Action::Accept => mcp.call_text(
            "work_accept",
            json!({"order": order, "stage": stage, "session": "verifier"}),
        ),
        Action::Archive => mcp.call_text(
            "work_archive",
            json!({"order": order, "stage": stage, "session": "verifier"}),
        ),
        Action::Settle => mcp.call_text(
            "work_settle",
            json!({"order": order, "stage": stage, "session": "verifier"}),
        ),
        Action::Retract => mcp.call_text("work_retract", json!({"order": order, "stage": stage})),
    }
}

fn offer_take_worker(mcp: &mut Mcp, order: &str, stage: &str) {
    let offered = mcp.call_text(
        "work_offer",
        json!({"order": order, "stage": stage, "session": "worker"}),
    );
    assert_eq!(offered, "ok", "offer {order}:{stage}");
    let taken = mcp.call_text(
        "work_take",
        json!({"order": order, "stage": stage, "session": "worker"}),
    );
    assert!(
        taken.starts_with("taken attempt="),
        "take {order}:{stage}: {taken}"
    );
}

fn prove_and_wait_handed_in(mcp: &mut Mcp, order: &str, stage: &str) {
    let proving = mcp.call_text("work_prove", json!({"order": order, "stage": stage}));
    assert!(
        proving.contains("背景"),
        "prove start {order}:{stage}: {proving}"
    );
    let status = mcp.wait_for_stage_state(order, stage, "handed_in", PROVE_TIMEOUT);
    assert!(
        status.contains("handed_in"),
        "prove handed in {order}:{stage}: {status}"
    );
}

fn prepare_state(mcp: &mut Mcp, order: &str, stage: &str, state: StageState) {
    match state {
        StageState::Absent => {}
        StageState::Blocked => {
            let dep_plan = mcp.call_text(
                "work_plan",
                plan_args(
                    order,
                    "dep",
                    Vec::new(),
                    Vec::new(),
                    "true",
                    "deliverable.txt",
                ),
            );
            assert_eq!(dep_plan, "ok", "prepare blocked dep {order}");
            let blocked_plan = mcp.call_text(
                "work_plan",
                plan_args(
                    order,
                    stage,
                    vec!["dep".to_string()],
                    Vec::new(),
                    "true",
                    "deliverable.txt",
                ),
            );
            assert_eq!(blocked_plan, "ok", "prepare blocked stage {order}");
        }
        StageState::Done => {
            let planned = mcp.call_text("work_plan", verdict_plan_args(order, stage));
            assert_eq!(planned, "ok", "prepare done verdict plan {order}:{stage}");
            offer_take_worker(mcp, order, stage);
            prove_and_wait_handed_in(mcp, order, stage);
            let accepted = mcp.call_text(
                "work_accept",
                json!({"order": order, "stage": stage, "session": "verifier"}),
            );
            assert_eq!(accepted, "ok", "prepare done accept {order}:{stage}");
            let archived_try = mcp.call_text(
                "work_archive",
                json!({"order": order, "stage": stage, "session": "verifier"}),
            );
            assert!(
                archived_try.contains("缺回饋宣告"),
                "prepare done archive refusal {order}:{stage}: {archived_try}"
            );
            assert_status_state(mcp, order, stage, "done");
        }
        _ => {
            let planned = mcp.call_text(
                "work_plan",
                plan_args(
                    order,
                    stage,
                    Vec::new(),
                    Vec::new(),
                    "true",
                    "deliverable.txt",
                ),
            );
            assert_eq!(planned, "ok", "prepare plan {order}:{stage}");
            if state == StageState::Ready {
                return;
            }
            let offered = mcp.call_text(
                "work_offer",
                json!({"order": order, "stage": stage, "session": "worker"}),
            );
            assert_eq!(offered, "ok", "prepare offer {order}:{stage}");
            if state == StageState::Offered {
                return;
            }
            let taken = mcp.call_text(
                "work_take",
                json!({"order": order, "stage": stage, "session": "worker"}),
            );
            assert!(
                taken.starts_with("taken attempt="),
                "prepare take {order}:{stage}: {taken}"
            );
            if state == StageState::Taken {
                return;
            }
            prove_and_wait_handed_in(mcp, order, stage);
            if state == StageState::HandedIn {
                return;
            }
            let accepted = mcp.call_text(
                "work_accept",
                json!({"order": order, "stage": stage, "session": "verifier"}),
            );
            assert_eq!(accepted, "ok", "prepare accept {order}:{stage}");
            if state == StageState::Merging {
                return;
            }
            let archived = mcp.call_text(
                "work_archive",
                json!({"order": order, "stage": stage, "session": "verifier"}),
            );
            assert_eq!(archived, "ok", "prepare archive {order}:{stage}");
            if state == StageState::Archived {
                return;
            }
            panic!("unsupported prepare state {state:?}");
        }
    }
}

fn warm_sessions(mcp: &mut Mcp) {
    let order = "warmup";
    let planned = mcp.call_text(
        "work_plan",
        plan_args(
            order,
            "warm",
            Vec::new(),
            Vec::new(),
            "true",
            "deliverable.txt",
        ),
    );
    assert_eq!(planned, "ok", "warmup plan");
    let offered = mcp.call_text(
        "work_offer",
        json!({"order": order, "stage": "warm", "session": "worker"}),
    );
    assert_eq!(offered, "ok", "warmup offer");
    let taken = mcp.call_text(
        "work_take",
        json!({"order": order, "stage": "warm", "session": "worker"}),
    );
    assert!(taken.starts_with("taken attempt="), "warmup take: {taken}");
    let settled = mcp.call_text(
        "work_settle",
        json!({"order": order, "stage": "warm", "session": "verifier"}),
    );
    assert_eq!(settled, "ok", "warmup settle");
    let status = mcp.status(order);
    assert_eq!(
        status_stage_state(&status, "warm").as_deref(),
        Some("archived"),
        "warmup archived: {status}"
    );
}

fn run_matrix_states(states: &[StageState]) {
    let root = TempRoot::new("usage-matrix");
    let project = root.path().join("work");
    std::fs::create_dir_all(&project).expect("create work dir");
    let engine_dir = project.join(".work-system-rust");
    let projects_file = root.path().join("projects.json");
    let mut mcp = Mcp::spawn(&engine_dir, &project, &projects_file);
    warm_sessions(&mut mcp);

    for &state in states {
        if state == StageState::Archived {
            let checkpointed = mcp.call_text("work_checkpoint", json!({}));
            assert_eq!(
                checkpointed, "ok",
                "matrix checkpoint before archived state"
            );
        }
        for action in ALL_ACTIONS {
            let order = format!("m-{}-{}", state.name(), action.name());
            let context = format!("{order} state={} action={}", state.name(), action.name());
            prepare_state(&mut mcp, &order, "st", state);
            let before_status = mcp.status(&order);
            let before_state = status_stage_state(&before_status, "st");
            let expected_initial = if state == StageState::Absent {
                None
            } else {
                Some(state.name())
            };
            assert_eq!(
                before_state.as_deref(),
                expected_initial,
                "{context}: initial state; status: {before_status}"
            );
            let before_line = status_stage_line(&before_status, "st");
            let response = run_action(&mut mcp, &order, "st", action);
            let (outcome, next_state) = model_step(state, action);
            assert_outcome(&outcome, &response, &context);
            if matches!(outcome, ExpectedOutcome::Proved) {
                let status = mcp.wait_for_stage_state(&order, "st", "handed_in", PROVE_TIMEOUT);
                assert!(
                    status.contains("handed_in"),
                    "{context}: handed in: {status}"
                );
            }
            let after_status = mcp.status(&order);
            if matches!(outcome, ExpectedOutcome::Refused(_)) {
                assert_eq!(
                    status_stage_line(&after_status, "st"),
                    before_line,
                    "{context}: refusal must leave stage line unchanged; status: {after_status}"
                );
            }
            let after_state = status_stage_state(&after_status, "st");
            let expected_final = if next_state == StageState::Absent {
                None
            } else {
                Some(next_state.name())
            };
            assert_eq!(
                after_state.as_deref(),
                expected_final,
                "{context}: final state; status: {after_status}"
            );
            assert!(
                !response.contains("panicked"),
                "{context}: server panic text: {response}"
            );
        }
    }
    let alive = mcp.rpc("tools/list", json!({}));
    assert!(
        alive.get("result").is_some(),
        "server still answers tools/list after matrix: {alive}"
    );
}

#[test]
fn stage_lifecycle_matrix_ready_states() {
    run_matrix_states(&[
        StageState::Absent,
        StageState::Ready,
        StageState::Blocked,
        StageState::Offered,
        StageState::Taken,
    ]);
}

#[test]
fn stage_lifecycle_matrix_handed_and_merging_states() {
    run_matrix_states(&[StageState::HandedIn, StageState::Merging]);
}

#[test]
fn stage_lifecycle_matrix_done_state() {
    run_matrix_states(&[StageState::Done]);
}

#[test]
fn stage_lifecycle_matrix_archived_state() {
    run_matrix_states(&[StageState::Archived]);
}

fn run_sequence_case(mcp: &mut Mcp, index: &mut usize, actions: &[Action]) {
    let order = format!("seq-{}", *index);
    *index += 1;
    let planned = mcp.call_text(
        "work_plan",
        plan_args(
            &order,
            "st",
            Vec::new(),
            Vec::new(),
            "true",
            "deliverable.txt",
        ),
    );
    assert_eq!(planned, "ok", "sequence {order} plan");
    let status = mcp.status(&order);
    assert_eq!(
        status_stage_state(&status, "st").as_deref(),
        Some("ready"),
        "sequence {order} initial ready: {status}"
    );
    let mut state = StageState::Ready;
    for (step_index, action) in actions.iter().copied().enumerate() {
        let (expected, next_state) = model_step(state, action);
        let context = format!(
            "{order} step {step_index} {} --{}-->",
            state.name(),
            action.name()
        );
        let response = run_action(mcp, &order, "st", action);
        assert_outcome(&expected, &response, &context);
        if matches!(expected, ExpectedOutcome::Proved) {
            let handed = mcp.wait_for_stage_state(&order, "st", "handed_in", PROVE_TIMEOUT);
            assert!(
                handed.contains("handed_in"),
                "{context}: handed in: {handed}"
            );
        }
        state = next_state;
        let status = mcp.status(&order);
        let actual = status_stage_state(&status, "st");
        if state == StageState::Absent {
            assert_eq!(
                actual, None,
                "{context}: expected stage absent; status: {status}"
            );
        } else {
            assert_eq!(
                actual.as_deref(),
                Some(state.name()),
                "{context}: expected {}; status: {status}",
                state.name()
            );
        }
    }
    let last = *actions.last().expect("sequence has at least one action");
    let (replay_expected, replay_next) = model_step(state, last);
    assert_eq!(
        replay_next, state,
        "{order}: resend of last action must not advance model state"
    );
    let seq_before = mcp.observe_seq(&order);
    let replay_response = run_action(mcp, &order, "st", last);
    let replay_context = format!("{order} resend {} at {}", last.name(), state.name());
    assert_outcome(&replay_expected, &replay_response, &replay_context);
    let status_after = mcp.status(&order);
    let actual_after = status_stage_state(&status_after, "st");
    if state == StageState::Absent {
        assert_eq!(
            actual_after, None,
            "{replay_context}: resend must keep stage absent; status: {status_after}"
        );
    } else {
        assert_eq!(
            actual_after.as_deref(),
            Some(state.name()),
            "{replay_context}: resend must not change state; status: {status_after}"
        );
    }
    assert_eq!(
        mcp.observe_seq(&order),
        seq_before,
        "{replay_context}: resend must not append journal records"
    );
}

#[test]
fn bounded_action_sequences_and_resend_noop() {
    let root = TempRoot::new("usage-sequences");
    let project = root.path().join("work");
    std::fs::create_dir_all(&project).expect("create work dir");
    let engine_dir = project.join(".work-system-rust");
    let projects_file = root.path().join("projects.json");
    let mut mcp = Mcp::spawn(&engine_dir, &project, &projects_file);
    warm_sessions(&mut mcp);
    let mut index = 0usize;
    for action in SEQUENCE_ALPHABET {
        run_sequence_case(&mut mcp, &mut index, &[action]);
    }
    for first in SEQUENCE_ALPHABET {
        for second in SEQUENCE_ALPHABET {
            run_sequence_case(&mut mcp, &mut index, &[first, second]);
        }
    }
    let checkpointed = mcp.call_text("work_checkpoint", json!({}));
    assert_eq!(
        checkpointed, "ok",
        "sequence checkpoint before reachable walks"
    );
    let reachable_sequences: &[&[Action]] = &[
        &[Action::Offer, Action::Release],
        &[Action::Offer, Action::Take, Action::Release],
        &[Action::Offer, Action::Take, Action::Prove],
        &[
            Action::Offer,
            Action::Take,
            Action::Prove,
            Action::Accept,
            Action::Archive,
        ],
        &[Action::Offer, Action::Take, Action::Prove, Action::Archive],
        &[Action::Offer, Action::Take, Action::Prove, Action::Settle],
        &[Action::Offer, Action::Take, Action::Settle],
        &[Action::Retract],
    ];
    for sequence in reachable_sequences {
        run_sequence_case(&mut mcp, &mut index, sequence);
    }
    assert_eq!(index, 9 + 9 * 9 + reachable_sequences.len());
}

#[test]
fn real_user_journey_plan_to_archived_with_file_condition() {
    let root = TempRoot::new("usage-journey");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).expect("create project dir");
    let engine_dir = project.join(".work-system-rust");
    let projects_file = root.path().join("projects.json");
    let mut mcp = Mcp::spawn(&engine_dir, &project, &projects_file);
    let order = "user-task-1";
    let stage = "deliver";
    let deliverable = project.join("deliverable.txt");
    assert!(
        !deliverable.exists(),
        "deliverable absent before work starts"
    );

    let classified = mcp.call_text(
        "work_intent_classify",
        json!({
            "said": "a1160001",
            "reading": "使用者要一份 deliverable.txt",
            "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "user-task-req"}]}
        }),
    );
    assert_eq!(classified, "ok", "intent classify");
    let intent_status = mcp.call_text("work_intent_status", json!({"spoken": ["a1160001"]}));
    assert!(
        intent_status.contains("classified=1") && intent_status.contains("nodes=1"),
        "intent status shows classified task: {intent_status}"
    );

    let planned = mcp.call_text(
        "work_plan",
        plan_args(
            order,
            stage,
            Vec::new(),
            vec!["a1160001".to_string()],
            "test -f deliverable.txt",
            "deliverable.txt",
        ),
    );
    assert_eq!(planned, "ok", "plan file condition through MCP");
    assert_status_state(&mut mcp, order, stage, "ready");

    let offered = mcp.call_text(
        "work_offer",
        json!({"order": order, "stage": stage, "session": "engineer-alice"}),
    );
    assert_eq!(offered, "ok", "offer to engineer");
    assert_status_state(&mut mcp, order, stage, "offered");

    let taken = mcp.call_text(
        "work_take",
        json!({"order": order, "stage": stage, "session": "engineer-alice"}),
    );
    assert!(
        taken.starts_with("taken attempt=1 meta="),
        "take by engineer: {taken}"
    );
    let meta_text = taken.split("meta=").nth(1).expect("take meta payload");
    let meta: serde_json::Value = serde_json::from_str(meta_text).expect("take meta is json");
    assert_eq!(meta["order"].as_str(), Some(order));
    assert_eq!(meta["stage"].as_str(), Some(stage));
    assert_eq!(meta["owner"].as_str(), Some("engineer-alice"));
    assert_eq!(meta["attempt"].as_u64(), Some(1));
    assert_status_state(&mut mcp, order, stage, "taken");

    std::fs::write(&deliverable, "hello from usage simulation\n")
        .expect("engineer writes deliverable");
    assert_eq!(
        std::fs::read_to_string(&deliverable).expect("read deliverable"),
        "hello from usage simulation\n"
    );

    let proving = mcp.call_text("work_prove", json!({"order": order, "stage": stage}));
    assert!(
        proving.contains("背景"),
        "prove starts in background: {proving}"
    );
    let handed = mcp.wait_for_stage_state(order, stage, "handed_in", PROVE_TIMEOUT);
    assert!(
        handed.contains("deliver handed_in"),
        "condition passes real file check: {handed}"
    );
    assert!(
        deliverable.is_file(),
        "deliverable still exists after prove"
    );

    let self_accept = mcp.call_text(
        "work_accept",
        json!({"order": order, "stage": stage, "session": "engineer-alice"}),
    );
    assert!(
        self_accept.contains("不能自己驗收"),
        "engineer cannot self-accept: {self_accept}"
    );
    assert_status_state(&mut mcp, order, stage, "handed_in");

    let accepted = mcp.call_text(
        "work_accept",
        json!({"order": order, "stage": stage, "session": "verifier-bob"}),
    );
    assert_eq!(accepted, "ok", "different verifier accepts");
    assert_status_state(&mut mcp, order, stage, "merging");

    let archived = mcp.call_text(
        "work_archive",
        json!({"order": order, "stage": stage, "session": "verifier-bob"}),
    );
    assert_eq!(archived, "ok", "verifier archives");
    let final_status = mcp.status(order);
    assert_eq!(
        status_stage_state(&final_status, stage).as_deref(),
        Some("archived"),
        "final board archived: {final_status}"
    );
    assert!(
        final_status.contains("deliver archived"),
        "archived stage visible: {final_status}"
    );
    assert!(deliverable.is_file(), "deliverable remains on disk");
    assert_eq!(
        std::fs::read_to_string(&deliverable).expect("read final deliverable"),
        "hello from usage simulation\n"
    );

    let journal_path = engine_dir.join("journal.log");
    let journal = std::fs::read_to_string(&journal_path).expect("journal.log exists");
    assert!(!journal.is_empty(), "journal.log non-empty");
    assert!(
        journal.contains(order),
        "journal holds order records: {journal}"
    );
    assert!(
        journal.contains("ArchiveStage"),
        "journal holds archive command: {journal}"
    );
    let checkpointed = mcp.call_text("work_checkpoint", json!({}));
    assert_eq!(checkpointed, "ok", "checkpoint writes engine snapshot");
    let checkpoint_path = engine_dir.join("checkpoint.json");
    let checkpoint = std::fs::read_to_string(&checkpoint_path).expect("checkpoint.json exists");
    assert!(!checkpoint.is_empty(), "checkpoint.json non-empty");
    assert!(
        checkpoint.contains(order),
        "checkpoint holds archived order: {checkpoint}"
    );
    drop(mcp);

    let mut recovered = Mcp::spawn(&engine_dir, &project, &projects_file);
    let recovered_status = recovered.status(order);
    assert_eq!(
        status_stage_state(&recovered_status, stage).as_deref(),
        Some("archived"),
        "fresh process recovers archived stage: {recovered_status}"
    );
    assert!(
        recovered_status.contains("deliver archived"),
        "recovered archive visible: {recovered_status}"
    );
    drop(recovered);
}

#[test]
fn prove_failure_then_fix_recovers_and_unoffered_take_is_refused() {
    let root = TempRoot::new("usage-recovery");
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).expect("create project dir");
    let engine_dir = project.join(".work-system-rust");
    let projects_file = root.path().join("projects.json");
    let mut mcp = Mcp::spawn(&engine_dir, &project, &projects_file);

    let unoffered_order = "user-unoffered";
    let unoffered_plan = mcp.call_text(
        "work_plan",
        plan_args(
            unoffered_order,
            "unoffered",
            Vec::new(),
            Vec::new(),
            "true",
            "deliverable.txt",
        ),
    );
    assert_eq!(unoffered_plan, "ok", "plan unoffered order");
    let refused_take = mcp.call_text(
        "work_take",
        json!({"order": unoffered_order, "stage": "unoffered", "session": "rogue-worker"}),
    );
    assert!(
        refused_take.contains("不能接"),
        "take without offer refused: {refused_take}"
    );
    assert_status_state(&mut mcp, unoffered_order, "unoffered", "ready");

    let order = "user-fail-recover";
    let stage = "deliver";
    let file_name = "recovery-deliver.txt";
    let file_path = project.join(file_name);
    assert!(!file_path.exists(), "recovery file absent initially");
    let planned = mcp.call_text(
        "work_plan",
        plan_args(
            order,
            stage,
            Vec::new(),
            Vec::new(),
            &format!("test -f {file_name}"),
            file_name,
        ),
    );
    assert_eq!(planned, "ok", "plan recovery order with file condition");
    assert_status_state(&mut mcp, order, stage, "ready");
    let offered = mcp.call_text(
        "work_offer",
        json!({"order": order, "stage": stage, "session": "engineer-cat"}),
    );
    assert_eq!(offered, "ok", "offer recovery job");
    let taken = mcp.call_text(
        "work_take",
        json!({"order": order, "stage": stage, "session": "engineer-cat"}),
    );
    assert!(
        taken.starts_with("taken attempt=1 meta="),
        "take recovery job: {taken}"
    );

    let first_prove = mcp.call_text("work_prove", json!({"order": order, "stage": stage}));
    assert!(
        first_prove.contains("背景"),
        "first prove starts: {first_prove}"
    );
    let error_observe = mcp.wait_for_observe_contains(order, "kind=condition", PROVE_TIMEOUT);
    assert!(
        error_observe.contains("prove failed"),
        "failed prove visible through observe: {error_observe}"
    );
    assert!(
        error_observe.contains("c-file"),
        "failed condition named: {error_observe}"
    );
    let after_failure = mcp.status(order);
    assert_eq!(
        status_stage_state(&after_failure, stage).as_deref(),
        Some("taken"),
        "failed prove leaves stage taken: {after_failure}"
    );
    assert!(
        !after_failure.contains("handed_in"),
        "failed prove does not hand in: {after_failure}"
    );
    assert!(!file_path.exists(), "failed condition leaves no artifact");

    std::fs::write(&file_path, "fixed by engineer\n").expect("engineer fixes deliverable");
    assert_eq!(
        std::fs::read_to_string(&file_path).expect("read fixed file"),
        "fixed by engineer\n"
    );
    let second_prove = mcp.call_text("work_prove", json!({"order": order, "stage": stage}));
    assert!(
        second_prove.contains("背景"),
        "second prove starts: {second_prove}"
    );
    let handed = mcp.wait_for_stage_state(order, stage, "handed_in", PROVE_TIMEOUT);
    assert!(
        handed.contains("handed_in"),
        "fixed file proves successfully: {handed}"
    );
    let recovered_observe = mcp.observe_text(order);
    assert!(
        !recovered_observe.contains("prove failed"),
        "successful prove clears failure: {recovered_observe}"
    );
    let accepted = mcp.call_text(
        "work_accept",
        json!({"order": order, "stage": stage, "session": "verifier-cat"}),
    );
    assert_eq!(accepted, "ok", "accept recovered job");
    assert_status_state(&mut mcp, order, stage, "merging");
    let archived = mcp.call_text(
        "work_archive",
        json!({"order": order, "stage": stage, "session": "verifier-cat"}),
    );
    assert_eq!(archived, "ok", "archive recovered job");
    assert_status_state(&mut mcp, order, stage, "archived");
    assert!(
        file_path.is_file(),
        "fixed deliverable remains after archive"
    );
}

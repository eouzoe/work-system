//! A6 correct-task baseline (order 263, T6): legal contracts pass the
//! full mounted flow, evidence hashes recompute, journal replay is
//! consistent, reject->rework succeeds, and one real-binary MCP
//! usage-simulation scenario runs end to end.

mod common;

use common::{job, tempdir};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

use work_system_rust::contract::mvp::{
    MvpAcceptance, MvpContract, MvpRequirement, MvpTask, SourceRef, contract_digest,
};
use work_system_rust::contract::verdict::sha256_hex;
use work_system_rust::engine::{Command, Engine, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::intent::{Event, Kind, Link, Verdict};

const ORDER: &str = "900";
const SAID: &str = "aaaa2631";

fn classify(engine: &mut Engine) {
    let event = Event::Classified {
        at: String::new(),
        by: "mvp-correct".into(),
        reading: "correct baseline".into(),
        said: SAID.into(),
        verdict: Verdict::Links {
            items: vec![Link::Opens {
                kind: Kind::Requirement,
                node: "correct-req".into(),
            }],
        },
        session: None,
    };
    assert!(engine.apply_intent(event).expect("apply").is_none());
}

fn two_acc_contract() -> MvpContract {
    MvpContract {
        sources: vec![SourceRef::said(SAID)],
        intent_statement: "correct baseline".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "both outputs".into(),
            source_refs: vec![SourceRef::said(SAID)],
            acceptance_ids: vec!["a1".into(), "a2".into()],
        }],
        acceptances: vec![
            MvpAcceptance::command("a1", "printf one > one.txt"),
            MvpAcceptance::command("a2", "printf two > two.txt && grep -q two two.txt"),
        ],
        tasks: vec![
            MvpTask {
                id: "t1".into(),
                requirement_ids: vec!["r1".into()],
                acceptance_ids: vec!["a1".into()],
                deps: vec![],
            },
            MvpTask {
                id: "t2".into(),
                requirement_ids: vec!["r1".into()],
                acceptance_ids: vec!["a2".into()],
                deps: vec!["t1".into()],
            },
        ],
    }
}

fn setup(tag: &str, c: MvpContract) -> (Engine, PathBuf, PathBuf) {
    let base = tempdir(tag);
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let engine_dir = base.join(".work-system-rust");
    let mut engine = Engine::open_no_sync(&engine_dir, 1_000_000_000).unwrap();
    classify(&mut engine);
    let planned = engine
        .send(job(
            ORDER,
            "p1",
            Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "printf done".into(),
                outcome: "deliver".into(),
                said: vec![SAID.into()],
                mvp_contract: Some(c),
                ..Default::default()
            }),
        ))
        .expect("plan send");
    assert!(planned.is_none(), "plan: {planned:?}");
    let r = engine
        .send(job(
            ORDER,
            "o1",
            Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "worker".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        ))
        .expect("offer send");
    assert!(r.is_none(), "offer: {r:?}");
    let r = engine
        .send(job(
            ORDER,
            "t1",
            Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "worker".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: Some(ws.to_string_lossy().to_string()),
            }),
        ))
        .expect("take send");
    assert!(r.is_none(), "take: {r:?}");
    (engine, base, ws)
}

fn board(engine: &mut Engine) -> std::sync::Arc<BTreeMap<String, work_system_rust::model::Task>> {
    engine.board(ORDER)
}

#[test]
fn multi_acceptance_flow_hashes_and_replay() {
    let c = two_acc_contract();
    let digest = contract_digest(&c);
    let (mut engine, base, ws) = setup("mvp-correct-multi", c);
    let proved = engine.prove_and_done(ORDER, "s1").expect("prove");
    assert!(proved.is_none(), "prove: {proved:?}");
    assert!(ws.join("one.txt").is_file() && ws.join("two.txt").is_file());
    {
        let b = board(&mut engine);
        let t = &b["s1"];
        assert_eq!(t.state.as_str(), "handed_in");
        assert_eq!(t.mvp_digest, digest);
        let ev = t
            .quality
            .as_ref()
            .and_then(|q| q.mvp_evidence.clone())
            .expect("evidence");
        assert_eq!(ev.entries.len(), 2);
        for e in &ev.entries {
            assert_eq!(e.exit_code, 0, "{}: {}", e.aid, e.stdout);
            assert_eq!(
                sha256_hex(e.stdout.as_bytes()),
                e.stdout_sha256,
                "hash recompute {}",
                e.aid
            );
        }
        let aids: Vec<&str> = ev.entries.iter().map(|e| e.aid.as_str()).collect();
        assert_eq!(aids, vec!["a1", "a2"]);
    }
    engine.register_session_signer("judge-1", [42u8; 32]);
    assert!(
        engine
            .settle_as(ORDER, "s1", "judge-1")
            .expect("settle")
            .is_none()
    );
    assert_eq!(board(&mut engine)["s1"].state.as_str(), "archived");
    let engine_dir = base.join(".work-system-rust");
    engine.close().expect("close");
    drop(engine);
    let mut reopened = (0..50)
        .find_map(|_| match Engine::open_no_sync(&engine_dir, 1_000_000_000) {
            Ok(e) => Some(e),
            Err(_) => {
                std::thread::sleep(Duration::from_millis(100));
                None
            }
        })
        .expect("reopen");
    let b = reopened.board(ORDER);
    assert_eq!(b["s1"].state.as_str(), "archived");
    assert_eq!(b["s1"].mvp_digest, digest, "replay keeps digest");
    assert!(
        b["s1"]
            .quality
            .as_ref()
            .and_then(|q| q.mvp_evidence.clone())
            .is_some()
    );
    let _ = reopened.close();
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn reject_then_rework_succeeds() {
    let mut c = two_acc_contract();
    c.acceptances = vec![MvpAcceptance::command(
        "a1",
        "test -f ready.txt && printf ok",
    )];
    c.requirements[0].acceptance_ids = vec!["a1".into()];
    c.tasks = vec![MvpTask {
        id: "t1".into(),
        requirement_ids: vec!["r1".into()],
        acceptance_ids: vec!["a1".into()],
        deps: vec![],
    }];
    let (mut engine, base, ws) = setup("mvp-correct-rework", c);
    let first = engine.prove_and_done(ORDER, "s1").expect("prove 1");
    assert!(
        first
            .expect("first prove must reject")
            .contains("MVP verdict REJECT")
    );
    assert_eq!(board(&mut engine)["s1"].state.as_str(), "taken");
    std::fs::write(ws.join("ready.txt"), "ready").unwrap();
    let second = engine.prove_and_done(ORDER, "s1").expect("prove 2");
    assert!(second.is_none(), "rework prove: {second:?}");
    assert_eq!(board(&mut engine)["s1"].state.as_str(), "handed_in");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&base);
}

// ---- Real-binary MCP usage simulation (one compact scenario) ----

fn binary_path() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_work-system-rust") {
        return PathBuf::from(p);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/work-system-rust")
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
            json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "mvp-correct", "version": "0"}}),
        );
        assert!(init.get("result").is_some(), "initialize: {init}");
        mcp.send_line(
            json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
        );
        mcp
    }
    fn send_line(&mut self, value: serde_json::Value) {
        writeln!(self.stdin, "{value}").unwrap();
        self.stdin.flush().unwrap();
    }
    fn rpc(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send_line(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "server closed"
            );
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim())
                && v.get("id").and_then(|x| x.as_i64()) == Some(id)
            {
                return v;
            }
        }
    }
    fn call_text(&mut self, name: &str, arguments: serde_json::Value) -> String {
        let response = self.rpc("tools/call", json!({"name": name, "arguments": arguments}));
        let result = response
            .get("result")
            .unwrap_or_else(|| panic!("{name}: {response}"));
        assert_ne!(
            result.get("isError"),
            Some(&serde_json::Value::Bool(true)),
            "{name}: {response}"
        );
        result["content"][0]["text"].as_str().unwrap().to_string()
    }
}

#[test]
fn mcp_real_binary_usage_simulation() {
    let base = tempdir("mvp-correct-mcp");
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let mut mcp = Mcp::spawn(
        &base.join(".work-system-rust"),
        &ws,
        &base.join("projects.json"),
    );
    let said = "ffff2633";
    assert_eq!(
        mcp.call_text(
            "work_intent_classify",
            json!({"said": said, "reading": "correct via MCP", "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": "correct-mcp"}]}})
        ),
        "ok"
    );
    let planned = mcp.call_text(
        "work_plan",
        json!({
            "order": "mc1", "stage": "s1", "line": "feature", "run": "printf done",
            "outcome": "deliver", "needs": [], "said": [said],
            "conditions": [{"id": "c1", "kind": "example", "run": "printf done"}],
            "deliverables": [{"path": "out.txt", "conditions": ["c1"]}],
            "changeDefs": [{"title": "deliver", "conditions": ["c1"]}],
            "mvpContract": {
                "sources": [{"kind": "said", "ref": said}],
                "intentStatement": "correct via MCP", "confirmed": true, "ambiguities": [],
                "requirements": [{"id": "r1", "statement": "works", "sourceRefs": [{"kind": "said", "ref": said}], "acceptanceIds": ["a1"]}],
                "acceptances": [{"id": "a1", "kind": {"kind": "command", "run": "printf mvp-ok > out.txt && grep -q mvp-ok out.txt"}, "desc": ""}],
                "tasks": [{"id": "t1", "requirementIds": ["r1"], "acceptanceIds": ["a1"], "deps": []}]
            }
        }),
    );
    assert_eq!(planned, "ok", "plan: {planned}");
    assert_eq!(
        mcp.call_text(
            "work_offer",
            json!({"order": "mc1", "stage": "s1", "session": "worker"})
        ),
        "ok"
    );
    let taken = mcp.call_text(
        "work_take",
        json!({"order": "mc1", "stage": "s1", "session": "worker", "workspace": ws.to_string_lossy()}),
    );
    assert!(taken.starts_with("taken"), "take: {taken}");
    // Synchronous mounted settle: prove -> verdict -> accept -> archive.
    let settled = mcp.call_text(
        "work_settle",
        json!({"order": "mc1", "stage": "s1", "session": "verifier"}),
    );
    assert_eq!(settled, "ok", "settle: {settled}");
    let status = mcp.call_text("work_status", json!({"order": "mc1"}));
    assert!(status.contains("archived"), "status archived: {status}");
    assert!(ws.join("out.txt").is_file());
    let _checks = Instant::now();
    drop(mcp);
    let _ = std::fs::remove_dir_all(&base);
}

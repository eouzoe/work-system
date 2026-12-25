//! T10 dogfood driver (order 263): runs 5 real repo tasks through the
//! mounted MCP path (real binary, stdio) against an independent
//! dogfood engine dir, collects journal/checkpoint evidence, and
//! writes dev-archive/design/mvp-dogfood-data.jsonl.
//!
//! Usage: cargo run --locked --example mvp_dogfood -- <dogfood_base> <repo_root> <out_jsonl>
//! Defaults: /tmp/opencode/mvp-dogfood-263, CARGO_MANIFEST_DIR,
//! <repo>/dev-archive/design/mvp-dogfood-data.jsonl

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

use work_system_rust::contract::mvp::{
    DogfoodRecord, MvpContract, MvpEvidenceEntry, SourceRef, contract_digest,
};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    calls: u64,
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Mcp {
    fn spawn(engine_dir: &Path, cwd: &Path, projects_file: &Path, binary: &Path) -> Self {
        let mut child = ProcessCommand::new(binary)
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
            calls: 0,
        };
        let init = mcp.rpc(
            "initialize",
            json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "mvp-dogfood-driver", "version": "0"}}),
        );
        assert!(init.get("result").is_some(), "initialize: {init}");
        mcp.send_line(
            json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
        );
        mcp
    }
    fn send_line(&mut self, value: Value) {
        writeln!(self.stdin, "{value}").unwrap();
        self.stdin.flush().unwrap();
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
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
            if let Ok(v) = serde_json::from_str::<Value>(line.trim())
                && v.get("id").and_then(|x| x.as_i64()) == Some(id)
            {
                return v;
            }
        }
    }
    fn call_text(&mut self, name: &str, arguments: Value) -> String {
        self.calls += 1;
        let response = self.rpc("tools/call", json!({"name": name, "arguments": arguments}));
        let result = response
            .get("result")
            .unwrap_or_else(|| panic!("{name} answered: {response}"));
        assert_ne!(
            result.get("isError"),
            Some(&Value::Bool(true)),
            "{name} isError: {response}"
        );
        result["content"][0]["text"]
            .as_str()
            .expect("text")
            .to_string()
    }
    fn status(&mut self, order: &str) -> String {
        self.call_text("work_status", json!({"order": order}))
    }
    fn wait_state(&mut self, order: &str, stage: &str, expected: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(600);
        loop {
            let status = self.status(order);
            if stage_state(&status, stage).as_deref() == Some(expected) {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "timeout {order}:{stage}={expected}; last {status}"
            );
            std::thread::sleep(Duration::from_millis(200));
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

fn contract_json(said: &str, run: &str) -> Value {
    json!({
        "sources": [{"kind": "said", "ref": said}],
        "intentStatement": "263 dogfood real task",
        "confirmed": true,
        "ambiguities": [],
        "requirements": [{
            "id": "r1", "statement": "real repo task acceptance passes",
            "sourceRefs": [{"kind": "said", "ref": said}],
            "acceptanceIds": ["a1"]
        }],
        "acceptances": [{"id": "a1", "kind": {"kind": "command", "run": run}, "desc": "real acceptance"}],
        "tasks": [{"id": "t1", "requirementIds": ["r1"], "acceptanceIds": ["a1"], "deps": []}]
    })
}

fn find_stage_evidence(value: &Value, stage: &str) -> Option<(String, Vec<MvpEvidenceEntry>)> {
    match value {
        Value::Object(map) => {
            if map.get("id").and_then(|v| v.as_str()) == Some(stage)
                && let (Some(digest), Some(ev)) = (
                    map.get("mvp_digest").and_then(|v| v.as_str()),
                    map.get("quality").and_then(|q| q.get("mvp_evidence")),
                )
                && let Ok(entries) =
                    serde_json::from_value::<Vec<MvpEvidenceEntry>>(ev.get("entries")?.clone())
            {
                return Some((digest.to_string(), entries));
            }
            map.values().find_map(|v| find_stage_evidence(v, stage))
        }
        Value::Array(items) => items.iter().find_map(|v| find_stage_evidence(v, stage)),
        _ => None,
    }
}

fn read_evidence(engine_dir: &Path, stage: &str) -> (String, Vec<MvpEvidenceEntry>) {
    // Checkpoint is the materialized board; journal is the truth.
    // Search checkpoint first, then raw journal files.
    let checkpoint = engine_dir.join("checkpoint.json");
    if let Ok(text) = std::fs::read_to_string(&checkpoint)
        && let Ok(v) = serde_json::from_str::<Value>(&text)
        && let Some(found) = find_stage_evidence(&v, stage)
    {
        return found;
    }
    for name in ["journal.log", "journal.jsonl", "main.log"] {
        let p = engine_dir.join(name);
        if let Ok(text) = std::fs::read_to_string(&p) {
            for line in text.lines().rev() {
                if let Ok(v) = serde_json::from_str::<Value>(line)
                    && let Some(found) = find_stage_evidence(&v, stage)
                {
                    return found;
                }
            }
        }
    }
    panic!(
        "evidence for stage {stage} not found under {}",
        engine_dir.display()
    );
}

struct TaskSpec {
    task_id: &'static str,
    stage: &'static str,
    said: &'static str,
    run: &'static str,
    work_type: &'static str,
    rework: bool,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let base = PathBuf::from(
        args.get(1)
            .cloned()
            .unwrap_or_else(|| "/tmp/opencode/mvp-dogfood-263".into()),
    );
    let repo = PathBuf::from(
        args.get(2)
            .cloned()
            .unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").to_string()),
    );
    let out_jsonl = PathBuf::from(args.get(3).cloned().unwrap_or_else(|| {
        repo.join("dev-archive/design/mvp-dogfood-data.jsonl")
            .to_string_lossy()
            .into_owned()
    }));
    let binary = repo.join("target/debug/work-system-rust");
    assert!(
        binary.is_file(),
        "product binary missing at {binary:?}; build first (cargo build --locked)"
    );
    let engine_dir = base.join(".work-system-rust");
    std::fs::create_dir_all(&engine_dir).unwrap();
    std::fs::create_dir_all(&base).unwrap();

    // Task 5's acceptance checks the report exists; ensure a real
    // preliminary report is present before its first attempt so the
    // first reject is caused by the acceptance itself, then the
    // driver keeps it (final report is finalized in T10 after data).
    let report_path = repo.join("dev-archive/design/mvp-dogfood-report.md");
    if !report_path.is_file() {
        std::fs::write(
            &report_path,
            "# MVP dogfood report (preliminary, generated during the T10 run)\n\nFinal version is written after data collection; see mvp-dogfood-data.jsonl.\n",
        )
        .expect("write preliminary report");
    }

    let tasks = [
        TaskSpec {
            task_id: "dog1-formal-gate",
            stage: "dog1",
            said: "43b6af1f",
            run: "cargo test --locked --test formal_gate",
            work_type: "formal verification",
            rework: false,
        },
        TaskSpec {
            task_id: "dog2-contract-core",
            stage: "dog2",
            said: "f5b33b99",
            run: "cargo test --locked --test contract_core",
            work_type: "core runner/verdict tests",
            rework: false,
        },
        TaskSpec {
            task_id: "dog3-contract-types",
            stage: "dog3",
            said: "4531cac7",
            run: "cargo test --locked --test contract_types",
            work_type: "type/schema tests",
            rework: false,
        },
        TaskSpec {
            task_id: "dog4-engine-gate",
            stage: "dog4",
            said: "30985328",
            run: "cargo test --locked --test mvp_engine_gate",
            work_type: "engine mount tests",
            rework: false,
        },
        TaskSpec {
            task_id: "dog5-reject-rework",
            stage: "dog5",
            said: "6d1fef3f",
            run: "test -f ready-marker.txt && cargo test --locked --test mvp_correct",
            work_type: "correctness + rework",
            rework: true,
        },
    ];

    let mut mcp = Mcp::spawn(&engine_dir, &repo, &base.join("projects.json"), &binary);
    let order = "dogfood263";
    for spec in &tasks {
        let node = format!("dogfood-{}", spec.said);
        let r = mcp.call_text(
            "work_intent_classify",
            json!({"said": spec.said, "reading": format!("263 dogfood {}", spec.work_type), "verdict": {"_tag": "links", "items": [{"_tag": "opens", "kind": "requirement", "node": node}]}}),
        );
        assert_eq!(r, "ok", "classify {}: {r}", spec.said);
    }

    let mut records: Vec<DogfoodRecord> = Vec::new();
    for spec in &tasks {
        let wall0 = Instant::now();
        let calls0 = mcp.calls;
        let contract = contract_json(spec.said, spec.run);
        let planned = mcp.call_text(
            "work_plan",
            json!({
                "order": order, "stage": spec.stage, "line": "feature", "run": "printf done",
                "outcome": format!("deliver {}", spec.task_id), "needs": [], "said": [spec.said],
                "conditions": [{"id": "c1", "kind": "example", "run": "printf done"}],
                "deliverables": [{"path": "dev-archive/design/mvp-dogfood-data.jsonl", "conditions": ["c1"]}],
                "changeDefs": [{"title": "deliver", "conditions": ["c1"]}],
                "mvpContract": contract
            }),
        );
        assert_eq!(planned, "ok", "plan {}: {planned}", spec.task_id);
        assert_eq!(
            mcp.call_text(
                "work_offer",
                json!({"order": order, "stage": spec.stage, "session": "worker"})
            ),
            "ok"
        );
        let taken = mcp.call_text(
            "work_take",
            json!({"order": order, "stage": spec.stage, "session": "worker", "workspace": repo.to_string_lossy()}),
        );
        assert!(taken.starts_with("taken"), "take {}: {taken}", spec.task_id);

        let mut verdicts: Vec<String> = Vec::new();
        let mut rejection_codes: Vec<String> = Vec::new();
        let mut friction: Vec<String> = Vec::new();
        let mut attempts: u64 = 0;

        if spec.rework {
            // First attempt: ready-marker.txt absent in repo root (if a
            // previous run left one, the driver removes it first).
            let marker = repo.join("ready-marker.txt");
            let _ = std::fs::remove_file(&marker);
            attempts += 1;
            let settled = mcp.call_text(
                "work_settle",
                json!({"order": order, "stage": spec.stage, "session": "verifier"}),
            );
            assert_ne!(settled, "ok", "first dog5 settle must reject: {settled}");
            assert!(
                settled.contains("MVP verdict REJECT"),
                "dog5 reject reason: {settled}"
            );
            verdicts.push("reject".into());
            for token in settled.split(|c: char| !(c.is_ascii_uppercase() || c == '_')) {
                let p = token.trim();
                if p.len() >= 4
                    && !matches!(p, "REJECT" | "ACCEPT" | "MVP")
                    && !rejection_codes.iter().any(|x| x == p)
                {
                    rejection_codes.push(p.to_string());
                }
            }
            if rejection_codes.is_empty() {
                rejection_codes.push("MVP_VERDICT_REJECT".into());
            }
            friction.push(format!("first settle rejected as designed: {settled}"));
            assert_eq!(
                stage_state(&mcp.status(order), spec.stage).as_deref(),
                Some("taken"),
                "rejected settle leaves stage taken"
            );
            // Rework: create the marker the acceptance requires.
            std::fs::write(&marker, "ready for dog5 rework\n").unwrap();
            attempts += 1;
            let settled2 = mcp.call_text(
                "work_settle",
                json!({"order": order, "stage": spec.stage, "session": "verifier"}),
            );
            assert_eq!(settled2, "ok", "dog5 rework settle: {settled2}");
            verdicts.push("accept".into());
            let _ = std::fs::remove_file(&marker);
        } else {
            attempts += 1;
            let proving = mcp.call_text("work_prove", json!({"order": order, "stage": spec.stage}));
            assert!(
                proving.contains("背景"),
                "prove {}: {proving}",
                spec.task_id
            );
            mcp.wait_state(order, spec.stage, "handed_in");
            verdicts.push("accept".into());
            let accepted = mcp.call_text(
                "work_accept",
                json!({"order": order, "stage": spec.stage, "session": "verifier"}),
            );
            assert_eq!(accepted, "ok", "accept {}: {accepted}", spec.task_id);
            let archived = mcp.call_text(
                "work_archive",
                json!({"order": order, "stage": spec.stage, "session": "verifier"}),
            );
            assert_eq!(archived, "ok", "archive {}: {archived}", spec.task_id);
        }
        assert_eq!(
            stage_state(&mcp.status(order), spec.stage).as_deref(),
            Some("archived")
        );

        // Materialize evidence, then read it back from the engine dir.
        assert_eq!(mcp.call_text("work_checkpoint", json!({})), "ok");
        let (digest, entries) = read_evidence(&engine_dir, spec.stage);
        let parsed: MvpContract =
            serde_json::from_value(contract.clone()).expect("contract parses");
        assert_eq!(
            digest,
            contract_digest(&parsed),
            "digest matches for {}",
            spec.task_id
        );
        assert!(!entries.is_empty(), "evidence present for {}", spec.task_id);
        for e in &entries {
            assert_eq!(e.exit_code, 0, "entry {} exit for {}", e.aid, spec.task_id);
        }
        let duration_ms: u64 = entries.iter().map(|e| e.duration_ms).sum();
        let (last_exit, last_sha) = {
            let last = entries.last().unwrap();
            (last.exit_code, last.stdout_sha256.clone())
        };
        records.push(DogfoodRecord {
            task_id: spec.task_id.to_string(),
            sources: vec![SourceRef::said(spec.said)],
            contract_digest: digest,
            attempts,
            verdicts,
            rejection_codes,
            acceptance_runs: entries,
            exit_code: last_exit,
            stdout_sha256: last_sha,
            duration_ms,
            wall_time_ms: wall0.elapsed().as_millis() as u64,
            mcp_call_count: mcp.calls - calls0,
            friction,
            human_confirmation: "user 2026-12-26: execute 263-HANDOFF T10 dogfood".into(),
        });
        println!("dogfood {} done (type={})", spec.task_id, spec.work_type);
    }

    let mut out = String::new();
    for r in &records {
        out.push_str(&serde_json::to_string(r).expect("record json"));
        out.push('\n');
    }
    if let Some(parent) = out_jsonl.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&out_jsonl, &out).expect("write dogfood jsonl");
    println!("wrote {} records to {}", records.len(), out_jsonl.display());
}

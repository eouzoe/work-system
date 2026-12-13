//! Product-native behavior tests, written from scratch inside this
//! repository. They exercise the public library API and the compiled
//! binary only: no external harness, no sibling repositories.
//!
//! Historical note: acceptance evidence used to live as Bun tests in a
//! sibling development harness. That arrangement let the product look
//! verified while it could not verify itself standalone. This suite is
//! the replacement gate: `cargo test` in a fresh clone of this repo.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicU64, Ordering};

use work_system_rust::engine::{Command, CommitCmd, Engine, HandInCmd, Job, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::transitions::TRANSITIONS;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn binary_path() -> PathBuf {
    if let Ok(p) = std::env::var("WS_PRODUCT_BINARY") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().expect("current exe");
    let mut tried: Vec<PathBuf> = Vec::new();
    for anc in exe.ancestors() {
        let cand = anc.join("work-system-rust");
        if cand.is_file() {
            return cand;
        }
        tried.push(cand);
    }
    let manifest_cand = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/work-system-rust");
    if manifest_cand.is_file() {
        return manifest_cand;
    }
    tried.push(manifest_cand);
    panic!("product binary not found; tried: {tried:?}");
}

fn tempdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ws-product-test-{}-{}-{}", std::process::id(), tag, n));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn job(order: &str, command_id: &str, command: Command) -> Job {
    Job {
        command_id: command_id.to_string(),
        command,
        order: order.to_string(),
    }
}

fn planned_engine(dir: &Path) -> Engine {
    let mut engine = Engine::open_no_sync(dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "cargo test".into(),
        outcome: "deliver".into(),
        ..Default::default()
    };
    let offer = OfferCmd {
        stage: "s1".into(),
        session: "sess-1".into(),
        intent: None,
    };
    let take = TakeCmd {
        stage: "s1".into(),
        session: "sess-1".into(),
        attempt: 1,
    };
    let commit = CommitCmd {
        stage: "s1".into(),
        session: "sess-1".into(),
        attempt: 1,
        change: "c1".into(),
    };
    let handin = HandInCmd {
        stage: commit.stage.clone(),
        session: commit.session.clone(),
        attempt: commit.attempt,
        changes: vec![engine.mint_proven(commit.change.clone())],
    };
    for (id, cmd) in [
        ("cmd-plan", Command::Plan(plan)),
        ("cmd-offer", Command::Offer(offer)),
        ("cmd-take", Command::Take(take)),
        ("cmd-commit", Command::Commit(commit)),
        ("cmd-handin", Command::HandIn(handin)),
    ] {
        let result = engine.send(job("900", id, cmd)).expect("send accepted");
        assert!(result.is_none(), "plain lifecycle steps return no reply payload");
    }
    engine
}

fn board_state(engine: &mut Engine, order: &str, stage: &str) -> String {
    let board: std::sync::Arc<BTreeMap<String, work_system_rust::model::Task>> = engine.board(order);
    board
        .get(stage)
        .unwrap_or_else(|| panic!("stage {stage} present on board"))
        .state
        .as_str()
        .to_string()
}

#[test]
fn lifecycle_and_recovery_roundtrip() {
    let dir = tempdir("lifecycle");
    let mut engine = planned_engine(&dir);
    assert_eq!(board_state(&mut engine, "900", "s1"), "handed_in");
    engine.close().expect("close");
    drop(engine);

    let mut reopened = (0..50)
        .find_map(|_| match Engine::open_no_sync(&dir, 1_000_000_000) {
            Ok(engine) => Some(engine),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen after drop releases the segment lock");
    assert_eq!(board_state(&mut reopened, "900", "s1"), "handed_in");
    let _ = reopened.close();
}

#[test]
fn async_prove_hands_in_committed_changes() {
    use work_system_rust::engine::{EngineHandle, Step};

    let dir = tempdir("async-prove");
    let mut handle = EngineHandle::open_no_sync(&dir, 1_000_000_000).expect("open handle");
    let send = |id: &str, cmd: Command| {
        let reply = handle.send(job("900", id, cmd)).expect("send accepted");
        assert!(reply.is_none(), "plain lifecycle steps return no reply payload");
    };
    send(
        "p1",
        Command::Plan(PlanCmd {
            stage: "s1".into(),
            line: "feature".into(),
            run: "true".into(),
            outcome: "deliver".into(),
            ..Default::default()
        }),
    );
    send("o1", Command::Offer(OfferCmd { stage: "s1".into(), session: "sess-1".into(), intent: None }));
    send(
        "t1",
        Command::Take(TakeCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1 }),
    );
    send(
        "c1",
        Command::Commit(CommitCmd {
            stage: "s1".into(),
            session: "sess-1".into(),
            attempt: 1,
            change: "change-1".into(),
        }),
    );

    assert_eq!(handle.next_step("900", "s1"), Some(Step::Prove));
    let ack = handle.prove_step("900", "s1").expect("prove_step accepted");
    assert!(ack.is_some(), "prove_step acks immediately without waiting for the check");

    let landed = (0..50).any(|_| {
        let board = handle.board("900");
        let handed = board.get("s1").map(|t| t.state.as_str()) == Some("handed_in");
        if !handed {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        handed
    });
    assert!(landed, "background proof hands the stage in within five seconds");
    assert_eq!(handle.next_step("900", "s1"), Some(Step::Settle));
    let _ = handle.close();
}

#[test]
fn offer_intent_gate_routes_before_offer() {
    use work_system_rust::router::{AnomalyInput, Clarity, EffectClass};

    let dir = tempdir("offer-intent");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let planned = engine
        .send(job(
            "900",
            "p1",
            Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                ..Default::default()
            }),
        ))
        .expect("send accepted");
    assert!(planned.is_none());

    let rejected = AnomalyInput {
        clarity: Clarity::Clear,
        compensation_known: true,
        credential_ok: true,
        effect_class: EffectClass::B,
        legal: false,
        occurred: false,
        reversible: true,
    };
    let refused = engine
        .send(job(
            "900",
            "o-rejected",
            Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                intent: Some(rejected),
            }),
        ))
        .expect("send accepted");
    let reason = refused.expect("rejected intent refuses the offer");
    assert!(reason.contains("被拒"), "refusal names the intent rejection: {reason}");
    assert_eq!(board_state(&mut engine, "900", "s1"), "ready");

    let proceeded = engine
        .send(job(
            "900",
            "o-proceeded",
            Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                intent: Some(AnomalyInput { legal: true, ..rejected }),
            }),
        ))
        .expect("send accepted");
    assert!(proceeded.is_none(), "proceed intent offers the stage");
    assert_eq!(board_state(&mut engine, "900", "s1"), "offered");
    let _ = engine.close();
}

#[test]
fn archive_is_gated_by_replay_verification() {
    let dir = tempdir("archive-replay");
    let mut engine = planned_engine(&dir);
    assert_eq!(board_state(&mut engine, "900", "s1"), "handed_in");
    let before = engine.verify_replay("900").expect("replay verifies");
    assert!(before.is_none(), "live board replays cleanly before archive: {before:?}");

    let settled = engine.settle("900", "s1").expect("settle accepted");
    assert!(settled.is_none(), "settle archives when replay agrees: {settled:?}");
    assert_eq!(board_state(&mut engine, "900", "s1"), "archived");

    let after = engine.verify_replay("900").expect("replay verifies after archive");
    assert!(after.is_none(), "archived board still replays cleanly: {after:?}");
    let _ = engine.close();
}

#[test]
fn memory_journal_engine_replays_in_memory() {
    let dir = tempdir("memory-journal");
    let mut engine = Engine::open_memory(&dir, 1_000_000_000).expect("open memory engine");
    let planned = engine
        .send(job(
            "900",
            "p1",
            Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                ..Default::default()
            }),
        ))
        .expect("send accepted");
    assert!(planned.is_none());
    assert_eq!(board_state(&mut engine, "900", "s1"), "ready");
    let verified = engine.verify_replay("900").expect("memory replay verifies");
    assert!(verified.is_none(), "memory journal replays to the live board: {verified:?}");
    let _ = engine.close();
}

#[test]
fn replay_journal_binary_agrees_with_library() {
    let dir = tempdir("replay");
    let mut engine = planned_engine(&dir);
    engine.close().expect("close");
    drop(engine);

    let out = ProcessCommand::new(binary_path())
        .args(["replay-journal", dir.to_str().expect("utf8 path"), "900"])
        .output()
        .expect("spawn replay-journal");
    assert!(
        out.status.success(),
        "replay-journal exits zero: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("handed_in"), "replay prints the handed_in state: {stdout}");
}

#[test]
fn tampered_journal_is_not_silently_accepted() {
    let dir = tempdir("tamper");
    let mut engine = planned_engine(&dir);
    engine.close().expect("close");

    // Fresh dirs use FileJournal now; the checkpoint is the
    // sealed state, so tampering with it must be caught by its
    // digest instead of silently loading altered stages.
    let cp_path = dir.join("checkpoint.json");
    let mut text = std::fs::read_to_string(&cp_path).expect("checkpoint exists");
    let at = text.find("handed_in").expect("checkpoint contains the handed_in state");
    text.replace_range(at..at + "handed_in".len(), "handed_ix");
    std::fs::write(&cp_path, text).expect("write tampered checkpoint");

    match Engine::open_no_sync(&dir, 1_000_000_000) {
        Err(_) => {}
        Ok(mut reopened) => {
            assert_ne!(
                board_state(&mut reopened, "900", "s1"),
                "handed_in",
                "recovery must not silently replay a tampered chain to the same board"
            );
            let _ = reopened.close();
        }
    }
}

#[test]
fn transitions_match_committed_golden_table() {
    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("formal/transitions.json");
    let text = std::fs::read_to_string(&golden_path).expect("golden transitions table exists in repo");
    let golden: serde_json::Value = serde_json::from_str(&text).expect("golden table parses");
    let entries = golden["transitions"].as_array().expect("transitions array");
    assert_eq!(entries.len(), TRANSITIONS.len(), "golden and compiled tables agree in size");
    for entry in entries {
        let command = entry["command"].as_str().expect("command field");
        let event = entry["event"].as_str().expect("event field");
        let matched = TRANSITIONS.iter().any(|t| t.command == command && t.event == event);
        assert!(matched, "compiled table contains golden transition {command}/{event}");
    }
    let states: Vec<&str> = golden["states"].as_array().expect("states array").iter().map(|s| s.as_str().expect("state name")).collect();
    let compiled: Vec<&str> = work_system_rust::transitions::TASK_STATES.iter().map(|s| s.as_str()).collect();
    assert_eq!(states, compiled, "state lists agree in order");
}

#[test]
fn binary_contract_lookup() {
    let ok = ProcessCommand::new(binary_path())
        .args(["contract", "src/engine.rs"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("spawn contract");
    assert!(ok.status.success(), "known path resolves a system");
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(stdout.contains("system"), "contract prints the owning system: {stdout}");

    let miss = ProcessCommand::new(binary_path())
        .args(["contract", "bogus/xyz.rs"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("spawn contract miss");
    assert!(!miss.status.success(), "unknown path is refused");
}

#[test]
fn binary_ship_materializes_a_commit() {
    let dir = tempdir("ship");
    let run = |args: &[&str]| {
        let out = ProcessCommand::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("spawn git");
        assert!(out.status.success(), "git {args:?} succeeds: {}", String::from_utf8_lossy(&out.stderr));
        out
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "test@example.invalid"]);
    run(&["config", "user.name", "Product Test"]);
    std::fs::write(dir.join("hello.txt"), "hello\n").expect("write file");
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "base"]);
    std::fs::write(dir.join("hello.txt"), "hello, changed\n").expect("modify file");

    let out = ProcessCommand::new(binary_path())
        .args(["ship-materialize", dir.to_str().expect("utf8 path"), "handin one"])
        .output()
        .expect("spawn ship-materialize");
    assert!(out.status.success(), "ship-materialize exits zero: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ship-materialize: commit"), "materialize prints the new commit: {stdout}");
}

#[test]
fn checkpoint_failure_surfaces_as_error() {
    let dir = tempdir("checkpoint-error");
    let mut engine = Engine::open_no_sync(&dir, 1).expect("open engine");
    // Make the checkpoint target unwritable after open.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).expect("chmod dir");
    }
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "cargo test".into(),
        outcome: "deliver".into(),
        ..Default::default()
    };
    let result = engine.send(job("900", "cmd-plan", Command::Plan(plan)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
    }
    assert!(result.is_err(), "a send whose checkpoint cannot be written must surface Err, got {result:?}");
}

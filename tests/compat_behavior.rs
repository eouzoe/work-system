mod common;
use common::{job, tempdir};

use work_system_rust::engine::{
    AcceptCmd, ArchiveCmd, Command, Engine, Job, MergeCmd, OfferCmd, PlanCmd, TakeCmd,
    apply_command_signature,
};

fn plan(stage: &str, needs: &[&str]) -> PlanCmd {
    PlanCmd {
        stage: stage.into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        needs: needs.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

fn reopen(dir: &std::path::Path) -> Engine {
    (0..50)
        .find_map(|_| match Engine::open_no_sync(dir, 1_000_000_000) {
            Ok(engine) => Some(engine),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen after lock release")
}

#[test]
fn v1_checkpoint_without_v_or_intent_still_loads() {
    let dir = tempdir("v1cp");
    {
        let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
        assert!(
            engine
                .send(job("900", "p1", Command::Plan(plan("s1", &[]))))
                .expect("plan")
                .is_none()
        );
        engine.close().expect("close");
    }
    let cp_path = dir.join("checkpoint.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cp_path).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("v");
    value.as_object_mut().unwrap().remove("intent");
    std::fs::write(&cp_path, serde_json::to_string(&value).unwrap()).unwrap();

    let mut reopened = reopen(&dir);
    assert!(
        reopened.board("900").contains_key("s1"),
        "v1 checkpoint board recovered"
    );
    let _ = reopened.close();
}

#[test]
fn segment_rotation_across_checkpoints_preserves_board() {
    let dir = tempdir("rotate");
    drop(work_system_rust::mmaplog::MmapLog::open(&dir).unwrap());
    {
        let mut engine = Engine::open_no_sync(&dir, 1).expect("open engine");
        for i in 0..3 {
            let reply = engine
                .send(job(
                    "900",
                    &format!("p{i}"),
                    Command::Plan(plan(&format!("s{i}"), &[])),
                ))
                .expect("plan");
            assert!(reply.is_none());
            engine.checkpoint().expect("checkpoint rotates segment");
        }
        engine.close().expect("close");
    }
    let segs: Vec<String> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("seg-"))
                .collect()
        })
        .unwrap_or_default();
    let max_idx: u64 = segs
        .iter()
        .filter_map(|n| {
            n.strip_prefix("seg-")
                .and_then(|s| s.strip_suffix(".bin"))
                .and_then(|s| s.parse().ok())
        })
        .max()
        .unwrap_or(0);
    assert_eq!(
        max_idx, 0,
        "checkpoint no longer rotates the active segment; sealed-segment recycling is covered by mmaplog gc tests: {segs:?}"
    );
    let mut reopened = reopen(&dir);
    assert_eq!(
        reopened.board("900").len(),
        3,
        "board intact across rotated segments"
    );
    let _ = reopened.close();
}

#[test]
fn handle_batch_of_1500_plans_loses_none() {
    use work_system_rust::engine::EngineHandle;
    let dir = tempdir("batch1500");
    let handle = EngineHandle::open_no_sync(&dir, 1_000_000_000).expect("open handle");
    let jobs: Vec<Job> = (0..1500)
        .map(|i| {
            job(
                "900",
                &format!("p{i}"),
                Command::Plan(plan(&format!("s{i}"), &[])),
            )
        })
        .collect();
    let results = handle.send_batch(jobs);
    assert_eq!(results.len(), 1500);
    assert!(
        results.iter().all(|r| matches!(r, Ok(None))),
        "every plan accepted"
    );
    assert_eq!(handle.board("900").expect("board").len(), 1500);
    let _ = handle.checkpoint();
}

#[test]
fn legacy_journal_log_replays_and_survives_checkpoint() {
    let dir = tempdir("legacy");
    std::fs::write(
        dir.join("journal.log"),
        "{\"commandId\":\"p1\",\"input\":{\"line\":\"feature\",\"needs\":[],\"outcome\":\"o\",\"run\":\"cargo test\",\"stage\":\"s1\"},\"kind\":\"PlanStage\",\"order\":\"900\",\"outcome\":\"ok\",\"seq\":1,\"at\":\"2026-12-12T00:00:00.000Z\",\"type\":\"command\"}\n",
    )
    .unwrap();
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open legacy engine");
    assert!(
        engine.board("900").contains_key("s1"),
        "v1 journal line replayed"
    );
    engine.close().expect("checkpoint on legacy journal");
    drop(engine);
    let has_segment = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("seg-"))
        })
        .unwrap_or(false);
    assert!(
        !has_segment,
        "file journal is the production default now, no segment migration"
    );
    assert!(
        dir.join("journal.log").exists(),
        "legacy journal.log remains the live journal"
    );

    let mut reopened = reopen(&dir);
    assert!(
        reopened.board("900").contains_key("s1"),
        "board preserved across legacy checkpoint"
    );
    let _ = reopened.close();
}

#[test]
fn board_snapshot_identity_until_version_changes() {
    let dir = tempdir("arc");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan("s1", &[]))))
            .expect("plan")
            .is_none()
    );
    let first = engine.board("900");
    let second = engine.board("900");
    assert!(
        std::sync::Arc::ptr_eq(&first, &second),
        "unchanged version returns the same Arc"
    );
    assert!(
        engine
            .send(job("900", "p2", Command::Plan(plan("s2", &["s1"]))))
            .expect("plan2")
            .is_none()
    );
    let third = engine.board("900");
    assert!(
        !std::sync::Arc::ptr_eq(&first, &third),
        "version change builds a new snapshot"
    );
    let _ = engine.close();
}

#[test]
fn long_dependency_chain_walks_to_archive() {
    let dir = tempdir("chain200");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    for i in 0..200usize {
        let prev = format!("s{}", i.wrapping_sub(1));
        let needs: Vec<&str> = if i == 0 { vec![] } else { vec![prev.as_str()] };
        let reply = engine
            .send(job(
                "900",
                &format!("p{i}"),
                Command::Plan(plan(&format!("s{i}"), &needs)),
            ))
            .expect("plan accepted");
        assert!(
            reply.is_none(),
            "plan s{i} accepted, refusal text must be empty: {reply:?}"
        );
    }
    for i in 0..200usize {
        let stage = format!("s{i}");
        for (id, cmd) in [
            (
                format!("o{i}"),
                Command::Offer(OfferCmd {
                    stage: stage.clone(),
                    session: "w".into(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new(),
                }),
            ),
            (
                format!("t{i}"),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: stage.clone(),
                    session: "w".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            let reply = engine.send(job("900", &id, cmd)).expect("step accepted");
            assert!(
                reply.is_none(),
                "step {id} accepted, refusal text must be empty: {reply:?}"
            );
        }
        let proved = engine.prove_and_done("900", &stage).expect("prove");
        assert!(
            proved.is_none(),
            "prove s{i} accepted, refusal text must be empty: {proved:?}"
        );
        let mut accept_cmd = Command::Accept(AcceptCmd {
            stage: stage.clone(),
            session: "judge-1".into(),
            pubkey: String::new(),
            sig: String::new(),
            sealed: Vec::new(),
        });
        apply_command_signature(&[9u8; 32], &format!("a{i}"), "900", &mut accept_cmd);
        for (id, cmd) in [
            (format!("a{i}"), accept_cmd),
            (
                format!("m{i}"),
                Command::Merge(MergeCmd {
                    stage: stage.clone(),
                    commit: format!("merge-{i}"),
                }),
            ),
            (
                format!("arc{i}"),
                Command::Archive(ArchiveCmd {
                    stage: stage.clone(),
                }),
            ),
        ] {
            let reply = engine.send(job("900", &id, cmd)).expect("step accepted");
            assert!(
                reply.is_none(),
                "step {id} accepted, refusal text must be empty: {reply:?}"
            );
        }
    }
    let board = engine.board("900");
    assert_eq!(board.len(), 200);
    assert!(
        board.values().all(|t| t.state.as_str() == "archived"),
        "whole chain archived"
    );
    let _ = engine.close();
}

mod common;
use common::{job, tempdir};

use work_system_rust::engine::{
    Command, Engine, HandInCmd, OfferCmd, PlanCmd, ReleaseCmd, TakeCmd, apply_command_signature,
};
use work_system_rust::orderdef::{ConditionDef, ConditionKind, Deliverable};

fn signed(order: &str, cid: &str, cmd: &mut Command) {
    apply_command_signature(&[3u8; 32], cid, order, cmd);
}

#[test]
fn release_after_reopen_succeeds() {
    let dir = tempdir("cred-reopen");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![ConditionDef {
            id: "c-test".into(),
            kind: ConditionKind::Example { run: "true".into() },
        }],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-test".into()],
        }],
        ..Default::default()
    };
    let r = engine
        .send(job("900", "p1", Command::Plan(plan)))
        .expect("send");
    assert!(r.is_none(), "plan refused: {r:?}");
    let mut offer = Command::Offer(OfferCmd {
        stage: "s1".into(),
        session: "sess-1".into(),
        intent: None,
        pubkey: String::new(),
        sig: String::new(),
    });
    signed("900", "o1", &mut offer);
    let r = engine.send(job("900", "o1", offer)).expect("send");
    assert!(r.is_none(), "offer refused: {r:?}");
    let mut take = Command::Take(TakeCmd {
        role: String::new(),
        stage: "s1".into(),
        session: "sess-1".into(),
        attempt: 1,
        pubkey: String::new(),
        sig: String::new(),
        workspace: None,
    });
    signed("900", "t1", &mut take);
    let r = engine.send(job("900", "t1", take)).expect("send");
    assert!(r.is_none(), "take refused: {r:?}");
    let _ = engine.close();
    drop(engine);

    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("reopen engine");
    engine.register_session_signer("sess-1", [3u8; 32]);
    let released = engine.release_stage("900", "s1", "sess-1", "reopen recovery probe");
    let _ = HandInCmd::default();
    let _ = ReleaseCmd::default();
    match &released {
        Ok(None) => {}
        other => panic!("release after reopen must succeed, got: {other:?}"),
    }
    let board = engine.board("900");
    assert_eq!(board["s1"].state.as_str(), "ready");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

mod common;
use common::{job, tempdir};

use std::path::Path;

use work_system_rust::engine::{Command, Engine, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::orderdef::{ConditionDef, ConditionKind, Deliverable};

fn plan_stage(engine: &mut Engine, stage: &str, condition_run: &str, touches: &[&str]) {
    let plan = PlanCmd {
        stage: stage.into(),
        line: "feature".into(),
        run: condition_run.into(),
        outcome: "deliver".into(),
        touches: touches.iter().map(|t| t.to_string()).collect(),
        conditions: vec![ConditionDef {
            id: "c-stage".into(),
            kind: ConditionKind::Example {
                run: condition_run.into(),
            },
        }],
        deliverables: vec![Deliverable {
            path: "ok.txt".into(),
            conditions: vec!["c-stage".into()],
        }],
        ..Default::default()
    };
    let reply = engine
        .send(job("900", &format!("plan-{stage}"), Command::Plan(plan)))
        .expect("plan send accepted");
    assert!(reply.is_none(), "plan {stage} accepted: {reply:?}");
}

fn offer_take_ws(engine: &mut Engine, stage: &str, session: &str, workspace: Option<&Path>) {
    let offer = OfferCmd {
        stage: stage.into(),
        session: session.into(),
        intent: None,
        pubkey: String::new(),
        sig: String::new(),
    };
    let reply = engine
        .send(job("900", &format!("offer-{stage}"), Command::Offer(offer)))
        .expect("offer send accepted");
    assert!(reply.is_none(), "offer {stage} accepted: {reply:?}");
    let take = TakeCmd {
        role: String::new(),
        stage: stage.into(),
        session: session.into(),
        attempt: 1,
        pubkey: String::new(),
        sig: String::new(),
        workspace: workspace.map(|p| p.to_string_lossy().to_string()),
    };
    let reply = engine
        .send(job("900", &format!("take-{stage}"), Command::Take(take)))
        .expect("take send accepted");
    assert!(reply.is_none(), "take {stage} accepted: {reply:?}");
}

fn state_of(engine: &mut Engine, stage: &str) -> String {
    engine
        .board("900")
        .get(stage)
        .expect("stage on board")
        .state
        .as_str()
        .to_string()
}

#[test]
fn concurrent_roots_do_not_contaminate() {
    let base = tempdir("concurrent-roots");
    let root_a = base.join("root-a");
    let root_b = base.join("root-b");
    std::fs::create_dir_all(root_a.join("src")).expect("mkdir root_a/src");
    std::fs::create_dir_all(root_b.join("src")).expect("mkdir root_b/src");
    std::fs::write(root_a.join("src/a.txt"), "a1\n").unwrap();
    std::fs::write(root_b.join("src/b.txt"), "b1\n").unwrap();
    std::fs::write(root_a.join("ok.txt"), "a\n").unwrap();
    std::fs::write(root_b.join("ok.txt"), "b\n").unwrap();

    let mut engine =
        Engine::open_no_sync(&base.join(".work-system-rust"), 1_000_000_000).expect("open engine");
    plan_stage(&mut engine, "a", "test -f ok.txt", &["src/"]);
    plan_stage(&mut engine, "b", "test -f ok.txt", &["src/"]);
    offer_take_ws(&mut engine, "a", "sess-a", Some(&root_a));
    offer_take_ws(&mut engine, "b", "sess-b", Some(&root_b));
    assert_eq!(state_of(&mut engine, "a"), "taken");
    assert_eq!(state_of(&mut engine, "b"), "taken");

    // 兩段同時 taken，各自修改自己 root 的 touches 內檔案。
    std::fs::write(root_a.join("src/a.txt"), "a2\n").unwrap();
    std::fs::write(root_b.join("src/b.txt"), "b2\n").unwrap();

    let proved_a = engine.prove_and_done("900", "a").expect("prove a returns");
    assert!(
        proved_a.is_none(),
        "a proves cleanly in its own root: {proved_a:?}"
    );
    let proved_b = engine.prove_and_done("900", "b").expect("prove b returns");
    assert!(
        proved_b.is_none(),
        "b proves cleanly in its own root: {proved_b:?}"
    );
    assert_eq!(state_of(&mut engine, "a"), "handed_in");
    assert_eq!(state_of(&mut engine, "b"), "handed_in");
    drop(engine);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn same_root_outside_touch_still_refused() {
    let base = tempdir("same-root-refuse");
    let root = base.join("root");
    std::fs::create_dir_all(root.join("src")).expect("mkdir root/src");
    std::fs::write(root.join("src/a.txt"), "a1\n").unwrap();
    std::fs::write(root.join("src/b.txt"), "b1\n").unwrap();
    std::fs::write(root.join("ok.txt"), "ok\n").unwrap();

    let mut engine =
        Engine::open_no_sync(&base.join(".work-system-rust"), 1_000_000_000).expect("open engine");
    plan_stage(&mut engine, "a", "test -f ok.txt", &["src/a.txt"]);
    plan_stage(&mut engine, "b", "test -f ok.txt", &["src/b.txt"]);
    offer_take_ws(&mut engine, "a", "sess-a", Some(&root));
    offer_take_ws(&mut engine, "b", "sess-b", Some(&root));
    assert_eq!(state_of(&mut engine, "a"), "taken");
    assert_eq!(state_of(&mut engine, "b"), "taken");

    // 同 root 下並發階段 b 改自己的 touched 檔，對 a 而言是越權變更，仍須拒絕。
    std::fs::write(root.join("src/b.txt"), "b2\n").unwrap();
    let refused = engine
        .prove_and_done("900", "a")
        .expect("prove a returns")
        .expect("a must refuse sibling stage change outside its touches");
    assert!(
        refused.contains("淨化未過"),
        "refusal names purify gate: {refused}"
    );
    assert!(
        refused.contains("src/b.txt"),
        "refusal names offending path: {refused}"
    );
    assert_eq!(state_of(&mut engine, "a"), "taken");

    let proved_b = engine.prove_and_done("900", "b").expect("prove b returns");
    assert!(
        proved_b.is_none(),
        "b own touched change passes: {proved_b:?}"
    );
    assert_eq!(state_of(&mut engine, "b"), "handed_in");
    drop(engine);
    let _ = std::fs::remove_dir_all(&base);
}

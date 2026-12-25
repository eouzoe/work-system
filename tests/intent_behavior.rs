mod common;
use common::{job, tempdir};

use std::collections::BTreeMap;

use work_system_rust::engine::{
    AcceptCmd, ArchiveCmd, Command, Engine, EngineHandle, MergeCmd, OfferCmd, PlanCmd, TakeCmd,
    apply_command_signature,
};
use work_system_rust::intent::{Event, Kind, Link, Step, Verdict, fold, missing};
use work_system_rust::orderdef::{ChangeDef, ConditionDef, ConditionKind, Deliverable};

fn classify(said: &str, node: &str, kind: Kind) -> Event {
    Event::Classified {
        at: "2026-12-13T00:00:00.000Z".into(),
        by: "plan".into(),
        reading: "r".into(),
        said: said.into(),
        verdict: Verdict::Links {
            items: vec![Link::Opens {
                kind,
                node: node.into(),
            }],
        },
        session: None,
    }
}

fn stage_plan(stage: &str, said: &str) -> PlanCmd {
    PlanCmd {
        stage: stage.into(),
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
        change_defs: vec![ChangeDef {
            title: "落碼".into(),
            conditions: vec!["c-test".into()],
        }],
        said: vec![said.into()],
        ..Default::default()
    }
}

fn load_fixture() -> Vec<Event> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/intent_events.jsonl"
    );
    let text = std::fs::read_to_string(path).expect("fixture readable");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| {
            serde_json::from_str(line).unwrap_or_else(|e| panic!("fixture line {i} decodes: {e}"))
        })
        .collect()
}

#[test]
fn historical_log_folds_with_zero_refusals() {
    let events = load_fixture();
    assert_eq!(events.len(), 384);
    let state =
        fold(&events).unwrap_or_else(|(i, r)| panic!("event {i} refused: {} ({r:?})", r.render()));
    assert_eq!(state.classified.len(), 252);
    assert_eq!(state.nodes.len(), 113);

    let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
    for node in state.nodes.values() {
        *by_kind.entry(node.kind.as_str()).or_default() += 1;
    }
    assert_eq!(by_kind.get("requirement"), Some(&37));
    assert_eq!(by_kind.get("correction"), Some(&31));
    assert_eq!(by_kind.get("decision"), Some(&20));
    assert_eq!(by_kind.get("question"), Some(&15));
    assert_eq!(by_kind.get("idea"), Some(&10));
}

#[test]
fn historical_unfinished_count_matches_predecessor() {
    let events = load_fixture();
    let state = fold(&events).expect("fold succeeds");
    let spoken: Vec<String> = state.classified.keys().cloned().collect();
    let m = missing(&state, &spoken);
    assert!(
        m.said.is_empty(),
        "all first-spoken saids are classified: {:?}",
        m.said
    );
    assert_eq!(
        m.loose.len(),
        29,
        "unfinished artifact nodes: {:?}",
        m.loose
    );
    for kind in [Kind::Requirement, Kind::Decision, Kind::Correction] {
        assert!(
            m.loose.iter().any(|u| state.nodes[&u.node].kind == kind),
            "kind {kind:?} represented"
        );
    }
}

#[test]
fn historical_import_into_fresh_engine_then_gate_opens() {
    let dir = tempdir("import");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let events = load_fixture();
    for (i, event) in events.into_iter().enumerate() {
        let reply = engine
            .apply_intent(event)
            .unwrap_or_else(|e| panic!("import event {i}: {e:?}"));
        assert!(reply.is_none(), "import event {i} accepted: {reply:?}");
    }
    let state = engine.intent_state();
    assert_eq!(state.classified.len(), 252);
    assert_eq!(state.nodes.len(), 113);
    let planned = engine
        .send(job(
            "boot-1",
            "p-imported",
            Command::Plan(stage_plan("impl", "407e1f24")),
        ))
        .expect("send accepted");
    assert!(
        planned.is_none(),
        "historical said passes gate after import"
    );
    let _ = engine.close();
}

#[test]
fn plan_gate_requires_classified_said() {
    let dir = tempdir("gate");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let refused = engine
        .send(job(
            "boot-1",
            "p-before",
            Command::Plan(stage_plan("impl", "aaaa0001")),
        ))
        .expect("send returns a reply")
        .expect("unclassified said must refuse the plan");
    assert!(refused.contains("還沒分類"), "gate reason: {refused}");
    assert!(
        refused.contains("said:aaaa0001"),
        "gate names the said: {refused}"
    );
    assert!(
        !engine.board("boot-1").contains_key("impl"),
        "refused stage never reaches board"
    );

    let classified = engine
        .apply_intent(classify("aaaa0001", "req-one", Kind::Requirement))
        .expect("apply intent");
    assert!(
        classified.is_none(),
        "classify accepted, refusal text must be empty: {classified:?}"
    );

    let planned = engine
        .send(job(
            "boot-1",
            "p-after",
            Command::Plan(stage_plan("impl", "aaaa0001")),
        ))
        .expect("send accepted");
    assert!(planned.is_none(), "classified said passes the gate");
    assert_eq!(
        engine.board("boot-1")["impl"].said,
        vec!["aaaa0001".to_string()]
    );

    let dup = engine
        .apply_intent(classify("aaaa0001", "req-two", Kind::Requirement))
        .expect("apply returns reply");
    assert!(
        dup.expect("duplicate classify refused")
            .contains("已經分類過了")
    );
    let _ = engine.close();
}

#[test]
fn intent_state_survives_checkpoint_and_reopen() {
    let dir = tempdir("reopen");
    {
        let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
        assert!(
            engine
                .apply_intent(classify("aaaa0001", "req-one", Kind::Requirement))
                .expect("classify")
                .is_none()
        );
        assert!(
            engine
                .send(job(
                    "boot-1",
                    "p1",
                    Command::Plan(stage_plan("impl", "aaaa0001"))
                ))
                .expect("plan")
                .is_none()
        );
        engine.close().expect("close writes checkpoint");
    }
    let mut reopened = (0..50)
        .find_map(|_| match Engine::open_no_sync(&dir, 1_000_000_000) {
            Ok(engine) => Some(engine),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen after lock release");
    assert!(
        reopened.intent_state().classified.contains_key("aaaa0001"),
        "intent checkpoint restored"
    );
    assert_eq!(
        reopened.board("boot-1")["impl"].said,
        vec!["aaaa0001".to_string()],
        "task said survives reopen"
    );
    let second = reopened
        .send(job(
            "boot-1",
            "p2",
            Command::Plan(stage_plan("verify", "aaaa0001")),
        ))
        .expect("send accepted");
    assert!(
        second.is_none(),
        "gate still reads restored intent projection"
    );
    let _ = reopened.close();
}

#[test]
fn self_hosting_full_loop_through_handle() {
    let dir = tempdir("self-host");
    let mut handle = EngineHandle::open_no_sync(&dir, 1_000_000_000).expect("open handle");
    let send = |id: &str, cmd: Command| handle.send(job("boot-1", id, cmd)).expect("send accepted");

    assert!(
        handle
            .apply_intent(classify("bbbb0002", "boot-req", Kind::Requirement))
            .expect("classify")
            .is_none()
    );
    let advance = |node: &str, step: Step| {
        handle
            .apply_intent(Event::Advanced {
                at: String::new(),
                by: "plan".into(),
                node: node.into(),
                step,
            })
            .expect("advance intent")
    };
    assert!(
        advance(
            "boot-req",
            Step::Specified {
                conditions: vec![work_system_rust::intent::Condition {
                    id: "c1".into(),
                    run: "true".into()
                }],
                prior: vec![],
            }
        )
        .is_none()
    );
    assert!(
        advance(
            "boot-req",
            Step::Ordered {
                order: "139:impl".into(),
                go: None,
                prototype: None
            }
        )
        .is_none()
    );

    assert!(send("p1", Command::Plan(stage_plan("impl", "bbbb0002"))).is_none());
    assert!(
        send(
            "o1",
            Command::Offer(OfferCmd {
                stage: "impl".into(),
                session: "worker-1".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new()
            })
        )
        .is_none()
    );
    assert!(
        send(
            "t1",
            Command::Take(TakeCmd {
                role: String::new(),
                stage: "impl".into(),
                session: "worker-1".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            })
        )
        .is_none()
    );
    assert!(
        handle
            .prove_and_done("boot-1", "impl")
            .expect("prove")
            .is_none(),
        "prove runs the check and hands in"
    );
    assert_eq!(
        handle.board("boot-1").expect("board")["impl"]
            .state
            .as_str(),
        "handed_in"
    );
    let mut accept_cmd = Command::Accept(AcceptCmd {
        stage: "impl".into(),
        session: "judge-1".into(),
        pubkey: String::new(),
        sig: String::new(),
        sealed: Vec::new(),
    });
    apply_command_signature(&[6u8; 32], "a1", "boot-1", &mut accept_cmd);
    assert!(send("a1", accept_cmd).is_none());
    assert!(
        send(
            "m1",
            Command::Merge(MergeCmd {
                stage: "impl".into(),
                commit: "merge-boot".into()
            })
        )
        .is_none()
    );
    assert!(
        send(
            "arc1",
            Command::Archive(ArchiveCmd {
                stage: "impl".into()
            })
        )
        .is_none()
    );
    assert_eq!(
        handle.board("boot-1").expect("board")["impl"]
            .state
            .as_str(),
        "archived"
    );

    assert!(
        advance(
            "boot-req",
            Step::Satisfied {
                evidence: vec![work_system_rust::intent::Reference::Commit {
                    id: "merge-boot".into()
                }],
            }
        )
        .is_none()
    );
    let state = handle.intent_state().expect("intent_state");
    assert_eq!(state.nodes["boot-req"].state, "satisfied");
    assert!(state.classified.contains_key("bbbb0002"));
    handle
        .close()
        .expect("close stops the actor and checkpoints");
    drop(handle);

    let reopened_handle = (0..50)
        .find_map(|_| match EngineHandle::open_no_sync(&dir, 1_000_000_000) {
            Ok(h) => Some(h),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen handle after lock release");
    assert_eq!(
        reopened_handle.board("boot-1").expect("board")["impl"]
            .state
            .as_str(),
        "archived"
    );
    assert_eq!(
        reopened_handle.intent_state().expect("intent_state").nodes["boot-req"].state,
        "satisfied"
    );
    let _ = reopened_handle.checkpoint();
}

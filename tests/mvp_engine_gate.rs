//! A4 engine mount gate (order 263, T4): contract binding at plan,
//! runner+verdict at prove, accept/settle/archive only behind verdict,
//! journal replay consistency, zero side effects on rejection.

mod common;

use common::{job, tempdir};
use std::path::{Path, PathBuf};

use work_system_rust::contract::mvp::{
    MvpAcceptance, MvpContract, MvpRequirement, MvpTask, SourceRef, contract_digest,
};
use work_system_rust::engine::{Command, Engine, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::intent::{self, Event, Kind, Link, Verdict};

const ORDER: &str = "900";
const SAID: &str = "aaaa2631";

fn classify(engine: &mut Engine) {
    let event = Event::Classified {
        at: String::new(),
        by: "mvp-test".into(),
        reading: "MVP engine gate".into(),
        said: SAID.into(),
        verdict: Verdict::Links {
            items: vec![Link::Opens {
                kind: Kind::Requirement,
                node: "mvp-req".into(),
            }],
        },
        session: None,
    };
    let r = engine.apply_intent(event).expect("apply intent");
    assert!(r.is_none(), "classify must succeed: {r:?}");
}

fn contract(run: &str) -> MvpContract {
    MvpContract {
        sources: vec![SourceRef::said(SAID)],
        intent_statement: "engine gate".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "gate".into(),
            source_refs: vec![SourceRef::said(SAID)],
            acceptance_ids: vec!["a1".into()],
        }],
        acceptances: vec![MvpAcceptance::command("a1", run)],
        tasks: vec![MvpTask {
            id: "t1".into(),
            requirement_ids: vec!["r1".into()],
            acceptance_ids: vec!["a1".into()],
            deps: vec![],
        }],
    }
}

const GOOD_RUN: &str = "printf mvp-ok > out.txt && grep -q mvp-ok out.txt";

fn plan_cmd(stage: &str, c: MvpContract) -> Command {
    Command::Plan(PlanCmd {
        stage: stage.into(),
        line: "feature".into(),
        run: "printf done".into(),
        outcome: "deliver".into(),
        said: vec![SAID.into()],
        mvp_contract: Some(c),
        ..Default::default()
    })
}

fn offer_take(engine: &mut Engine, stage: &str, ws: &Path) {
    let r = engine
        .send(job(
            ORDER,
            &format!("o-{stage}"),
            Command::Offer(OfferCmd {
                stage: stage.into(),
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
            &format!("t-{stage}"),
            Command::Take(TakeCmd {
                role: String::new(),
                stage: stage.into(),
                session: "worker".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: Some(ws.to_string_lossy().to_string()),
            }),
        ))
        .expect("take send");
    assert!(r.is_none(), "take: {r:?}");
}

fn state(engine: &mut Engine, stage: &str) -> String {
    engine
        .board(ORDER)
        .get(stage)
        .map(|t| t.state.as_str().to_string())
        .unwrap_or_else(|| "absent".into())
}

struct Roots {
    base: PathBuf,
    engine_dir: PathBuf,
    ws: PathBuf,
}

fn roots(tag: &str) -> Roots {
    let base = tempdir(tag);
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    Roots {
        engine_dir: base.join(".work-system-rust"),
        base,
        ws,
    }
}

#[test]
fn happy_path_binds_proves_settles_and_replays() {
    let r = roots("mvp-engine-happy");
    let mut engine = Engine::open_no_sync(&r.engine_dir, 1_000_000_000).unwrap();
    classify(&mut engine);
    let c = contract(GOOD_RUN);
    let digest = contract_digest(&c);
    let planned = engine
        .send(job(ORDER, "p1", plan_cmd("s1", c)))
        .expect("plan send");
    assert!(planned.is_none(), "contract plan must succeed: {planned:?}");
    assert_eq!(state(&mut engine, "s1"), "ready");
    {
        let board = engine.board(ORDER);
        let t = &board["s1"];
        assert_eq!(t.mvp_digest, digest, "contract digest bound at plan");
        assert!(t.mvp_contract.is_some());
    }
    offer_take(&mut engine, "s1", &r.ws);
    let proved = engine.prove_and_done(ORDER, "s1").expect("prove returns");
    assert!(proved.is_none(), "prove must succeed: {proved:?}");
    assert_eq!(state(&mut engine, "s1"), "handed_in");
    assert!(
        r.ws.join("out.txt").is_file(),
        "contract acceptance ran in workspace"
    );
    {
        let board = engine.board(ORDER);
        let ev = board["s1"]
            .quality
            .as_ref()
            .and_then(|q| q.mvp_evidence.clone())
            .expect("MVP evidence journaled in quality");
        assert_eq!(ev.entries.len(), 1);
        assert_eq!(ev.entries[0].aid, "a1");
        assert_eq!(ev.entries[0].exit_code, 0);
    }
    // Self-settle (worker as accepter) must be refused.
    engine.register_session_signer("worker", [7u8; 32]);
    let self_settle = engine
        .settle_as(ORDER, "s1", "worker")
        .expect("settle call");
    let self_reason = self_settle.clone().unwrap_or_default();
    assert!(
        self_reason.contains("自己做") || self_reason.contains("不能自己驗收"),
        "self-accept must refuse: {self_reason:?}"
    );
    assert_eq!(
        state(&mut engine, "s1"),
        "handed_in",
        "self-settle has zero side effects"
    );

    engine.register_session_signer("judge-1", [42u8; 32]);
    let settled = engine
        .settle_as(ORDER, "s1", "judge-1")
        .expect("settle accepted");
    assert!(settled.is_none(), "judge settle archives: {settled:?}");
    assert_eq!(state(&mut engine, "s1"), "archived");
    engine.close().expect("close");
    drop(engine);

    // Reopen: journal replay restores contract, digest, and evidence.
    let reopened = (0..50).find_map(
        |_| match Engine::open_no_sync(&r.engine_dir, 1_000_000_000) {
            Ok(e) => Some(e),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        },
    );
    let mut reopened = reopened.expect("reopen after drop");
    assert_eq!(state(&mut reopened, "s1"), "archived");
    {
        let board = reopened.board(ORDER);
        let t = &board["s1"];
        assert_eq!(t.mvp_digest, digest, "digest survives replay");
        assert!(
            t.quality
                .as_ref()
                .and_then(|q| q.mvp_evidence.clone())
                .is_some(),
            "evidence survives replay"
        );
    }
    let _ = reopened.close();
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn plan_rejects_ghost_and_placeholder_with_zero_side_effects() {
    let r = roots("mvp-engine-plan-rejects");
    let mut engine = Engine::open_no_sync(&r.engine_dir, 1_000_000_000).unwrap();
    classify(&mut engine);

    // Ghost source (never classified).
    let mut ghost = contract(GOOD_RUN);
    ghost.sources = vec![SourceRef::said("bbbb9999")];
    ghost.requirements[0].source_refs = vec![SourceRef::said("bbbb9999")];
    let refused = engine
        .send(job(ORDER, "p-ghost", plan_cmd("ghost", ghost)))
        .expect("plan send");
    let reason = refused.expect("ghost plan must refuse");
    assert!(
        reason.contains("SOURCE_UNRESOLVED"),
        "ghost reason: {reason}"
    );
    assert_eq!(
        state(&mut engine, "ghost"),
        "absent",
        "ghost plan builds no stage"
    );

    // Placeholder acceptance.
    let placeholder = contract("true");
    let refused = engine
        .send(job(ORDER, "p-ph", plan_cmd("ph", placeholder)))
        .expect("plan send");
    let reason = refused.expect("placeholder plan must refuse");
    assert!(
        reason.contains("PLACEHOLDER_ACCEPTANCE"),
        "placeholder reason: {reason}"
    );
    assert_eq!(state(&mut engine, "ph"), "absent");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn handin_without_verdict_is_rejected_then_prove_succeeds() {
    let r = roots("mvp-engine-handin-gate");
    let mut engine = Engine::open_no_sync(&r.engine_dir, 1_000_000_000).unwrap();
    classify(&mut engine);
    let planned = engine
        .send(job(ORDER, "p1", plan_cmd("s1", contract(GOOD_RUN))))
        .expect("plan send");
    assert!(planned.is_none(), "{planned:?}");
    offer_take(&mut engine, "s1", &r.ws);

    // Direct commit + hand-in bypass attempt (no runner evidence).
    let commit = work_system_rust::engine::CommitCmd {
        stage: "s1".into(),
        session: "worker".into(),
        attempt: 1,
        change: "bypass-1".into(),
        pubkey: String::new(),
        sig: String::new(),
    };
    let committed = engine
        .send(job(ORDER, "c-bypass", Command::Commit(commit)))
        .expect("commit send");
    assert!(committed.is_none(), "commit itself is fine: {committed:?}");
    let handin = work_system_rust::engine::HandInCmd {
        stage: "s1".into(),
        session: "worker".into(),
        attempt: 1,
        changes: vec![engine.mint_proven("bypass-1".into())],
        pubkey: String::new(),
        sig: String::new(),
    };
    let refused = engine
        .send(job(ORDER, "h-bypass", Command::HandIn(handin)))
        .expect("handin send");
    let reason = refused.expect("hand-in without verdict must refuse");
    assert!(
        reason.contains("MVP verdict"),
        "hand-in gate reason: {reason}"
    );
    assert_eq!(
        state(&mut engine, "s1"),
        "taken",
        "rejected hand-in leaves state untouched"
    );

    // Legitimate prove path still succeeds afterwards (rework).
    let proved = engine.prove_and_done(ORDER, "s1").expect("prove returns");
    assert!(proved.is_none(), "prove after refused bypass: {proved:?}");
    assert_eq!(state(&mut engine, "s1"), "handed_in");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn failing_contract_acceptance_rejects_prove_and_stays_taken() {
    let r = roots("mvp-engine-reject-rework");
    let mut engine = Engine::open_no_sync(&r.engine_dir, 1_000_000_000).unwrap();
    classify(&mut engine);
    // Acceptance fails (exit 1) until the marker file exists.
    let planned = engine
        .send(job(
            ORDER,
            "p1",
            plan_cmd("s1", contract("test -f ready.txt && printf ok")),
        ))
        .expect("plan send");
    // `test -f ... &&` is not a bare existence placeholder; it must plan.
    assert!(planned.is_none(), "plan: {planned:?}");
    offer_take(&mut engine, "s1", &r.ws);
    let proved = engine.prove_and_done(ORDER, "s1").expect("prove returns");
    let reason = proved.expect("failing acceptance must reject prove");
    assert!(
        reason.contains("MVP verdict REJECT"),
        "reject reason: {reason}"
    );
    assert_eq!(
        state(&mut engine, "s1"),
        "taken",
        "rejected prove leaves stage taken for rework"
    );

    // Rework: create the marker, rerun the same mounted path.
    std::fs::write(r.ws.join("ready.txt"), "ready").unwrap();
    let proved2 = engine.prove_and_done(ORDER, "s1").expect("prove returns");
    assert!(proved2.is_none(), "rework prove: {proved2:?}");
    assert_eq!(state(&mut engine, "s1"), "handed_in");
    let _ = intent::Kind::Requirement; // keep intent import anchored
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&r.base);
}

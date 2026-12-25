//! A8 expected-effect tests (order 263, T8): must-achieve and
//! must-never-happen, including zero-side-effect rejection and
//! mutation kills on the verdict guard.

mod common;

use common::{job, tempdir};
use std::collections::BTreeSet;
use std::path::PathBuf;

use work_system_rust::contract::mvp::{
    Baseline, MvpAcceptance, MvpContract, MvpEvidenceBundle, MvpRequirement, MvpTask, Ratchet,
    SourceRef, check_mvp, default_resolver, verdict_mvp,
};
use work_system_rust::contract::verdict::sha256_hex;
use work_system_rust::engine::{Command, Engine, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::intent::{Event, Kind, Link, Verdict};

const SAID: &str = "aaaa2631";
const ORDER: &str = "900";

fn contract(run: &str) -> MvpContract {
    MvpContract {
        sources: vec![SourceRef::said(SAID)],
        intent_statement: "effect".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "s".into(),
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

struct Fixture {
    engine: Engine,
    base: PathBuf,
    #[allow(dead_code)]
    ws: PathBuf,
}

fn fixture(tag: &str, c: MvpContract) -> Fixture {
    let base = tempdir(tag);
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let mut engine = Engine::open_no_sync(&base.join(".work-system-rust"), 1_000_000_000).unwrap();
    let event = Event::Classified {
        at: String::new(),
        by: "mvp-effect".into(),
        reading: "effects".into(),
        said: SAID.into(),
        verdict: Verdict::Links {
            items: vec![Link::Opens {
                kind: Kind::Requirement,
                node: "fx-req".into(),
            }],
        },
        session: None,
    };
    assert!(engine.apply_intent(event).expect("apply").is_none());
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
    assert!(
        engine
            .send(job(
                ORDER,
                "o1",
                Command::Offer(OfferCmd {
                    stage: "s1".into(),
                    session: "worker".into(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new(),
                })
            ))
            .expect("offer")
            .is_none()
    );
    assert!(
        engine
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
                })
            ))
            .expect("take")
            .is_none()
    );
    Fixture { engine, base, ws }
}

fn snapshot(fx: &mut Fixture) -> (String, Vec<String>, usize, usize) {
    let b = fx.engine.board(ORDER);
    let t = &b["s1"];
    (
        t.state.as_str().to_string(),
        t.changes.clone(),
        t.events.len(),
        t.owner.clone().len(),
    )
}

#[test]
fn must_achieve_accept_advances_and_archive_replays() {
    let mut fx = fixture(
        "mvp-effect-achieve",
        contract("printf fx-ok > out.txt && grep -q fx-ok out.txt"),
    );
    assert!(
        fx.engine
            .prove_and_done(ORDER, "s1")
            .expect("prove")
            .is_none()
    );
    assert_eq!(fx.engine.board(ORDER)["s1"].state.as_str(), "handed_in");
    fx.engine.register_session_signer("judge-1", [42u8; 32]);
    assert!(
        fx.engine
            .settle_as(ORDER, "s1", "judge-1")
            .expect("settle")
            .is_none()
    );
    {
        let b = fx.engine.board(ORDER);
        let t = &b["s1"];
        assert_eq!(t.state.as_str(), "archived");
        let kinds: Vec<&str> = t.events.iter().map(|e| e.kind.as_str()).collect();
        assert!(
            kinds.contains(&"accept"),
            "accept event recorded: {kinds:?}"
        );
        assert!(
            kinds.contains(&"archive"),
            "archive event recorded: {kinds:?}"
        );
    }
    assert!(
        fx.engine.verify_replay(ORDER).expect("replay").is_none(),
        "archive replayable"
    );
    let _ = fx.engine.close();
    let _ = std::fs::remove_dir_all(&fx.base);
}

#[test]
fn must_not_rejection_has_zero_side_effects() {
    let mut fx = fixture(
        "mvp-effect-zero",
        contract("test -f ready.txt && printf ok"),
    );
    let before = snapshot(&mut fx);
    // ACL: direct hand-in attempt without evidence.
    assert!(
        fx.engine
            .send(job(
                ORDER,
                "c1",
                Command::Commit(work_system_rust::engine::CommitCmd {
                    stage: "s1".into(),
                    session: "worker".into(),
                    attempt: 1,
                    change: "c1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                })
            ))
            .expect("commit")
            .is_none()
    );
    let _mid = snapshot(&mut fx);
    let refused = fx
        .engine
        .send(job(
            ORDER,
            "h1",
            Command::HandIn(work_system_rust::engine::HandInCmd {
                stage: "s1".into(),
                session: "worker".into(),
                attempt: 1,
                changes: vec![fx.engine.mint_proven("c1".into())],
                pubkey: String::new(),
                sig: String::new(),
            }),
        ))
        .expect("handin send");
    assert!(refused.is_some(), "unproven hand-in refuses");
    let after_handin = snapshot(&mut fx);
    assert_eq!(after_handin.0, before.0, "hand-in refusal: state unchanged");
    assert_eq!(after_handin.2, _mid.2, "hand-in refusal: no new events");
    // Prove with a failing acceptance also changes no board state.
    let proved = fx.engine.prove_and_done(ORDER, "s1").expect("prove");
    assert!(proved.is_some(), "failing prove refuses");
    let after_prove = snapshot(&mut fx);
    assert_eq!(after_prove.0, "taken");
    assert_eq!(after_prove.2, _mid.2, "prove refusal: no new task events");
    assert!(
        fx.engine.board(ORDER)["s1"]
            .quality
            .as_ref()
            .and_then(|q| q.mvp_evidence.clone())
            .is_none(),
        "refused prove records no MVP evidence"
    );
    let _ = fx.engine.close();
    let _ = std::fs::remove_dir_all(&fx.base);
}

#[test]
fn must_not_unaccepted_cannot_advance_or_self_accept() {
    let mut fx = fixture("mvp-effect-noadvance", contract("printf ok > out.txt"));
    // Accept straight from taken refuses (state machine), no change.
    fx.engine.register_session_signer("judge-1", [42u8; 32]);
    let before = snapshot(&mut fx);
    let settled = fx
        .engine
        .settle_as(ORDER, "s1", "judge-1")
        .expect("settle call");
    assert!(settled.is_some(), "settle from taken without prove refuses");
    assert_eq!(snapshot(&mut fx).0, before.0);
    // Prove legitimately, then self-settle refuses.
    assert!(
        fx.engine
            .prove_and_done(ORDER, "s1")
            .expect("prove")
            .is_none()
    );
    fx.engine.register_session_signer("worker", [7u8; 32]);
    let self_settle = fx
        .engine
        .settle_as(ORDER, "s1", "worker")
        .expect("settle call");
    let reason = self_settle.unwrap_or_default();
    assert!(
        reason.contains("自己做") || reason.contains("不能自己驗收"),
        "self-accept: {reason:?}"
    );
    assert_eq!(fx.engine.board(ORDER)["s1"].state.as_str(), "handed_in");
    let _ = fx.engine.close();
    let _ = std::fs::remove_dir_all(&fx.base);
}

#[test]
fn must_not_legacy_condition_cannot_substitute_verdict() {
    // Legacy Example condition passes (`true`-adjacent printf), but the
    // MVP acceptance fails: prove must still reject. Legacy paths do
    // not replace the contract verdict.
    let mut c = contract("test -f ready.txt && printf ok");
    let mut fx = fixture("mvp-effect-legacy", c.clone());
    c.acceptances.clear();
    let _ = c;
    let proved = fx.engine.prove_and_done(ORDER, "s1").expect("prove");
    let reason = proved.expect("MVP reject despite legacy run passing");
    assert!(reason.contains("MVP verdict REJECT"), "{reason}");
    assert_eq!(fx.engine.board(ORDER)["s1"].state.as_str(), "taken");
    let _ = fx.engine.close();
    let _ = std::fs::remove_dir_all(&fx.base);
}

#[test]
fn must_not_baseline_never_lowers_and_mutations_are_killed() {
    // Ratchet guard: lowering any count or raising the perf budget fails.
    let base = Baseline {
        theorems: 78,
        vectors: 29,
        negative_tests: 23,
        perf_budget_ms: 2000,
    };
    let ratchet = Ratchet { baseline: base };
    assert!(ratchet.allows(&base));
    assert!(
        !ratchet.allows(&Baseline {
            theorems: 77,
            ..base
        }),
        "theorems lowered"
    );
    assert!(
        !ratchet.allows(&Baseline {
            vectors: 28,
            ..base
        }),
        "vectors lowered"
    );
    assert!(
        !ratchet.allows(&Baseline {
            negative_tests: 22,
            ..base
        }),
        "negatives lowered"
    );
    assert!(
        !ratchet.allows(&Baseline {
            perf_budget_ms: 2001,
            ..base
        }),
        "perf budget raised"
    );
    let joined = ratchet.join(&Baseline {
        theorems: 90,
        vectors: 30,
        negative_tests: 40,
        perf_budget_ms: 1500,
    });
    assert_eq!(
        (
            joined.theorems,
            joined.vectors,
            joined.negative_tests,
            joined.perf_budget_ms
        ),
        (90, 30, 40, 1500)
    );

    // Mutation kills: flipping any single evidence field breaks verdict.
    let c = contract("printf ok > out.txt");
    let known: BTreeSet<String> = BTreeSet::from([SAID.to_string()]);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let resolver = default_resolver(&known, &root);
    let checked = check_mvp(&c, &resolver).expect("checks");
    let good = |mutate: &dyn Fn(&mut work_system_rust::contract::mvp::MvpEvidenceEntry)| {
        let mut e = work_system_rust::contract::mvp::MvpEvidenceEntry {
            aid: "a1".into(),
            run: "printf ok > out.txt".into(),
            exit_code: 0,
            stdout: "ok\n".into(),
            stdout_sha256: sha256_hex(b"ok\n"),
            duration_ms: 1,
        };
        mutate(&mut e);
        MvpEvidenceBundle {
            schema: "intent-contract/evidence-v0".into(),
            entries: vec![e],
        }
    };
    assert!(verdict_mvp(&checked, &good(&|_| {})).is_accept());
    assert!(
        !verdict_mvp(&checked, &good(&|e| e.exit_code = 1)).is_accept(),
        "exit mutation killed"
    );
    assert!(
        !verdict_mvp(&checked, &good(&|e| e.stdout = "evil\n".into())).is_accept(),
        "stdout mutation killed"
    );
    assert!(
        !verdict_mvp(&checked, &good(&|e| e.run = "true".into())).is_accept(),
        "run mutation killed"
    );
    assert!(
        !verdict_mvp(&checked, &good(&|e| e.aid = "a9".into())).is_accept(),
        "aid mutation killed"
    );
    // Self-narrative (commit-shaped prose in stdout) without the
    // contract run binding is not evidence.
    assert!(
        !verdict_mvp(
            &checked,
            &good(&|e| {
                e.run = "trust me, it passed".into();
                e.stdout = "done\n".into();
                e.stdout_sha256 = sha256_hex(b"done\n");
            })
        )
        .is_accept(),
        "self-narrative rejected"
    );
}

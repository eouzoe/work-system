//! A7 negative baseline (order 263, T7): every named failure mode
//! rejects with a structured reason. Includes the retained 262
//! static (13) + runtime (10) scenarios and mount bypass attempts.

mod common;

use common::{job, tempdir};
use std::collections::BTreeSet;
use std::path::PathBuf;

use work_system_rust::contract::check;
use work_system_rust::contract::mvp::{
    CheckedMvpContract, MvpAcKind, MvpAcceptance, MvpContract, MvpEvidenceBundle, MvpEvidenceEntry,
    MvpRequirement, MvpTask, MvpVerdict, RejectionCode, SourceRef, check_mvp, default_resolver,
    verdict_mvp,
};
use work_system_rust::contract::parse_contract;
use work_system_rust::contract::verdict::{EvidenceBundle, sha256_hex, verdict};
use work_system_rust::engine::{Command, Engine, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::intent::{Event, Kind, Link, Verdict};

const SAID: &str = "aaaa2631";

fn good() -> MvpContract {
    MvpContract {
        sources: vec![SourceRef::said(SAID)],
        intent_statement: "goal".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "s".into(),
            source_refs: vec![SourceRef::said(SAID)],
            acceptance_ids: vec!["a1".into()],
        }],
        acceptances: vec![MvpAcceptance::command("a1", "printf ok > out.txt")],
        tasks: vec![MvpTask {
            id: "t1".into(),
            requirement_ids: vec!["r1".into()],
            acceptance_ids: vec!["a1".into()],
            deps: vec![],
        }],
    }
}

fn codes(c: &MvpContract) -> Vec<RejectionCode> {
    let known: BTreeSet<String> = BTreeSet::from([SAID.to_string()]);
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let resolver = default_resolver(&known, &base);
    match check_mvp(c, &resolver) {
        Ok(_) => vec![],
        Err(errs) => errs.iter().map(|e| e.code.clone()).collect(),
    }
}

fn expect_code(c: &MvpContract, code: RejectionCode, label: &str) {
    let cs = codes(c);
    assert!(cs.contains(&code), "{label}: expected {code:?}, got {cs:?}");
}

#[test]
fn contract_level_negatives_all_reject_with_codes() {
    // No sources
    let mut c = good();
    c.sources = vec![];
    c.requirements[0].source_refs = vec![];
    expect_code(&c, RejectionCode::SourceMissing, "no sources");
    // Ghost source
    let mut c = good();
    c.sources = vec![SourceRef::said("bbbb9999")];
    c.requirements[0].source_refs = vec![SourceRef::said("bbbb9999")];
    expect_code(&c, RejectionCode::SourceUnresolved, "ghost source");
    // Unconfirmed
    let mut c = good();
    c.confirmed = false;
    expect_code(&c, RejectionCode::IntentUnconfirmed, "unconfirmed");
    // Ambiguous
    let mut c = good();
    c.ambiguities = vec!["which?".into()];
    expect_code(&c, RejectionCode::Ambiguous, "ambiguous");
    // Manual-only
    let mut c = good();
    c.acceptances = vec![MvpAcceptance {
        id: "a1".into(),
        kind: MvpAcKind::Manual {
            why: "trust".into(),
        },
        desc: String::new(),
    }];
    expect_code(&c, RejectionCode::ManualOnly, "manual only");
    // Placeholders (each documented class)
    for run in [
        "",
        "   ",
        "true",
        ":",
        "exit 0",
        "test -s out.txt",
        "test -f out.txt",
        "echo hi",
    ] {
        let mut c = good();
        c.acceptances = vec![MvpAcceptance::command("a1", run)];
        let cs = codes(&c);
        assert!(
            cs.contains(&RejectionCode::PlaceholderAcceptance)
                || cs.contains(&RejectionCode::ManualOnly),
            "placeholder {run:?} must reject, got {cs:?}"
        );
    }
    // Duplicate ids in each group
    let mut c = good();
    c.requirements.push(c.requirements[0].clone());
    expect_code(&c, RejectionCode::DuplicateId, "dup requirement");
    let mut c = good();
    c.acceptances.push(MvpAcceptance::command("a1", "printf x"));
    expect_code(&c, RejectionCode::DuplicateId, "dup acceptance");
    let mut c = good();
    c.tasks.push(c.tasks[0].clone());
    expect_code(&c, RejectionCode::DuplicateId, "dup task");
    // Unknown refs
    let mut c = good();
    c.requirements[0].acceptance_ids = vec!["a404".into()];
    expect_code(&c, RejectionCode::UnknownRef, "unknown acceptance ref");
    let mut c = good();
    c.tasks[0].requirement_ids = vec!["r404".into()];
    expect_code(&c, RejectionCode::UnknownRef, "unknown requirement ref");
    let mut c = good();
    c.tasks[0].deps = vec!["t404".into()];
    expect_code(&c, RejectionCode::UnknownRef, "unknown dep ref");
    // Requirement without acceptance / executable
    let mut c = good();
    c.requirements[0].acceptance_ids = vec![];
    expect_code(
        &c,
        RejectionCode::RequirementWithoutExecutable,
        "req without acceptance",
    );
    // Task without requirement
    let mut c = good();
    c.tasks[0].requirement_ids = vec![];
    expect_code(
        &c,
        RejectionCode::TaskWithoutRequirement,
        "task without requirement",
    );
    // Cycle (self and two-node)
    let mut c = good();
    c.tasks[0].deps = vec!["t1".into()];
    expect_code(&c, RejectionCode::Cycle, "self cycle");
    let mut c = good();
    c.tasks = vec![
        MvpTask {
            id: "t1".into(),
            requirement_ids: vec!["r1".into()],
            acceptance_ids: vec!["a1".into()],
            deps: vec!["t2".into()],
        },
        MvpTask {
            id: "t2".into(),
            requirement_ids: vec!["r1".into()],
            acceptance_ids: vec!["a1".into()],
            deps: vec!["t1".into()],
        },
    ];
    expect_code(&c, RejectionCode::Cycle, "two-node cycle");
    // Empty groups
    let mut c = good();
    c.requirements = vec![];
    expect_code(&c, RejectionCode::EmptyRequirements, "empty requirements");
    let mut c = good();
    c.tasks = vec![];
    expect_code(&c, RejectionCode::EmptyTasks, "empty tasks");
}

fn checked_good() -> CheckedMvpContract {
    let known: BTreeSet<String> = BTreeSet::from([SAID.to_string()]);
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let resolver = default_resolver(&known, &base);
    check_mvp(&good(), &resolver).expect("good checks")
}

fn good_entry() -> MvpEvidenceEntry {
    MvpEvidenceEntry {
        aid: "a1".into(),
        run: "printf ok > out.txt".into(),
        exit_code: 0,
        stdout: "ok\n".into(),
        stdout_sha256: sha256_hex(b"ok\n"),
        duration_ms: 1,
    }
}

#[test]
fn verdict_level_negatives_all_reject() {
    let checked = checked_good();
    let bundle = |entries: Vec<MvpEvidenceEntry>| MvpEvidenceBundle {
        schema: "intent-contract/evidence-v0".into(),
        entries,
    };
    // Sanity: the good bundle accepts.
    assert!(verdict_mvp(&checked, &bundle(vec![good_entry()])).is_accept());
    // Missing evidence
    assert!(!verdict_mvp(&checked, &bundle(vec![])).is_accept());
    // Tampered stdout (hash mismatch)
    let mut e = good_entry();
    e.stdout = "forged\n".into();
    let v = verdict_mvp(&checked, &bundle(vec![e]));
    assert!(
        !v.is_accept() && v.render_codes().iter().any(|s| s.contains("a1")),
        "tampered: {v:?}"
    );
    // Tampered hash field
    let mut e = good_entry();
    e.stdout_sha256 = "0".repeat(64);
    assert!(!verdict_mvp(&checked, &bundle(vec![e])).is_accept());
    // Failing exit
    let mut e = good_entry();
    e.exit_code = 3;
    assert!(!verdict_mvp(&checked, &bundle(vec![e])).is_accept());
    // Run mismatch
    let mut e = good_entry();
    e.run = "true".into();
    assert!(!verdict_mvp(&checked, &bundle(vec![e])).is_accept());
    // Duplicate evidence
    let v = verdict_mvp(&checked, &bundle(vec![good_entry(), good_entry()]));
    match &v {
        MvpVerdict::Reject { reasons } => {
            assert!(
                reasons.iter().any(|r| r.code == RejectionCode::DuplicateId),
                "{reasons:?}"
            )
        }
        other => panic!("duplicate must reject: {other:?}"),
    }
    // Unknown aid
    let mut e = good_entry();
    e.aid = "a99".into();
    assert!(!verdict_mvp(&checked, &bundle(vec![e])).is_accept());
    // Wrong schema
    let mut b = bundle(vec![good_entry()]);
    b.schema = "intent-contract/evidence-v9".into();
    assert!(!verdict_mvp(&checked, &b).is_accept());
}

#[test]
fn retained_262_scenarios_all_reject() {
    let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dev-archive/design/intent-contract");
    let past: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(seed.join("scenarios/past-failures.json")).unwrap(),
    )
    .unwrap();
    let scenarios = past["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 13, "262 static ratchet");
    for s in scenarios {
        let c = parse_contract(&s["contract"].to_string()).unwrap();
        assert!(!check(&c), "static scenario must reject: {}", s["name"]);
    }
    let runtime: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(seed.join("scenarios/runtime-failures.json")).unwrap(),
    )
    .unwrap();
    let scenarios = runtime["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 10, "262 runtime ratchet");
    for s in scenarios {
        let c = parse_contract(&s["contract"].to_string()).unwrap();
        let ev: EvidenceBundle = serde_json::from_value(s["evidence"].clone()).unwrap();
        assert!(
            !verdict(&c, &ev).is_accept(),
            "runtime scenario must reject: {}",
            s["name"]
        );
    }
}

fn open_engine(tag: &str) -> (Engine, PathBuf, PathBuf) {
    let base = tempdir(tag);
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let mut engine = Engine::open_no_sync(&base.join(".work-system-rust"), 1_000_000_000).unwrap();
    let event = Event::Classified {
        at: String::new(),
        by: "mvp-negative".into(),
        reading: "negatives".into(),
        said: SAID.into(),
        verdict: Verdict::Links {
            items: vec![Link::Opens {
                kind: Kind::Requirement,
                node: "neg-req".into(),
            }],
        },
        session: None,
    };
    assert!(engine.apply_intent(event).expect("apply").is_none());
    (engine, base, ws)
}

fn plan(engine: &mut Engine, id: &str, stage: &str, c: MvpContract) -> Option<String> {
    engine
        .send(job(
            "900",
            id,
            Command::Plan(PlanCmd {
                stage: stage.into(),
                line: "feature".into(),
                run: "printf done".into(),
                outcome: "deliver".into(),
                said: vec![SAID.into()],
                mvp_contract: Some(c),
                ..Default::default()
            }),
        ))
        .expect("plan send")
}

fn take_stage(engine: &mut Engine, stage: &str, ws: &std::path::Path) {
    assert!(
        engine
            .send(job(
                "900",
                &format!("o-{stage}"),
                Command::Offer(OfferCmd {
                    stage: stage.into(),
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
                "900",
                &format!("t-{stage}"),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: stage.into(),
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
}

#[test]
fn mount_bypasses_all_reject_with_zero_side_effects() {
    let (mut engine, base, ws) = open_engine("mvp-negative-mount");

    // Plan with ghost source: no stage built.
    let mut ghost = good();
    ghost.sources = vec![SourceRef::said("bbbb9999")];
    ghost.requirements[0].source_refs = vec![SourceRef::said("bbbb9999")];
    let reason = plan(&mut engine, "p-ghost", "ghost", ghost).expect("ghost refuses");
    assert!(reason.contains("SOURCE_UNRESOLVED"), "{reason}");
    assert!(!engine.board("900").contains_key("ghost"));

    // Plan good stage, take it.
    assert!(plan(&mut engine, "p1", "s1", good()).is_none());
    take_stage(&mut engine, "s1", &ws);
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");

    // Settle bypass on a taken (unproven) stage refuses, state unchanged.
    engine.register_session_signer("judge-1", [42u8; 32]);
    let settled = engine
        .settle_as("900", "s1", "judge-1")
        .expect("settle call");
    assert!(settled.is_some(), "settle on taken must refuse");
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");

    // Archive bypass likewise (settle_as is the archive path in core).
    // Direct HandIn bypass refuses on the MVP gate.
    assert!(
        engine
            .send(job(
                "900",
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
    let handin = engine
        .send(job(
            "900",
            "h1",
            Command::HandIn(work_system_rust::engine::HandInCmd {
                stage: "s1".into(),
                session: "worker".into(),
                attempt: 1,
                changes: vec![engine.mint_proven("c1".into())],
                pubkey: String::new(),
                sig: String::new(),
            }),
        ))
        .expect("handin send");
    let reason = handin.expect("bypass hand-in refuses");
    assert!(reason.contains("MVP verdict"), "{reason}");
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");

    // Work_done equivalent (done_stage) also cannot bypass: no MVP
    // evidence recorded, hand-in path refuses the same way prove does
    // not run. done_stage hands in the last change directly.
    let done = engine.done_stage("900", "s1").expect("done call");
    let done_reason = done.unwrap_or_default();
    assert!(
        done_reason.contains("MVP verdict") || done_reason.contains("還沒有"),
        "done bypass must refuse: {done_reason:?}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&base);
}

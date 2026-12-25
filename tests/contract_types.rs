//! A2 type/schema/source baseline (order 263, T2).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use work_system_rust::contract::mvp::{
    Baseline, CheckedMvpContract, DogfoodRecord, MvpAcKind, MvpAcceptance, MvpContract,
    MvpEvidenceBundle, MvpRequirement, MvpTask, Ratchet, RejectionCode, SourceRef, ValidatedOrder,
    check_mvp, contract_digest, default_resolver, is_placeholder_run, resolve_source,
    validate_order_263_strict, validate_order_strict,
};
use work_system_rust::contract::order::validate_value;
use work_system_rust::contract::parse_contract;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn known_said() -> BTreeSet<String> {
    BTreeSet::from(["43b6af1f".to_string(), "30985328".to_string()])
}

fn good_contract() -> MvpContract {
    MvpContract {
        sources: vec![SourceRef::said("43b6af1f")],
        intent_statement: "MVP gate".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "gate works".into(),
            source_refs: vec![SourceRef::said("43b6af1f")],
            acceptance_ids: vec!["a1".into()],
        }],
        acceptances: vec![MvpAcceptance::command("a1", "cargo test --locked --lib")],
        tasks: vec![MvpTask {
            id: "t1".into(),
            requirement_ids: vec!["r1".into()],
            acceptance_ids: vec!["a1".into()],
            deps: vec![],
        }],
    }
}

fn check_good(
    c: &MvpContract,
) -> Result<CheckedMvpContract, Vec<work_system_rust::contract::mvp::MvpRejection>> {
    let known = known_said();
    let base = manifest();
    let resolver = default_resolver(&known, &base);
    check_mvp(c, &resolver)
}

#[test]
fn closed_types_exist_and_good_contract_checks() {
    let c = good_contract();
    let checked = check_good(&c).expect("good contract checks");
    assert_eq!(checked.digest, contract_digest(&c));
    assert_eq!(checked.digest.len(), 64);
    // Baseline/Ratchet/DogfoodRecord/ValidatedOrder presence (R6 list).
    let ratchet = Ratchet {
        baseline: Baseline {
            theorems: 78,
            vectors: 29,
            negative_tests: 23,
            perf_budget_ms: 2000,
        },
    };
    let joined = ratchet.join(&Baseline {
        theorems: 80,
        vectors: 29,
        negative_tests: 30,
        perf_budget_ms: 1500,
    });
    assert_eq!(joined.theorems, 80);
    assert_eq!(joined.perf_budget_ms, 1500);
    assert!(ratchet.allows(&joined));
    assert!(!ratchet.allows(&Baseline {
        theorems: 1,
        vectors: 29,
        negative_tests: 23,
        perf_budget_ms: 2000,
    }));
    let rec = DogfoodRecord {
        task_id: "df-1".into(),
        sources: vec![SourceRef::said("43b6af1f")],
        contract_digest: checked.digest.clone(),
        attempts: 1,
        verdicts: vec!["accept".into()],
        rejection_codes: vec![],
        acceptance_runs: vec![],
        exit_code: 0,
        stdout_sha256: "x".into(),
        duration_ms: 1,
        wall_time_ms: 2,
        mcp_call_count: 3,
        friction: vec![],
        human_confirmation: "self".into(),
    };
    assert_eq!(rec.task_id, "df-1");
    let order = ValidatedOrder {
        id: "263".into(),
        value: serde_json::json!({"id": "263"}),
    };
    assert_eq!(order.id, "263");
    let _spec: Option<work_system_rust::contract::mvp::OrderSpec> = None;
    let _empty_evidence = MvpEvidenceBundle::empty();
}

#[test]
fn unknown_fields_rejected_seed_and_mvp() {
    // Seed RawContract (262 mirror): unknown top/nested fields, unknown kind.
    let ok = r#"{
      "intent": {"iid": 1, "sources": [100], "statement": "goal", "ambiguities": [], "confirmed": true},
      "reqs": [{"rid": 1, "statement": "do", "sources": [100], "acceptanceIds": [1]}],
      "accs": [{"aid": 1, "kind": {"kind": "command", "run": "cargo test"}, "desc": "t"}],
      "tasks": [{"tid": 1, "intentId": 1, "requirementIds": [1], "acceptanceIds": [1], "deps": []}]
    }"#;
    assert!(parse_contract(ok).is_ok());
    let bad_top = ok.replacen("\"intent\":", "\"bogus\": 1, \"intent\":", 1);
    assert!(
        parse_contract(&bad_top).is_err(),
        "unknown top field must reject"
    );
    let bad_nested = ok.replacen(
        "\"statement\": \"goal\"",
        "\"statement\": \"goal\", \"extra\": 1",
        1,
    );
    assert!(
        parse_contract(&bad_nested).is_err(),
        "unknown nested field must reject"
    );
    let bad_kind = ok.replacen("\"command\"", "\"other\"", 1);
    assert!(
        parse_contract(&bad_kind).is_err(),
        "unknown kind must reject"
    );

    // MVP contract: unknown field + unknown source kind must reject at parse.
    let good_json = serde_json::to_string(&good_contract()).unwrap();
    assert!(serde_json::from_str::<MvpContract>(&good_json).is_ok());
    let mut v: serde_json::Value = serde_json::from_str(&good_json).unwrap();
    v["bogus"] = serde_json::json!(1);
    assert!(
        serde_json::from_value::<MvpContract>(v.clone()).is_err(),
        "MVP unknown field must reject"
    );
    let mut v2: serde_json::Value = serde_json::from_str(&good_json).unwrap();
    v2["sources"][0]["kind"] = serde_json::json!("telepathy");
    assert!(
        serde_json::from_value::<MvpContract>(v2).is_err(),
        "unknown source kind must reject"
    );
}

#[test]
fn forbid_unsafe_in_contract_module() {
    let mod_rs = std::fs::read_to_string(manifest().join("src/contract/mod.rs")).unwrap();
    assert!(
        mod_rs.contains("#![forbid(unsafe_code)]"),
        "contract module must forbid unsafe"
    );
    for name in ["mod.rs", "mvp.rs", "runner.rs", "verdict.rs", "order.rs"] {
        let text = std::fs::read_to_string(manifest().join("src/contract").join(name)).unwrap();
        for banned in ["unsafe {", "unsafe fn", "unsafe impl", "unsafe extern"] {
            assert!(
                !text.contains(banned),
                "src/contract/{name} contains {banned:?}"
            );
        }
    }
}

#[test]
fn source_resolution_real_and_ghost() {
    // Real anchor: first corpus msg_id resolves when in the known set.
    let corpus = std::fs::read_to_string(manifest().join("dev-archive/design/lab/corpus.jsonl"))
        .expect("corpus readable");
    let first: serde_json::Value = serde_json::from_str(corpus.lines().next().unwrap()).unwrap();
    let msg_id = first["msg_id"].as_str().unwrap().to_string();
    let known: BTreeSet<String> = BTreeSet::from([msg_id.clone()]);
    assert!(resolve_source(
        &SourceRef::cid(&msg_id),
        &known,
        &manifest()
    ));
    assert!(!resolve_source(
        &SourceRef::cid("msg_ghost_does_not_exist"),
        &known,
        &manifest()
    ));
    // Path source: real file resolves, missing file does not.
    assert!(resolve_source(
        &SourceRef::path("Cargo.toml"),
        &known,
        &manifest()
    ));
    assert!(!resolve_source(
        &SourceRef::path("definitely/missing-263-ghost.txt"),
        &known,
        &manifest()
    ));
    // Ghost said in a contract rejects with SOURCE_UNRESOLVED.
    let mut c = good_contract();
    c.sources = vec![SourceRef::said("deadbeef")];
    c.requirements[0].source_refs = vec![SourceRef::said("deadbeef")];
    let errs = check_good(&c).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.code == RejectionCode::SourceUnresolved),
        "ghost source must reject SOURCE_UNRESOLVED, got {errs:?}"
    );
}

#[test]
fn mvp_negative_contract_cases() {
    let codes = |c: &MvpContract| -> Vec<RejectionCode> {
        match check_good(c) {
            Ok(_) => vec![],
            Err(errs) => errs.iter().map(|e| e.code.clone()).collect(),
        }
    };
    // Unconfirmed
    let mut c = good_contract();
    c.confirmed = false;
    assert!(codes(&c).contains(&RejectionCode::IntentUnconfirmed));
    // Ambiguous
    let mut c = good_contract();
    c.ambiguities = vec!["which one?".into()];
    assert!(codes(&c).contains(&RejectionCode::Ambiguous));
    // Missing sources
    let mut c = good_contract();
    c.sources = vec![];
    c.requirements[0].source_refs = vec![];
    assert!(codes(&c).contains(&RejectionCode::SourceMissing));
    // Duplicate acceptance id
    let mut c = good_contract();
    c.acceptances
        .push(MvpAcceptance::command("a1", "cargo test --lib"));
    assert!(codes(&c).contains(&RejectionCode::DuplicateId));
    // Unknown ref
    let mut c = good_contract();
    c.tasks[0].acceptance_ids = vec!["a404".into()];
    assert!(codes(&c).contains(&RejectionCode::UnknownRef));
    // Cycle
    let mut c = good_contract();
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
    assert!(codes(&c).contains(&RejectionCode::Cycle));
    // Manual-only
    let mut c = good_contract();
    c.acceptances = vec![MvpAcceptance {
        id: "a1".into(),
        kind: MvpAcKind::Manual {
            why: "trust me".into(),
        },
        desc: String::new(),
    }];
    let cs = codes(&c);
    assert!(
        cs.contains(&RejectionCode::ManualOnly),
        "manual-only must reject, got {cs:?}"
    );
    // Placeholders
    for run in [
        "true",
        ":",
        "exit 0",
        "test -s out.txt",
        "echo hello",
        "   ",
    ] {
        assert!(is_placeholder_run(run), "placeholder expected: {run:?}");
        let mut c = good_contract();
        c.acceptances = vec![MvpAcceptance::command("a1", run)];
        let cs = codes(&c);
        assert!(
            cs.contains(&RejectionCode::PlaceholderAcceptance)
                || cs.contains(&RejectionCode::ManualOnly),
            "placeholder {run:?} must reject, got {cs:?}"
        );
    }
    assert!(!is_placeholder_run("cargo test --locked"));
    assert!(!is_placeholder_run("echo hello && cargo test"));
}

fn load_order(rel: &str) -> serde_json::Value {
    serde_json::from_str(
        &std::fs::read_to_string(manifest().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}")),
    )
    .unwrap()
}

#[test]
fn order_validator_seed_and_strict_263() {
    // Seed validator: 262 passes, wave mutation caught (262 baseline retained).
    let mut d262 = load_order("dev-archive/orders/plan/262-mvp-intent-contract-loop.json");
    assert!(
        validate_value(&d262).is_empty(),
        "262 must pass seed validator"
    );
    d262["tasks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["id"] == "T4")
        .unwrap()["wave"] = serde_json::json!(0);
    let msgs: Vec<String> = validate_value(&d262)
        .into_iter()
        .map(|x| x.message)
        .collect();
    assert!(
        msgs.contains(&"task T4 wave mismatch: task=0 plan=1".to_string()),
        "wave mutation must be caught: {msgs:?}"
    );

    // Strict validator: 263 itself passes.
    let d263 = load_order("dev-archive/orders/plan/263-mvp-redeclaration.json");
    let validated = validate_order_263_strict(&d263)
        .unwrap_or_else(|e| panic!("263 must pass strict validator: {e:?}"));
    assert_eq!(validated.id, "263");

    // Strict: unknown top-level field rejects.
    let mut bad = d263.clone();
    bad.as_object_mut()
        .unwrap()
        .insert("bogusField".into(), serde_json::json!(1));
    let diags = validate_order_strict(&bad);
    assert!(
        diags.iter().any(|d| d.code == "UNKNOWN_FIELD"),
        "unknown field must reject: {diags:?}"
    );

    // Strict: placeholder acceptance rejects (mutation anchor).
    let mut bad2 = d263.clone();
    bad2["acceptance"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|a| a["id"] == "A1")
        .unwrap()["run"] = serde_json::json!("true");
    let diags2 = validate_order_strict(&bad2);
    assert!(
        diags2.iter().any(|d| d.code == "PLACEHOLDER_ACCEPTANCE"),
        "placeholder acceptance must reject: {diags2:?}"
    );

    // Strict: required-field deletion rejects via seed validator.
    let mut bad3 = d263.clone();
    bad3.as_object_mut().unwrap().remove("goal");
    assert!(
        !validate_order_strict(&bad3).is_empty(),
        "missing goal must reject"
    );

    let _ = Path::new("unused");
}

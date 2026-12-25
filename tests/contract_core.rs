//! A3 check/runner/verdict mirror, conformance, evidence, flake fix
//! (order 263, T3). Ports the 262 vectors/scenarios to the main crate
//! and adds the strict MVP runner/verdict path.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use work_system_rust::contract::mvp::{
    MvpAcceptance, MvpContract, MvpEvidenceBundle, MvpRequirement, MvpTask, SourceRef, check_mvp,
    default_resolver, run_mvp_with_timeout, verdict_mvp,
};
use work_system_rust::contract::parse_contract;
use work_system_rust::contract::runner::run_contract_with_timeout;
use work_system_rust::contract::verdict::{
    EVIDENCE_SCHEMA, EvidenceBundle, VerdictOutcome, sha256_hex, verdict,
};
use work_system_rust::contract::{RawContract, check};

fn seed_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dev-archive/design/intent-contract")
}

fn tempdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mvp-contract-core-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn contract_json(run: &str) -> String {
    serde_json::json!({
        "intent": {"iid": 1, "sources": [100], "statement": "goal", "ambiguities": [], "confirmed": true},
        "reqs": [{"rid": 1, "statement": "do", "sources": [100], "acceptanceIds": [1]}],
        "accs": [{"aid": 1, "kind": {"kind": "command", "run": run}, "desc": "acc"}],
        "tasks": [{"tid": 1, "intentId": 1, "requirementIds": [1], "acceptanceIds": [1], "deps": []}]
    })
    .to_string()
}

fn load_json(rel: &str) -> serde_json::Value {
    serde_json::from_str(
        &fs::read_to_string(seed_dir().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}")),
    )
    .unwrap()
}

#[test]
fn lean_conformance_vectors_retained() {
    let v = load_json("vectors/intent-contract-v0.json");
    let vectors = v["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), 15, "262 ratchet: 15 conformance vectors");
    for item in vectors {
        let name = item["name"].as_str().unwrap();
        let expected = item["expected"].as_bool().unwrap();
        let c: RawContract = parse_contract(&item["contract"].to_string()).expect("parse vector");
        assert_eq!(check(&c), expected, "vector {name}");
    }
}

#[test]
fn verdict_vectors_retained() {
    let v = load_json("vectors/verdict-v0.json");
    let vectors = v["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), 14, "262 ratchet: 14 verdict vectors");
    for item in vectors {
        let name = item["name"].as_str().unwrap();
        let expected = item["expected_accept"].as_bool().unwrap();
        let c = parse_contract(&item["contract"].to_string()).unwrap();
        let ev: EvidenceBundle = serde_json::from_value(item["evidence"].clone()).unwrap();
        let outcome = verdict(&c, &ev);
        assert_eq!(outcome.is_accept(), expected, "vector {name}: {outcome:?}");
        if !expected {
            match &outcome {
                VerdictOutcome::Reject { reasons } => {
                    assert!(!reasons.is_empty(), "vector {name} reject reasons");
                }
                VerdictOutcome::Accept => panic!("vector {name} must reject"),
            }
        }
    }
    assert_eq!(
        sha256_hex(b"hello\n"),
        "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
    );
    let example: EvidenceBundle = serde_json::from_str(
        &fs::read_to_string(seed_dir().join("vectors/evidence-example.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(example.schema, EVIDENCE_SCHEMA);
    assert_eq!(
        sha256_hex(example.entries[0].stdout.as_bytes()),
        example.entries[0].stdout_sha256
    );
}

#[test]
fn past_failure_scenarios_retained() {
    let v = load_json("scenarios/past-failures.json");
    let scenarios = v["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 13, "262 ratchet: 13 static scenarios");
    for s in scenarios {
        let name = s["name"].as_str().unwrap();
        let c = parse_contract(&s["contract"].to_string()).unwrap();
        assert!(!check(&c), "past failure must reject: {name}");
    }
    let v = load_json("scenarios/runtime-failures.json");
    let scenarios = v["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 10, "262 ratchet: 10 runtime scenarios");
    for s in scenarios {
        let name = s["name"].as_str().unwrap();
        let c = parse_contract(&s["contract"].to_string()).unwrap();
        let ev: EvidenceBundle = serde_json::from_value(s["evidence"].clone()).unwrap();
        assert!(
            !verdict(&c, &ev).is_accept(),
            "runtime failure must reject: {name}"
        );
    }
}

#[test]
fn runner_library_binds_real_output() {
    let dir = tempdir("library");
    let c = parse_contract(&contract_json("printf hello-mvp")).unwrap();
    let ev = run_contract_with_timeout(&c, &dir, Duration::from_secs(5)).unwrap();
    assert_eq!(ev.entries.len(), 1);
    assert_eq!(ev.entries[0].exit_code, 0);
    assert_eq!(ev.entries[0].stdout, "hello-mvp");
    assert_eq!(
        ev.entries[0].stdout_sha256,
        sha256_hex(ev.entries[0].stdout.as_bytes())
    );
    assert!(verdict(&c, &ev).is_accept());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runner_failing_and_tampered_reject() {
    let dir = tempdir("failtamper");
    let c = parse_contract(&contract_json("printf hi; exit 3")).unwrap();
    let ev = run_contract_with_timeout(&c, &dir, Duration::from_secs(5)).unwrap();
    assert_eq!(ev.entries[0].exit_code, 3);
    match verdict(&c, &ev) {
        VerdictOutcome::Reject { reasons } => assert!(
            reasons.iter().any(|r| r.code == "EVIDENCE_BAD_EXIT"),
            "{reasons:?}"
        ),
        VerdictOutcome::Accept => panic!("failing command must reject"),
    }
    // Tamper stdout after the fact: hash must mismatch.
    let c2 = parse_contract(&contract_json("printf hello-mvp")).unwrap();
    let mut ev2 = run_contract_with_timeout(&c2, &dir, Duration::from_secs(5)).unwrap();
    ev2.entries[0].stdout = "forged\n".into();
    match verdict(&c2, &ev2) {
        VerdictOutcome::Reject { reasons } => assert!(
            reasons.iter().any(|r| r.code == "EVIDENCE_HASH_MISMATCH"),
            "{reasons:?}"
        ),
        VerdictOutcome::Accept => panic!("tampered evidence must reject"),
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runner_manual_only_refused_and_non_utf8_reverifies() {
    let dir = tempdir("manual-nonutf8");
    let manual = serde_json::json!({
        "intent": {"iid": 1, "sources": [100], "statement": "goal", "ambiguities": [], "confirmed": true},
        "reqs": [{"rid": 1, "statement": "do", "sources": [100], "acceptanceIds": [1]}],
        "accs": [{"aid": 1, "kind": {"kind": "manual", "why": "trust me"}, "desc": "acc"}],
        "tasks": [{"tid": 1, "intentId": 1, "requirementIds": [1], "acceptanceIds": [1], "deps": []}]
    })
    .to_string();
    let c = parse_contract(&manual).unwrap();
    assert!(run_contract_with_timeout(&c, &dir, Duration::from_secs(5)).is_err());

    let c2 = parse_contract(&contract_json("printf '\\377ok'")).unwrap();
    let ev = run_contract_with_timeout(&c2, &dir, Duration::from_secs(5)).unwrap();
    assert!(
        verdict(&c2, &ev).is_accept(),
        "non-UTF8 evidence must re-verify"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runner_timeout_records_minus_one_without_long_wait() {
    let dir = tempdir("timeout");
    let c = parse_contract(&contract_json("sleep 10")).unwrap();
    let start = Instant::now();
    let ev = run_contract_with_timeout(&c, &dir, Duration::from_secs(1)).unwrap();
    // Deterministic separation: timeout is 10s, bound is 5s (load margin).
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "must time out near 1s"
    );
    assert_eq!(ev.entries[0].exit_code, -1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn background_grandchild_does_not_block_runner() {
    // Flake fix (262): the grandchild sleeps 5s; a runner that waited
    // for it would take >=5s. Asserting <4s separates the two cases
    // deterministically without a load-sensitive 1.5s bound.
    let dir = tempdir("grandchild");
    let marker = dir.join("grandchild-marker");
    let run = format!("(sleep 5; touch {}) & printf done", marker.display());
    let c = parse_contract(&contract_json(&run)).unwrap();
    let start = Instant::now();
    let ev = run_contract_with_timeout(&c, &dir, Duration::from_secs(10)).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "runner must not wait for background grandchild (elapsed {:?})",
        start.elapsed()
    );
    assert_eq!(ev.entries[0].exit_code, 0);
    assert_eq!(ev.entries[0].stdout, "done");
    let _ = fs::remove_dir_all(&dir);
}

fn good_mvp(run: &str) -> MvpContract {
    MvpContract {
        sources: vec![SourceRef::said("43b6af1f")],
        intent_statement: "goal".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "s".into(),
            source_refs: vec![SourceRef::said("43b6af1f")],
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

#[test]
fn mvp_strict_runner_and_verdict() {
    let dir = tempdir("mvpstrict");
    let known: BTreeSet<String> = BTreeSet::from(["43b6af1f".to_string()]);
    let resolver = default_resolver(&known, Path::new("."));
    // Real command acceptance (writes a file, then verifies content).
    let c = good_mvp("printf mvp-ok > out.txt && grep -q mvp-ok out.txt");
    let checked = check_mvp(&c, &resolver).expect("checks");
    let ev = run_mvp_with_timeout(&checked, &dir, Duration::from_secs(5)).unwrap();
    assert_eq!(ev.entries.len(), 1);
    assert_eq!(ev.entries[0].aid, "a1");
    assert!(verdict_mvp(&checked, &ev).is_accept());

    // Empty evidence rejects.
    let empty = MvpEvidenceBundle::empty();
    assert!(!verdict_mvp(&checked, &empty).is_accept());

    // Placeholder acceptance never reaches the runner.
    let bad = good_mvp("true");
    assert!(check_mvp(&bad, &resolver).is_err());
    let _ = fs::remove_dir_all(&dir);
}

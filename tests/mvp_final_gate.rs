//! A14 final gate (order 263, T11): ratchet monotonicity against
//! mvp-baseline.json, frozen-lock hash recomputation (canonical
//! JSON: sorted keys, compact separators, UTF-8 — the same recipe
//! that produced 263-lock.json), mount integrity, no external .py
//! gates, perf-baseline adherence, and report claim structure.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(manifest().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    work_system_rust::contract::verdict::sha256_hex(bytes)
}

/// Canonical JSON matching the lock producer: object keys sorted,
/// compact separators, non-ASCII kept raw (UTF-8).
fn canon(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "null".into(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => serde_json::to_string(s).unwrap(),
        serde_json::Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canon).collect();
            format!("[{}]", parts.join(","))
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", serde_json::to_string(k).unwrap(), canon(&map[*k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

fn canon_hash(v: &serde_json::Value) -> String {
    sha256_hex(canon(v).as_bytes())
}

fn find_file_named(dir: &Path, name: &str) -> Option<PathBuf> {
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut subdirs = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() && p.file_name().is_some_and(|n| n == name) {
                return Some(p);
            }
            if p.is_dir() {
                subdirs.push(p);
            }
        }
        for sub in subdirs {
            if let Some(found) = find_file_named(&sub, name) {
                return Some(found);
            }
        }
    }
    None
}

#[test]
fn frozen_lock_hashes_recompute() {
    let order: serde_json::Value =
        serde_json::from_str(&read("dev-archive/orders/plan/263-mvp-redeclaration.json")).unwrap();
    let lock: serde_json::Value =
        serde_json::from_str(&read("dev-archive/orders/plan/263-lock.json")).unwrap();
    let hashes = lock["hashes"].as_object().expect("lock hashes");
    assert!(
        lock["overall_sha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64),
        "overall present"
    );

    // Field hashes over the order document (tasks_definitions strips
    // the mutable status progress field).
    for (key, locked) in hashes {
        let locked = locked.as_str().unwrap();
        if key == "tasks_definitions" {
            let mut tasks = order["tasks"].clone();
            for t in tasks.as_array_mut().unwrap() {
                t.as_object_mut().unwrap().remove("status");
            }
            assert_eq!(canon_hash(&tasks), locked, "tasks_definitions lock hash");
            continue;
        }
        if key == "failure_register_ids" {
            let fr: serde_json::Value =
                serde_json::from_str(&read("dev-archive/design/failure-register.json")).unwrap();
            let entries = fr
                .get("entries")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]));
            let ids: Vec<serde_json::Value> = entries
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e.get("id").cloned().unwrap_or(serde_json::Value::Null))
                .collect();
            assert_eq!(
                canon_hash(&serde_json::Value::Array(ids)),
                locked,
                "failure ids lock hash"
            );
            continue;
        }
        if key.contains('.') {
            // Locked file contents by basename (dev-archive/ or tests/).
            let path = find_file_named(&manifest().join("dev-archive"), key)
                .or_else(|| find_file_named(&manifest().join("tests"), key))
                .unwrap_or_else(|| panic!("locked file {key} not found under dev-archive/tests"));
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(sha256_hex(&bytes), locked, "file lock hash {key}");
            continue;
        }
        let value = order
            .get(key)
            .unwrap_or_else(|| panic!("263 missing locked field {key}"));
        assert_eq!(canon_hash(value), locked, "field lock hash {key}");
    }
    let _ = BTreeMap::<String, String>::new();
}

fn count_theorems(rel: &str) -> usize {
    read(rel)
        .lines()
        .filter(|l| l.trim_start().starts_with("theorem "))
        .count()
}

fn count_tests(rel: &str) -> usize {
    read(rel).matches("#[test]").count()
}

#[test]
fn ratchet_baseline_monotonic() {
    let baseline: serde_json::Value =
        serde_json::from_str(&read("dev-archive/design/mvp-baseline.json")).unwrap();
    let intent_n = count_theorems("dev-archive/design/lean/WorkKernel/IntentContract.lean");
    let mvp_n = count_theorems("dev-archive/design/lean/WorkKernel/MvpGate.lean");
    let intent_min = baseline["formal"]["intent_contract_theorems_min"]
        .as_u64()
        .unwrap();
    let mvp_min = baseline["formal"]["mvp_gate_theorems_min"]
        .as_u64()
        .unwrap();
    assert!(
        (intent_n as u64) >= intent_min,
        "IntentContract theorems {intent_n} < {intent_min}"
    );
    assert!(
        (mvp_n as u64) >= mvp_min,
        "MvpGate theorems {mvp_n} < {mvp_min}"
    );
    assert_eq!(
        baseline["formal"]["total_theorems_min"].as_u64().unwrap(),
        intent_min + mvp_min,
        "baseline total is the frozen sum"
    );

    // Conformance vector counts (262 retention).
    let intent_vectors: serde_json::Value = serde_json::from_str(&read(
        "dev-archive/design/intent-contract/vectors/intent-contract-v0.json",
    ))
    .unwrap();
    let verdict_vectors: serde_json::Value = serde_json::from_str(&read(
        "dev-archive/design/intent-contract/vectors/verdict-v0.json",
    ))
    .unwrap();
    assert!(
        (intent_vectors["vectors"].as_array().unwrap().len() as u64)
            >= baseline["vectors"]["intent-contract-v0_cases_min"]
                .as_u64()
                .unwrap()
    );
    assert!(
        (verdict_vectors["vectors"].as_array().unwrap().len() as u64)
            >= baseline["vectors"]["verdict-v0_cases_min"]
                .as_u64()
                .unwrap()
    );

    // Per-file test counts for every 263 gate file.
    let tests_obj = baseline["tests"].as_object().expect("baseline tests");
    for (file, min) in tests_obj {
        if file.starts_with('_') {
            continue; // aggregate counters handled below, not file paths
        }
        let n = count_tests(file);
        assert!(
            (n as u64) >= min.as_u64().unwrap(),
            "{file} tests {n} below ratchet {}",
            min.as_u64().unwrap()
        );
    }
    // Existing test files are retained (count of tests/*.rs).
    let test_files = std::fs::read_dir(manifest().join("tests"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
        .count();
    assert!(
        (test_files as u64) >= baseline["tests"]["_test_files_min"].as_u64().unwrap(),
        "test files {test_files} below ratchet"
    );

    // Perf baseline: measured values within thresholds.
    let perf: serde_json::Value =
        serde_json::from_str(&read("dev-archive/design/mvp-perf-baseline.json")).unwrap();
    for (metric, threshold) in perf["thresholds"].as_object().unwrap() {
        if let Some(measured) = perf["metrics"].get(metric) {
            let m = measured.as_f64().unwrap();
            let t = threshold.as_f64().unwrap();
            assert!(m <= t, "perf {metric}: measured {m} > threshold {t}");
        }
    }
}

#[test]
fn mount_integrity_and_no_external_py_gates() {
    let execute = read("src/engine/execute.rs");
    assert!(
        execute.contains("gate_mvp_plan"),
        "engine plan gate present"
    );
    assert!(
        execute.contains("gate_mvp_bound"),
        "engine bound-stage gate present"
    );
    assert!(
        read("src/mcp.rs").contains("mvpContract"),
        "MCP surface accepts mvpContract"
    );
    assert!(
        read("src/contract/mvp.rs").contains("check_mvp"),
        "contract module present"
    );
    let prove = read("src/engine/prove.rs");
    assert!(
        prove.contains("run_mvp_evidence"),
        "prove path runs contract runner"
    );

    // No .py execution anywhere in the new gate tests. The two guard
    // files (mvp_reuse.rs, mvp_final_gate.rs) encode the ban literals
    // themselves and are excluded from this literal scan.
    for name in [
        "tests/formal_gate.rs",
        "tests/contract_types.rs",
        "tests/contract_core.rs",
        "tests/mvp_engine_gate.rs",
        "tests/mvp_mcp.rs",
        "tests/mvp_correct.rs",
        "tests/mvp_negative.rs",
        "tests/mvp_effect.rs",
        "tests/mvp_perf.rs",
        "tests/mvp_dogfood.rs",
        "tests/mvp_source_matrix.rs",
    ] {
        let text = read(name);
        assert!(!text.contains("python3"), "{name} must not spawn python");
        assert!(
            !text.contains("Command::new(\"python"),
            "{name} must not spawn python"
        );
    }
    // No #[ignore] in the new gate files (this guard file encodes the
    // ban literal itself, so it is excluded from the literal scan).
    for name in [
        "tests/formal_gate.rs",
        "tests/contract_types.rs",
        "tests/contract_core.rs",
        "tests/mvp_engine_gate.rs",
        "tests/mvp_mcp.rs",
        "tests/mvp_correct.rs",
        "tests/mvp_negative.rs",
        "tests/mvp_effect.rs",
        "tests/mvp_perf.rs",
        "tests/mvp_dogfood.rs",
        "tests/mvp_reuse.rs",
        "tests/mvp_source_matrix.rs",
    ] {
        assert!(
            !read(name).contains("#[ignore"),
            "{name} must not ignore tests"
        );
    }
}

#[test]
fn report_covers_every_acceptance_with_rerun_commands() {
    let report = read("dev-archive/design/mvp-report.md");
    for a in 1..=14 {
        let id = format!("A{a}");
        assert!(report.contains(&id), "report covers {id}");
    }
    for needle in [
        "cargo test --locked",
        "cargo clippy",
        "cargo fmt",
        "claim",
        "TCB",
    ] {
        assert!(
            report.contains(needle),
            "report contains rerun anchor {needle:?}"
        );
    }
    // R/G reconciliation anchors (R1-R22 / G1-G18 per updated lock).
    for r in 1..=22 {
        assert!(report.contains(&format!("R{r}")), "report reconciles R{r}");
    }
    for g in 1..=18 {
        assert!(report.contains(&format!("G{g}")), "report reconciles G{g}");
    }
}

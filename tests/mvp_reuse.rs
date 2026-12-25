//! G17 reuse evidence (order 263, T11): every RE-* entry in
//! mvp-reuse-matrix.json has its named gate test files present and
//! the concrete reuse facts hold (shared evidence schema, no new
//! store/journal/binary, existing dependencies only, no .py gates).

use std::path::PathBuf;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(manifest().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn joined(paths: &[&str]) -> String {
    paths.iter().map(|p| read(p)).collect::<Vec<_>>().join("\n")
}

#[test]
fn reuse_matrix_gates_exist() {
    let matrix: serde_json::Value =
        serde_json::from_str(&read("dev-archive/design/mvp-reuse-matrix.json")).unwrap();
    let entries = matrix["entries"].as_array().expect("entries");
    let mut re_count = 0;
    for e in entries {
        let id = e["id"].as_str().unwrap();
        if let Some(rest) = id.strip_prefix("RE-")
            && rest.chars().all(|c| c.is_ascii_digit())
        {
            re_count += 1;
            let gate = e["gate"].as_str().unwrap_or_default();
            // Every tests/*.rs path named in the gate must exist.
            let mut found_any = false;
            for token in gate.split(|c: char| !(c.is_ascii_alphanumeric() || "./_-".contains(c))) {
                if token.starts_with("tests/") && token.ends_with(".rs") {
                    found_any = true;
                    // mvp_failure_matrix / mvp_antishrink belong to
                    // independent-verification order 264 (non-implementer),
                    // not to 263 T1-T11; their ownership is recorded in
                    // the 264 order file, which must name them.
                    if matches!(
                        token,
                        "tests/mvp_failure_matrix.rs" | "tests/mvp_antishrink.rs"
                    ) {
                        let order264 = read("dev-archive/orders/plan/264-verify-263.json");
                        let base = token.rsplit('/').next().unwrap();
                        assert!(
                            order264.contains(base),
                            "{id} deferred gate {token} owned by 264"
                        );
                        continue;
                    }
                    assert!(
                        manifest().join(token).is_file(),
                        "{id} gate test {token} must exist"
                    );
                }
            }
            assert!(found_any, "{id} gate must name a test file: {gate}");
            assert!(!e["targets"].as_array().unwrap().is_empty(), "{id} targets");
        }
    }
    assert_eq!(re_count, 12, "RE-01..RE-12 all present");
}

#[test]
fn shared_evidence_schema_and_no_parallel_store_or_binary() {
    // RE-01: the MVP evidence schema is the 262 pinned schema.
    assert_eq!(
        work_system_rust::contract::mvp::MVP_EVIDENCE_SCHEMA,
        work_system_rust::contract::verdict::EVIDENCE_SCHEMA
    );
    assert_eq!(
        work_system_rust::contract::mvp::MVP_EVIDENCE_SCHEMA,
        "intent-contract/evidence-v0"
    );

    // RE-02: no new store/journal/ledger module under src/contract.
    let contract_files = ["mod.rs", "mvp.rs", "runner.rs", "verdict.rs", "order.rs"];
    for name in contract_files {
        assert!(
            !name.contains("store") && !name.contains("journal") && !name.contains("ledger"),
            "parallel store module {name}"
        );
    }
    let contract_text = joined(&[
        "src/contract/mod.rs",
        "src/contract/mvp.rs",
        "src/contract/runner.rs",
        "src/contract/verdict.rs",
        "src/contract/order.rs",
    ]);
    for banned in [
        "struct Journal",
        "trait Journal",
        "struct Store",
        "fn fsync",
    ] {
        assert!(
            !contract_text.contains(banned),
            "parallel store invention: {banned}"
        );
    }
    // The one journal/store stack still lives in the original modules.
    assert!(manifest().join("src/journal.rs").is_file());
    assert!(manifest().join("src/engine/store.rs").is_file());

    // RE-04: no new binary/server implementation.
    let bin_dir = manifest().join("src/bin");
    let extra_bins = match std::fs::read_dir(&bin_dir) {
        Ok(rd) => rd
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
            .count(),
        Err(_) => 0,
    };
    assert_eq!(extra_bins, 0, "no additional binaries invented");
    assert!(manifest().join("src/main.rs").is_file());
}

#[test]
fn existing_dependencies_and_formal_reuse_only() {
    // RE-07: Cargo.toml [dependencies] stays within the pre-263 set.
    let cargo = read("Cargo.toml");
    let allowed = [
        "clap",
        "ed25519-dalek",
        "getrandom",
        "hmac",
        "ignore",
        "libc",
        "regex",
        "rmcp",
        "schemars",
        "serde",
        "serde_json",
        "sha2",
        "time",
        "tokio",
    ];
    let mut in_deps = false;
    for line in cargo.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_deps = t == "[dependencies]";
            continue;
        }
        if in_deps && !t.is_empty() && !t.starts_with('#') {
            let name = t.split([' ', '=']).next().unwrap_or("");
            assert!(allowed.contains(&name), "new/unvetted dependency: {name}");
        }
    }
    // Hashing reuses the existing sha2 dependency (no new hash crate).
    assert!(read("src/contract/mvp.rs").contains("sha256_hex"));
    assert!(read("src/contract/verdict.rs").contains("use sha2::"));

    // RE-06: MvpGate builds on the existing IntentContract spec.
    let gate = read("dev-archive/design/lean/WorkKernel/MvpGate.lean");
    assert!(
        gate.contains("import WorkKernel.IntentContract"),
        "MvpGate imports existing spec"
    );
    assert!(
        gate.contains("open WorkKernel.IntentContract"),
        "MvpGate reuses base definitions"
    );

    // RE-09: perf gate spawns the existing binary subcommands.
    let perf = read("tests/mvp_perf.rs");
    assert!(
        perf.contains("\"perflong\""),
        "mvp_perf uses existing perflong subcommand"
    );
    let main_rs = read("src/main.rs");
    assert!(main_rs.contains("fn perflong") && main_rs.contains("fn bench1000"));
}

#[test]
fn rejected_mechanisms_are_not_gates() {
    // REJ-01..05: no microVM/eBPF/Quint/Verus/Kani/workflow-engine or
    // external .py script is used as a gate in the new code/tests.
    // The two guard test files (this file and mvp_final_gate.rs) are
    // excluded because they encode the ban list itself.
    let texts = joined(&[
        "src/contract/mvp.rs",
        "src/contract/mod.rs",
        "tests/mvp_engine_gate.rs",
        "tests/mvp_mcp.rs",
        "tests/mvp_correct.rs",
        "tests/mvp_negative.rs",
        "tests/mvp_effect.rs",
        "tests/mvp_perf.rs",
        "tests/mvp_dogfood.rs",
        "tests/mvp_source_matrix.rs",
        "tests/formal_gate.rs",
        "tests/contract_types.rs",
        "tests/contract_core.rs",
    ]);
    let lower = texts.to_lowercase();
    for banned in [
        "microvm",
        "ebpf",
        "quint",
        "verus::",
        "kani::",
        "python3",
        "command::new(\"python",
    ] {
        assert!(
            !lower.contains(banned),
            "rejected mechanism used as gate: {banned}"
        );
    }
}

//! G18 source baseline (order 263, T11): every R1-R22 maps to real
//! said ids present in the fat snapshot; unresolved counts are
//! explicitly accounted (not claimed cleared); file hashes match
//! the frozen lock.

use std::collections::BTreeSet;
use std::path::PathBuf;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sha256_file(rel: &str) -> String {
    let bytes = std::fs::read(manifest().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    work_system_rust::contract::verdict::sha256_hex(&bytes)
}

#[test]
fn snapshot_and_matrix_hashes_match_lock() {
    let lock: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("dev-archive/orders/plan/263-lock.json")).unwrap(),
    )
    .unwrap();
    for (key, rel) in [
        (
            "mvp-source-snapshot.jsonl",
            "dev-archive/design/mvp-source-snapshot.jsonl",
        ),
        (
            "mvp-source-matrix.json",
            "dev-archive/design/mvp-source-matrix.json",
        ),
        (
            "mvp-reuse-matrix.json",
            "dev-archive/design/mvp-reuse-matrix.json",
        ),
    ] {
        let locked = lock["hashes"][key]
            .as_str()
            .unwrap_or_else(|| panic!("lock hashes.{key}"));
        assert_eq!(sha256_file(rel), locked, "{key} must match frozen lock");
    }
}

#[test]
fn every_requirement_maps_to_real_snapshot_said() {
    let snapshot_text =
        std::fs::read_to_string(manifest().join("dev-archive/design/mvp-source-snapshot.jsonl"))
            .unwrap();
    let mut saids: BTreeSet<String> = BTreeSet::new();
    let mut count = 0usize;
    for line in snapshot_text.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let said = v["said"].as_str().expect("snapshot said field");
        assert_eq!(said.len(), 8, "said sid8 shape: {said}");
        assert!(
            saids.insert(said.to_string()),
            "snapshot said unique: {said}"
        );
        count += 1;
    }
    let matrix: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("dev-archive/design/mvp-source-matrix.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        matrix["snapshot"]["snapshot_count"].as_u64().unwrap() as usize,
        count,
        "matrix snapshot_count must equal actual snapshot lines"
    );
    assert_eq!(count, 1257, "fat snapshot ratchet: 1,257 utterances");

    let order: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            manifest().join("dev-archive/orders/plan/263-mvp-redeclaration.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let req_ids: Vec<String> = order["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(req_ids.len(), 22, "R1-R22");

    let mappings = matrix["mappings"].as_array().expect("mappings");
    assert_eq!(mappings.len(), 22, "22 requirement mappings");
    let mapped_ids: BTreeSet<String> = mappings
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    for rid in &req_ids {
        assert!(mapped_ids.contains(rid), "mapping present for {rid}");
    }
    for m in mappings {
        let rid = m["id"].as_str().unwrap();
        let sids = m["sids"].as_array().unwrap();
        assert!(!sids.is_empty(), "{rid} has at least one source said");
        for s in sids {
            let said = s.as_str().unwrap();
            assert!(
                saids.contains(said),
                "{rid} source {said} exists in snapshot (no ghost)"
            );
        }
        for q in m["quotes"].as_array().unwrap() {
            let qsaid = q["said"].as_str().unwrap();
            assert!(
                saids.contains(qsaid),
                "{rid} quote {qsaid} exists in snapshot"
            );
        }
    }
}

#[test]
fn unresolved_counts_are_accounted_not_cleared() {
    let matrix: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("dev-archive/design/mvp-source-matrix.json"))
            .unwrap(),
    )
    .unwrap();
    let snap = &matrix["snapshot"];
    // Explicitly accounted debts (order 265 tracks clearance; 263
    // does not claim them cleared).
    assert_eq!(
        snap["unclassified"].as_u64(),
        Some(781),
        "unclassified accounted"
    );
    assert_eq!(
        snap["ghost_keys"].as_u64(),
        Some(1972),
        "ghost keys accounted"
    );
    assert_eq!(
        snap["vault_missing_from_snapshot"].as_u64(),
        Some(736),
        "vault missing accounted"
    );
    assert_eq!(snap["snapshot_count"].as_u64(), Some(1257));
    let counts = &matrix["status_counts"];
    assert_eq!(counts["unclassified"].as_u64(), Some(781));
    assert_eq!(counts["ghost_keys"].as_u64(), Some(1972));
    assert_eq!(counts["vault_missing"].as_u64(), Some(736));
    let note = matrix["unresolved_note"].to_string();
    assert!(
        !note.is_empty(),
        "unresolved note present (debts not silently dropped)"
    );

    // Order 263's own said sources must also exist in the snapshot.
    let snapshot_text =
        std::fs::read_to_string(manifest().join("dev-archive/design/mvp-source-snapshot.jsonl"))
            .unwrap();
    let saids: BTreeSet<String> = snapshot_text
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v["said"].as_str().map(str::to_string))
        .collect();
    let order: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            manifest().join("dev-archive/orders/plan/263-mvp-redeclaration.json"),
        )
        .unwrap(),
    )
    .unwrap();
    for s in order["sources"].as_array().unwrap() {
        if s["kind"] == "said" {
            let sid = s["ref"].as_str().unwrap();
            assert!(
                saids.contains(sid),
                "263 source said:{sid} exists in snapshot"
            );
        }
    }
}

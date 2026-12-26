//! Rust-native gate for 265 corpus clearance.
//! Verifies every root said in mvp-source-snapshot.jsonl is present in
//! corpus-clearance.jsonl with either a mapped disposition or an explicit
//! none reason; source matrix refs are real; gaps are recorded (not hidden).

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_jsonl(rel: &str) -> Vec<Value> {
    let text = fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("json {rel}: {e}")))
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[test]
fn snapshot_and_clearance_cover_every_said_once() {
    let snap = read_jsonl("dev-archive/design/mvp-source-snapshot.jsonl");
    let clear = read_jsonl("dev-archive/design/corpus-clearance.jsonl");
    assert_eq!(snap.len(), 1257, "frozen snapshot must stay 1,257 root saids");
    assert_eq!(clear.len(), snap.len(), "clearance must cover every snapshot said");
    let mut snap_ids = BTreeSet::new();
    let mut clear_ids = BTreeSet::new();
    let mut cids = BTreeSet::new();
    let mut by_said: BTreeMap<String, &Value> = BTreeMap::new();
    for r in &snap {
        let said = r["said"].as_str().expect("said");
        assert!(snap_ids.insert(said.to_string()), "duplicate snapshot said {said}");
        by_said.insert(said.to_string(), r);
    }
    for r in &clear {
        let said = r["said"].as_str().expect("said");
        assert!(clear_ids.insert(said.to_string()), "duplicate clearance said {said}");
        let text = by_said
            .get(said)
            .unwrap_or_else(|| panic!("clearance said {said} missing from snapshot"))["text"]
            .as_str()
            .expect("snapshot text");
        assert_eq!(
            r["text_sha256"].as_str().expect("text_sha256"),
            sha256_hex(text.as_bytes()),
            "text digest mismatch for {said}"
        );
        let cid = r["cid"].as_str().expect("cid");
        assert_eq!(cid.len(), 16, "cid must be 16 hex chars for {said}");
        assert!(cid.chars().all(|c| c.is_ascii_hexdigit()), "cid hex {said}");
        cids.insert(cid.to_string());
    }
    assert_eq!(snap_ids, clear_ids, "clearance and snapshot said sets must be identical");
    assert_eq!(cids.len(), 899, "expected 899 unique normalized cid groups");
    assert_eq!(by_said.len(), 1257);
}

#[test]
fn every_said_has_disposition_or_explicit_none_reason() {
    let clear = read_jsonl("dev-archive/design/corpus-clearance.jsonl");
    let mut mapped = 0usize;
    let mut none = 0usize;
    for r in &clear {
        let said = r["said"].as_str().unwrap();
        let disp = r["disposition"].as_str().unwrap_or("");
        match disp {
            "mapped" => {
                mapped += 1;
                let links_empty = r["links"].as_array().map(|a| a.is_empty()).unwrap_or(true);
                let nodes_empty = r["checkpoint_nodes"].as_array().map(|a| a.is_empty()).unwrap_or(true);
                assert!(!(links_empty && nodes_empty), "mapped said {said} has no links or nodes");
            }
            "none" => {
                none += 1;
                assert!(
                    !r["reason"].as_str().unwrap_or("").trim().is_empty(),
                    "none said {said} missing explicit reason"
                );
                assert!(
                    r["classification_method"]
                        .as_str()
                        .unwrap_or("")
                        .starts_with("none_reason:"),
                    "none said {said} bad method"
                );
            }
            other => panic!("invalid disposition {other} for {said}"),
        }
    }
    assert_eq!(mapped + none, clear.len());
    assert_eq!(mapped, 1093, "mapped disposition count must match clearance baseline");
    assert_eq!(none, 164, "none disposition count must match clearance baseline");
}

#[test]
fn all_requirements_have_real_sources() {
    let snap = read_jsonl("dev-archive/design/mvp-source-snapshot.jsonl");
    let snapshot_ids: BTreeSet<String> =
        snap.iter().map(|r| r["said"].as_str().unwrap().to_string()).collect();
    let raw = fs::read(root().join("dev-archive/design/mvp-source-matrix.json")).unwrap();
    let v: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(v["schema"], "mvp-source-matrix/v0");
    assert_eq!(
        v["snapshot"]["sha256"],
        sha256_hex(&fs::read(root().join("dev-archive/design/mvp-source-snapshot.jsonl")).unwrap())
    );
    assert_eq!(v["snapshot"]["snapshot_count"], 1257);
    assert_eq!(v["snapshot"]["valid_classified"], 476);
    assert_eq!(v["snapshot"]["unclassified"], 781);
    assert_eq!(v["snapshot"]["ghost_keys"], 1972);
    assert_eq!(v["snapshot"]["vault_missing_from_snapshot"], 736);
    assert_eq!(v["snapshot"]["new_since_lab_corpus"], 45);
    let mut seen_reqs = BTreeSet::new();
    for m in v["mappings"].as_array().unwrap() {
        let id = m["id"].as_str().unwrap();
        seen_reqs.insert(id.to_string());
        let sids = m["sids"].as_array().unwrap();
        assert!(!sids.is_empty(), "requirement {id} has no said source");
        for s in sids {
            let s = s.as_str().unwrap();
            assert!(snapshot_ids.contains(s), "requirement {id} cites unknown said {s}");
        }
    }
    assert_eq!(seen_reqs.len(), 22, "expected R1..R22 mappings");
    // every requirement is also referenced by at least one clearance row
    let clear = read_jsonl("dev-archive/design/corpus-clearance.jsonl");
    let linked: BTreeSet<String> = clear
        .iter()
        .flat_map(|r| r["links"].as_array().cloned().unwrap_or_default())
        .filter_map(|x| x.as_str().map(|s| s.to_string()))
        .collect();
    for i in 1..=22 {
        assert!(linked.contains(&format!("R{i}")), "R{i} not linked from any cleared said");
    }
}

#[test]
fn gaps_are_recorded_not_hidden() {
    let raw = fs::read(root().join("dev-archive/design/corpus-clearance-gaps.json")).unwrap();
    let g: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(g["total_snapshot"], 1257);
    assert_eq!(g["checkpoint_classified_keys"], 2448);
    assert_eq!(g["ghost_count"], 1972);
    assert_eq!(g["ghost_keys"].as_array().unwrap().len(), 1972);
    assert_eq!(g["vault_missing_count"], 736);
    assert_eq!(g["vault_missing"].as_array().unwrap().len(), 736);
    assert_eq!(g["lab_corpus_missing_count"], 45);
    assert_eq!(g["lab_corpus_missing"].as_array().unwrap().len(), 45);
    assert_eq!(g["empty_mapping_count"], 2);
    // gap lists must not contain duplicates
    for key in ["ghost_keys", "vault_missing", "lab_corpus_missing", "empty_mapping_sids"] {
        let arr = g[key].as_array().unwrap();
        let set: BTreeSet<&str> = arr.iter().map(|x| x.as_str().unwrap()).collect();
        assert_eq!(set.len(), arr.len(), "{key} contains duplicates");
    }
}

use std::path::PathBuf;

use serde_json::Value;
use work_system_rust::transitions::{TaskState, legal_from};

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/itf")
}

fn load_json(path: &PathBuf) -> Value {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn manifest_traces(spec_suffix: &str) -> Vec<Value> {
    let manifest = load_json(&fixture_dir().join("manifest.json"));
    let traces = manifest["traces"]
        .as_array()
        .expect("manifest traces list")
        .clone();
    let filtered: Vec<Value> = traces
        .into_iter()
        .filter(|t| t["spec"].as_str().is_some_and(|s| s.ends_with(spec_suffix)))
        .collect();
    assert!(
        !filtered.is_empty(),
        "manifest has no traces for {spec_suffix}"
    );
    filtered
}

fn as_i64(value: &Value) -> i64 {
    if let Some(s) = value.get("#bigint").and_then(|v| v.as_str()) {
        return s.parse().expect("bigint parses");
    }
    value.as_i64().expect("integer-encoded value")
}

fn as_str<'a>(value: &'a Value, ctx: &str) -> &'a str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("expected string at {ctx}: {value}"))
}

#[test]
fn stepflow_traces_follow_transition_table() {
    for trace in manifest_traces("stepflow.qnt") {
        let file = trace["file"].as_str().expect("trace file");
        let doc = load_json(&fixture_dir().join(file));
        let states = doc["states"].as_array().expect("states list");
        assert_eq!(
            states.len() - 1,
            trace["steps"].as_u64().expect("manifest steps") as usize,
            "{file}: manifest step count mismatch"
        );
        let mut running: Option<TaskState> = Some(TaskState::Ready);
        for (index, frame) in states.iter().enumerate().skip(1) {
            let prev_history = states[index - 1]["history"]
                .as_array()
                .expect("prev history");
            let history = frame["history"].as_array().expect("history");
            assert!(
                history.len() >= prev_history.len()
                    && history[..prev_history.len()] == prev_history[..],
                "{file} step {index}: history is not append-only"
            );
            for event in &history[prev_history.len()..] {
                let kind = as_str(&event["t"], "event kind");
                let ctx = format!("{file} step {index} event {kind}");
                match kind {
                    "Offered" => {
                        assert!(
                            legal_from("OfferStage").contains(&running.expect(&ctx)),
                            "{ctx}: OfferStage not legal"
                        );
                        running = Some(TaskState::Offered);
                    }
                    "Taken" => {
                        assert!(
                            legal_from("TakeStage").contains(&running.expect(&ctx)),
                            "{ctx}: TakeStage not legal"
                        );
                        running = Some(TaskState::Taken);
                    }
                    "ProofPassed" | "ProofFailed" | "ProofTimedOut" | "Committed" => {
                        assert_eq!(
                            running,
                            Some(TaskState::Taken),
                            "{ctx}: proof outcome outside taken"
                        );
                    }
                    "HandedIn" => {
                        assert!(
                            legal_from("HandIn").contains(&running.expect(&ctx)),
                            "{ctx}: HandIn not legal"
                        );
                        running = Some(TaskState::HandedIn);
                    }
                    "Accepted" => {
                        assert!(
                            legal_from("AcceptStage").contains(&running.expect(&ctx)),
                            "{ctx}: AcceptStage not legal"
                        );
                        running = Some(TaskState::Merging);
                    }
                    "Archived" => {
                        assert!(
                            legal_from("ArchiveStage").contains(&running.expect(&ctx)),
                            "{ctx}: ArchiveStage not legal"
                        );
                        running = Some(TaskState::Archived);
                    }
                    "Rejected" => {
                        assert!(
                            legal_from("RejectStage").contains(&running.expect(&ctx)),
                            "{ctx}: RejectStage not legal"
                        );
                        assert!(
                            legal_from("RejectStage") == [TaskState::HandedIn],
                            "{ctx}: RejectStage successors are ready/escalated by give_back, from-set is handed_in"
                        );
                        running = None;
                    }
                    other => panic!("{ctx}: unmapped stepflow event {other}"),
                }
            }
            let expected_spec = match running {
                Some(TaskState::Ready) => "ready",
                Some(TaskState::Offered) => "offered",
                Some(TaskState::Taken) => "taken",
                Some(TaskState::HandedIn) => "handed_in",
                Some(TaskState::Merging) => "accepted",
                Some(TaskState::Archived) => "archived",
                Some(other) => panic!("{file} step {index}: unexpected production state {other:?}"),
                None => "rejected",
            };
            assert_eq!(
                as_str(&frame["stageState"], "stageState"),
                expected_spec,
                "{file} step {index}: stageState diverges from transition-table fold"
            );
        }
    }
}

fn bytes_of(s: &str) -> Vec<i64> {
    match s {
        "0" => vec![0],
        "1" => vec![1],
        "2" => vec![2],
        "3" => vec![3],
        "9" => vec![9],
        "133" => vec![1, 3, 3],
        "100" => vec![1, 0, 0],
        "cmdlayer" => vec![12, 20, 13, 19, 10, 28, 14, 24],
        "design" => vec![13, 14, 25, 17, 15, 21],
        "tech" => vec![26, 14, 12, 16],
        "Take" => vec![34, 10, 18, 14],
        "HandIn" => vec![30, 10, 21, 13, 31, 21],
        "Plan" => vec![33, 19, 10, 21],
        "Commit" => vec![29, 22, 20, 20, 17, 26],
        _ => vec![250],
    }
}

fn len_field(s: &str) -> Vec<i64> {
    let mut out = vec![bytes_of(s).len() as i64];
    out.extend(bytes_of(s));
    out
}

fn seq_str(seq: i64) -> &'static str {
    match seq {
        0 => "0",
        1 => "1",
        2 => "2",
        3 => "3",
        _ => "9",
    }
}

fn canon_bytes(seq: i64, payload: &Value, prev: &[i64]) -> Vec<i64> {
    let mut out = len_field(seq_str(seq));
    out.extend(len_field(as_str(&payload["order"], "order")));
    out.extend(len_field(as_str(&payload["stage"], "stage")));
    out.extend(len_field(as_str(&payload["kind"], "kind")));
    out.push(prev.len() as i64);
    out.extend(prev.iter().copied());
    out
}

fn expected_bytes(
    index: usize,
    payloads: &[Value],
    versions: &[i64],
    epochs: &[i64],
    stored: &[Vec<i64>],
) -> Vec<i64> {
    let prev: &[i64] = if index == 0 { &[] } else { &stored[index - 1] };
    if versions[index] >= 3 {
        let mut out = vec![1000 + epochs[index]];
        out.extend(canon_bytes(index as i64, &payloads[index], prev));
        out
    } else {
        canon_bytes(index as i64, &payloads[index], prev)
    }
}

fn fold_state(payloads: &[Value]) -> Vec<i64> {
    let mut out = Vec::new();
    for p in payloads {
        out.extend(len_field(as_str(&p["order"], "order")));
        out.extend(len_field(as_str(&p["stage"], "stage")));
        out.extend(len_field(as_str(&p["kind"], "kind")));
    }
    out
}

fn in_ring(current: i64, epoch: i64) -> bool {
    epoch == current || (current > 0 && epoch == current - 1)
}

#[test]
fn eventchain_traces_recompute_chain() {
    for trace in manifest_traces("eventchain.qnt") {
        let file = trace["file"].as_str().expect("trace file");
        let doc = load_json(&fixture_dir().join(file));
        let states = doc["states"].as_array().expect("states list");
        assert_eq!(
            states.len() - 1,
            trace["steps"].as_u64().expect("manifest steps") as usize,
            "{file}: manifest step count mismatch"
        );
        let mut prev_payload_len = 0usize;
        for (index, frame) in states.iter().enumerate() {
            let ctx = format!("{file} step {index}");
            let payloads = frame["payloads"].as_array().expect("payloads");
            let versions: Vec<i64> = frame["versions"]
                .as_array()
                .expect("versions")
                .iter()
                .map(as_i64)
                .collect();
            let epochs: Vec<i64> = frame["epochs"]
                .as_array()
                .expect("epochs")
                .iter()
                .map(as_i64)
                .collect();
            let stored: Vec<Vec<i64>> = frame["stored"]
                .as_array()
                .expect("stored")
                .iter()
                .map(|row| {
                    row.as_array()
                        .expect("stored row")
                        .iter()
                        .map(as_i64)
                        .collect()
                })
                .collect();
            assert_eq!(versions.len(), payloads.len(), "{ctx}: versions length");
            assert_eq!(epochs.len(), payloads.len(), "{ctx}: epochs length");
            assert_eq!(stored.len(), payloads.len(), "{ctx}: stored length");
            for (j, p) in payloads.iter().enumerate() {
                let order = as_str(&p["order"], "payload order");
                let stage = as_str(&p["stage"], "payload stage");
                let kind = as_str(&p["kind"], "payload kind");
                assert!(
                    matches!(order, "133" | "100"),
                    "{ctx} payload {j}: order {order} outside spec domain"
                );
                assert!(
                    matches!(stage, "cmdlayer" | "design" | "tech"),
                    "{ctx} payload {j}: stage {stage} outside spec domain"
                );
                assert!(
                    matches!(kind, "Take" | "HandIn" | "Plan"),
                    "{ctx} payload {j}: kind {kind} outside spec domain"
                );
                assert!(
                    matches!(versions[j], 2 | 3),
                    "{ctx} payload {j}: version {}",
                    versions[j]
                );
            }
            if payloads.len() == prev_payload_len + 1 {
                let kind = as_str(&payloads[payloads.len() - 1]["kind"], "appended kind");
                let mapped = match kind {
                    "Take" => "TakeStage",
                    "HandIn" => "HandIn",
                    "Plan" => "PlanStage",
                    other => panic!("{ctx}: unmapped appended kind {other}"),
                };
                assert!(
                    mapped == "PlanStage" || TRANSITIONS_KNOWN.contains(&mapped),
                    "{ctx}: appended kind maps to unknown production command {mapped}"
                );
            }
            prev_payload_len = payloads.len();

            let mismatches: Vec<usize> = (0..payloads.len())
                .filter(|&j| stored[j] != expected_bytes(j, payloads, &versions, &epochs, &stored))
                .collect();
            let tampered = frame["tampered"].as_bool().expect("tampered flag");
            let tamper_kind = frame["tamperKind"].as_str().expect("tamperKind");
            let tamper_index = as_i64(&frame["tamperIndex"]);
            if !tampered {
                assert!(
                    mismatches.is_empty(),
                    "{ctx}: clean chain mismatches at {mismatches:?}"
                );
            } else {
                match tamper_kind {
                    "payload" | "hash" | "epoch" => {
                        assert_eq!(
                            mismatches,
                            vec![tamper_index as usize],
                            "{ctx}: tamper ({tamper_kind}) must localize mismatch to its index"
                        );
                    }
                    "checkpoint" => {
                        assert!(
                            mismatches.is_empty(),
                            "{ctx}: checkpoint tamper must leave the chain clean"
                        );
                    }
                    other => panic!("{ctx}: unknown tamperKind {other}"),
                }
            }
            if frame["verifyOk"].as_bool().expect("verifyOk flag") {
                assert!(
                    mismatches.is_empty(),
                    "{ctx}: verifyOk with chain mismatches {mismatches:?}"
                );
                let anchor = as_i64(&frame["anchorEpoch"]);
                assert!(
                    versions
                        .iter()
                        .zip(&epochs)
                        .all(|(&v, &e)| v < 3 || in_ring(anchor, e)),
                    "{ctx}: verifyOk with out-of-ring epoch"
                );
                let cp_seq = as_i64(&frame["checkpointSeq"]);
                if cp_seq > 0 {
                    let cp_tip: Vec<i64> = frame["checkpointTip"]
                        .as_array()
                        .expect("tip")
                        .iter()
                        .map(as_i64)
                        .collect();
                    let cp_fold: Vec<i64> = frame["checkpointFold"]
                        .as_array()
                        .expect("fold")
                        .iter()
                        .map(as_i64)
                        .collect();
                    let seq_usize = cp_seq as usize;
                    assert!(
                        seq_usize <= payloads.len()
                            && cp_fold == fold_state(&payloads[..seq_usize])
                            && cp_tip == stored[seq_usize - 1],
                        "{ctx}: verifyOk with mismatched checkpoint triple"
                    );
                }
            }
        }
    }
}

const TRANSITIONS_KNOWN: &[&str] = &[
    "OfferStage",
    "TakeStage",
    "CommitChange",
    "HandIn",
    "AcceptStage",
    "MergeStage",
    "ArchiveStage",
    "RejectStage",
    "FailMerge",
    "RepairStage",
    "ReleaseStage",
    "ExpireStage",
    "RetractStage",
];

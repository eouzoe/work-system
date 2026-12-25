//! A10 dogfood data validation (order 263, T10): schema, hash
//! recomputation, 5 real tasks, >=1 reject->rework, source tracing
//! against order 263's frozen `sources`, and report reconciliation.
//! The data is produced by `examples/mvp_dogfood.rs` driving the
//! real binary over MCP stdio; this test is the offline gate
//! (deterministic, no network/process spawning).

use std::collections::BTreeSet;
use std::path::PathBuf;

use work_system_rust::contract::mvp::{DogfoodRecord, is_placeholder_run};
use work_system_rust::contract::verdict::sha256_hex;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn load_records() -> Vec<DogfoodRecord> {
    let path = manifest().join("dev-archive/design/mvp-dogfood-data.jsonl");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("dogfood data at {path:?}: {e} (run examples/mvp_dogfood)"));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            serde_json::from_str::<DogfoodRecord>(line)
                .unwrap_or_else(|e| panic!("dogfood record schema (closed): {e}"))
        })
        .collect()
}

#[test]
fn five_real_tasks_with_reject_rework_and_recomputable_hashes() {
    let records = load_records();
    assert_eq!(records.len(), 5, "exactly 5 dogfood tasks");

    let mut ids = BTreeSet::new();
    let mut rework_seen = false;
    for r in &records {
        assert!(
            ids.insert(r.task_id.clone()),
            "unique task id {}",
            r.task_id
        );
        assert_eq!(r.contract_digest.len(), 64, "{} digest hex len", r.task_id);
        assert!(
            r.contract_digest.bytes().all(|b| b.is_ascii_hexdigit()),
            "{} digest is hex",
            r.task_id
        );
        assert!(!r.sources.is_empty(), "{} sources", r.task_id);
        assert!(r.attempts >= 1, "{} attempts", r.task_id);
        assert_eq!(
            r.verdicts.last().map(String::as_str),
            Some("accept"),
            "{} ends in accept",
            r.task_id
        );
        if r.verdicts.len() >= 2 && r.verdicts[0] == "reject" {
            assert!(r.attempts >= 2, "{} rework attempts", r.task_id);
            assert!(
                !r.rejection_codes.is_empty(),
                "{} rejection codes",
                r.task_id
            );
            rework_seen = true;
        }
        assert_eq!(r.exit_code, 0, "{} final exit", r.task_id);
        assert!(
            !r.acceptance_runs.is_empty(),
            "{} evidence entries",
            r.task_id
        );
        for e in &r.acceptance_runs {
            assert!(!e.run.trim().is_empty(), "{} run recorded", r.task_id);
            assert!(
                !is_placeholder_run(&e.run),
                "{} acceptance must not be placeholder: {:?}",
                r.task_id,
                e.run
            );
            assert_eq!(
                sha256_hex(e.stdout.as_bytes()),
                e.stdout_sha256,
                "{} entry {} hash recomputes",
                r.task_id,
                e.aid
            );
            assert_eq!(e.exit_code, 0, "{} entry {} exit 0", r.task_id, e.aid);
        }
        let last = r.acceptance_runs.last().unwrap();
        assert_eq!(
            r.stdout_sha256, last.stdout_sha256,
            "{} final stdout hash",
            r.task_id
        );
        assert!(r.wall_time_ms > 0, "{} wall time recorded", r.task_id);
        assert!(r.mcp_call_count > 0, "{} mcp calls recorded", r.task_id);
        assert!(
            !r.human_confirmation.is_empty(),
            "{} human confirmation",
            r.task_id
        );
    }
    assert!(rework_seen, "at least one record must show reject->rework");
}

#[test]
fn dogfood_sources_trace_to_order_263_and_report_reconciles() {
    let records = load_records();
    let order: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            manifest().join("dev-archive/orders/plan/263-mvp-redeclaration.json"),
        )
        .expect("263 readable"),
    )
    .expect("263 parses");
    let allowed: BTreeSet<String> = order["sources"]
        .as_array()
        .expect("sources array")
        .iter()
        .filter(|s| s["kind"] == "said")
        .filter_map(|s| s["ref"].as_str().map(str::to_string))
        .collect();
    for r in &records {
        for src in &r.sources {
            assert!(
                allowed.contains(&src.reference),
                "{} source {} must trace to 263 sources",
                r.task_id,
                src.render()
            );
        }
    }

    let report =
        std::fs::read_to_string(manifest().join("dev-archive/design/mvp-dogfood-report.md"))
            .expect("dogfood report readable");
    for r in &records {
        assert!(
            report.contains(&r.task_id),
            "report reconciles {}",
            r.task_id
        );
    }
    // Claim->evidence structure must be present.
    for needle in [
        "Claim",
        "Evidence",
        "cargo test --locked --test mvp_dogfood",
    ] {
        assert!(report.contains(needle), "report contains {needle:?}");
    }
}

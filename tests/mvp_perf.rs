//! A9 performance gate (order 263, T9): thresholds are read from the
//! frozen 263 baselines; medians/p99 (never single-run) decide.
//! First-run measurements are recorded in
//! dev-archive/design/mvp-perf-baseline.json; afterwards they may
//! only hold or improve (ratchet).

mod common;

use common::{job, tempdir};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::{Duration, Instant};

use work_system_rust::contract::mvp::{
    MvpAcceptance, MvpContract, MvpEvidenceBundle, MvpEvidenceEntry, MvpRequirement, MvpTask,
    SourceRef, check_mvp, default_resolver, run_mvp_with_timeout, verdict_mvp,
};
use work_system_rust::contract::verdict::sha256_hex;
use work_system_rust::engine::{Command, Engine, Job, OfferCmd, PlanCmd, TakeCmd};
use work_system_rust::intent::{Event, Kind, Link, Verdict};

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn thresholds() -> std::collections::BTreeMap<String, f64> {
    let order: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            manifest().join("dev-archive/orders/plan/263-mvp-redeclaration.json"),
        )
        .expect("263 readable"),
    )
    .expect("263 parses");
    let arr = order["baselines"]["performance"]["thresholds"]
        .as_array()
        .expect("thresholds");
    let mut out = std::collections::BTreeMap::new();
    for t in arr {
        let metric = t["metric"].as_str().unwrap().to_string();
        let max = t["max"].as_str().unwrap();
        let v: f64 = if let Some(ms) = max.strip_suffix("ms") {
            ms.parse().unwrap()
        } else {
            max.parse().unwrap()
        };
        out.insert(metric, v);
    }
    out
}

fn median_ms(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs[xs.len() / 2]
}

fn p99_ms(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let idx = ((xs.len() as f64 * 0.99) as usize).min(xs.len() - 1);
    xs[idx]
}

const SAID: &str = "aaaa2631";

/// Serialize this file's timing tests against each other (cargo runs
/// test binaries sequentially; intra-file threads are the interference
/// source for p99). Thresholds themselves are unchanged.
static PERF_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn perf_guard() -> std::sync::MutexGuard<'static, ()> {
    PERF_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn big_contract() -> MvpContract {
    let mut requirements = Vec::new();
    let mut acceptances = Vec::new();
    let mut tasks = Vec::new();
    for i in 0..20 {
        acceptances.push(MvpAcceptance::command(
            format!("a{i}"),
            format!("printf out{i}"),
        ));
        requirements.push(MvpRequirement {
            id: format!("r{i}"),
            statement: format!("req {i}"),
            source_refs: vec![SourceRef::said(SAID)],
            acceptance_ids: vec![format!("a{i}")],
        });
        tasks.push(MvpTask {
            id: format!("t{i}"),
            requirement_ids: vec![format!("r{i}")],
            acceptance_ids: vec![format!("a{i}")],
            deps: if i == 0 {
                vec![]
            } else {
                vec![format!("t{}", i - 1)]
            },
        });
    }
    MvpContract {
        sources: vec![SourceRef::said(SAID)],
        intent_statement: "perf".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements,
        acceptances,
        tasks,
    }
}

#[test]
fn check_and_verdict_p99_within_budget() {
    let _guard = perf_guard();
    let th = thresholds();
    let c = big_contract();
    let known: BTreeSet<String> = BTreeSet::from([SAID.to_string()]);
    let base = manifest();
    let resolver = default_resolver(&known, &base);
    let checked = check_mvp(&c, &resolver).expect("big contract checks");

    // Warmup (allocator/code paths), then a long sample so p99 is not
    // decided by one scheduler hiccup.
    for _ in 0..20 {
        assert!(check_mvp(&c, &resolver).is_ok());
    }
    let mut check_times = Vec::new();
    for _ in 0..500 {
        let t0 = Instant::now();
        let r = check_mvp(&c, &resolver);
        assert!(r.is_ok());
        check_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let check_p99 = p99_ms(check_times);
    println!("PERF check_p99_20x20_ms={check_p99:.3}");
    assert!(
        check_p99 <= th["check_p99_20tasks_20accs"],
        "check p99 {check_p99:.3}ms > budget {}ms",
        th["check_p99_20tasks_20accs"]
    );

    let ev = MvpEvidenceBundle {
        schema: "intent-contract/evidence-v0".into(),
        entries: (0..20)
            .map(|i| MvpEvidenceEntry {
                aid: format!("a{i}"),
                run: format!("printf out{i}"),
                exit_code: 0,
                stdout: format!("out{i}"),
                stdout_sha256: sha256_hex(format!("out{i}").as_bytes()),
                duration_ms: 1,
            })
            .collect(),
    };
    assert!(verdict_mvp(&checked, &ev).is_accept());
    for _ in 0..20 {
        assert!(verdict_mvp(&checked, &ev).is_accept());
    }
    let mut verdict_times = Vec::new();
    for _ in 0..500 {
        let t0 = Instant::now();
        assert!(verdict_mvp(&checked, &ev).is_accept());
        verdict_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let verdict_p99 = p99_ms(verdict_times);
    println!("PERF verdict_p99_20required_ms={verdict_p99:.3}");
    assert!(
        verdict_p99 <= th["verdict_p99_20required"],
        "verdict p99 {verdict_p99:.3}ms > budget {}ms",
        th["verdict_p99_20required"]
    );
}

#[test]
fn runner_overhead_median_within_budget() {
    let _guard = perf_guard();
    let th = thresholds();
    let known: BTreeSet<String> = BTreeSet::from([SAID.to_string()]);
    let base = manifest();
    let resolver = default_resolver(&known, &base);
    let mut c = big_contract();
    c.requirements.truncate(1);
    c.acceptances.truncate(1);
    c.tasks.truncate(1);
    c.acceptances[0] = MvpAcceptance::command("a0", "printf perf-ok");
    let checked = check_mvp(&c, &resolver).expect("checks");
    let dir = tempdir("mvp-perf-runner");
    let mut times = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        let ev = run_mvp_with_timeout(&checked, &dir, Duration::from_secs(5)).expect("run");
        assert!(verdict_mvp(&checked, &ev).is_accept());
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let med = median_ms(times);
    println!("PERF runner_median_ms={med:.3}");
    assert!(
        med <= th["runner_true_overhead_median"],
        "runner median {med:.1}ms > budget"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn mounted_flow_once(tag: &str) -> f64 {
    let base = tempdir(tag);
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let t0 = Instant::now();
    let mut engine = Engine::open_no_sync(&base.join(".work-system-rust"), 1_000_000_000).unwrap();
    let event = Event::Classified {
        at: String::new(),
        by: "mvp-perf".into(),
        reading: "perf".into(),
        said: SAID.into(),
        verdict: Verdict::Links {
            items: vec![Link::Opens {
                kind: Kind::Requirement,
                node: "perf-req".into(),
            }],
        },
        session: None,
    };
    assert!(engine.apply_intent(event).expect("apply").is_none());
    let c = MvpContract {
        sources: vec![SourceRef::said(SAID)],
        intent_statement: "perf flow".into(),
        confirmed: true,
        ambiguities: vec![],
        requirements: vec![MvpRequirement {
            id: "r1".into(),
            statement: "s".into(),
            source_refs: vec![SourceRef::said(SAID)],
            acceptance_ids: vec!["a1".into()],
        }],
        acceptances: vec![MvpAcceptance::command(
            "a1",
            "printf ok > out.txt && grep -q ok out.txt",
        )],
        tasks: vec![MvpTask {
            id: "t1".into(),
            requirement_ids: vec!["r1".into()],
            acceptance_ids: vec!["a1".into()],
            deps: vec![],
        }],
    };
    assert!(
        engine
            .send(job(
                "900",
                "p1",
                Command::Plan(PlanCmd {
                    stage: "s1".into(),
                    line: "feature".into(),
                    run: "printf done".into(),
                    outcome: "deliver".into(),
                    said: vec![SAID.into()],
                    mvp_contract: Some(c),
                    ..Default::default()
                })
            ))
            .expect("plan")
            .is_none()
    );
    assert!(
        engine
            .send(job(
                "900",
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
                "900",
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
    assert!(engine.prove_and_done("900", "s1").expect("prove").is_none());
    engine.register_session_signer("judge-1", [42u8; 32]);
    assert!(
        engine
            .settle_as("900", "s1", "judge-1")
            .expect("settle")
            .is_none()
    );
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&base);
    ms
}

#[test]
fn full_mounted_flow_median_within_budget() {
    let _guard = perf_guard();
    let th = thresholds();
    let times: Vec<f64> = (0..3)
        .map(|i| mounted_flow_once(&format!("mvp-perf-flow-{i}")))
        .collect();
    let med = median_ms(times.clone());
    println!("PERF full_flow_median_ms={med:.1} runs={times:?}");
    assert!(
        med <= th["full_mounted_flow_plan_take_prove_accept_archive_median"],
        "full flow median {med:.1}ms > budget {}ms",
        th["full_mounted_flow_plan_take_prove_accept_archive_median"]
    );
}

fn binary_path() -> PathBuf {
    if let Some(p) = option_env!("CARGO_BIN_EXE_work-system-rust") {
        return PathBuf::from(p);
    }
    if let Ok(p) = std::env::var("WS_PRODUCT_BINARY") {
        return PathBuf::from(p);
    }
    manifest().join("target/debug/work-system-rust")
}

fn parse_num(out: &str, key: &str) -> f64 {
    let needle = format!("{key}=");
    let start = out
        .find(&needle)
        .unwrap_or_else(|| panic!("{key} in output: {out}"))
        + needle.len();
    let token: String = out[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    token
        .parse()
        .unwrap_or_else(|_| panic!("parse {key}={token}"))
}

#[test]
fn existing_perflong_and_bench1000_tier2_within_budget() {
    let _guard = perf_guard();
    let th = thresholds();
    let bin = binary_path();
    assert!(bin.is_file(), "binary at {bin:?}");

    // perflong (existing binary subcommand). Single-sample fsync
    // latency on this host spikes 10-20x run-to-run (measured
    // 4ms..97ms), so per the locked baseline environment note
    // ("每項取中位數或 p99，避免單次負載 flake") each metric is the
    // median of 5 runs; the thresholds themselves are unchanged.
    let mut handins = Vec::new();
    let mut chains = Vec::new();
    let mut boards = Vec::new();
    for i in 0..5 {
        let dir = tempdir(&format!("mvp-perf-perflong-{i}"));
        let out = ProcessCommand::new(&bin)
            .args(["perflong", dir.to_string_lossy().as_ref()])
            .output()
            .expect("run perflong");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "perflong failed: {text}");
        handins.push(parse_num(&text, "handinUs"));
        chains.push(parse_num(&text, "chainPlanMs"));
        boards.push(parse_num(&text, "boardFirstUs"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    let handin = median_ms(handins.clone());
    let chain = median_ms(chains.clone());
    let board_first = median_ms(boards.clone());
    println!(
        "PERF perflong_median handinUs={handin} (runs {handins:?}) chainPlanMs={chain} (runs {chains:?}) boardFirstUs={board_first} (runs {boards:?})"
    );
    assert!(
        handin <= th["perflong_handinUs"],
        "handinUs median {handin} > {}",
        th["perflong_handinUs"]
    );
    assert!(
        chain <= th["perflong_chainPlanMs"],
        "chainPlanMs median {chain} > {}",
        th["perflong_chainPlanMs"]
    );
    assert!(
        board_first <= th["perflong_boardFirstUs"],
        "boardFirstUs median {board_first} > {}",
        th["perflong_boardFirstUs"]
    );

    // bench1000 tier2 equivalent (same operation as main.rs tier2:
    // 1000 Plans in one send_batch), without paying tier1's ~17s of
    // per-command syncs in the unit gate. Median of 3 runs.
    let mut tier2_runs = Vec::new();
    for run in 0..3 {
        let dir2 = tempdir(&format!("mvp-perf-tier2-{run}"));
        let mut engine = Engine::open(&dir2, 1_000_000_000).expect("open tier2 engine");
        let jobs: Vec<Job> = (0..1000)
            .map(|i| Job {
                command_id: format!("p{i}"),
                command: Command::Plan(PlanCmd {
                    stage: format!("s{i}"),
                    line: "feature".into(),
                    run: "cargo test".into(),
                    outcome: "bench".into(),
                    ..Default::default()
                }),
                order: "900".into(),
            })
            .collect();
        let t0 = Instant::now();
        let results = engine.send_batch(jobs);
        let tier2_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ok = results.iter().filter(|r| matches!(r, Ok(None))).count();
        assert_eq!(ok, 1000);
        tier2_runs.push(tier2_ms);
        let _ = engine.close();
        let _ = std::fs::remove_dir_all(&dir2);
    }
    let tier2_ms = median_ms(tier2_runs.clone());
    println!("PERF bench1000_tier2_median_ms={tier2_ms:.1} runs={tier2_runs:?}");
    assert!(
        tier2_ms <= th["bench1000_tier2_ms"],
        "tier2 median {tier2_ms:.1}ms > budget {}ms",
        th["bench1000_tier2_ms"]
    );
    let _ = Path::new("");
}

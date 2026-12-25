use std::collections::HashSet;
use work_system_rust::engine::{
    Command, CommitCmd, Engine, HandInCmd, Job, OfferCmd, PlanCmd, TakeCmd, WireInput,
};
use work_system_rust::model::Task;
use work_system_rust::transitions::{TRANSITIONS, TaskState, legal_from};

fn dump_transitions() {
    for t in TRANSITIONS {
        let from: Vec<&str> = t.from.iter().map(|s| s.as_str()).collect();
        println!("{}|{}|{}", t.command, t.event, from.join(","));
    }
}

fn fold_fuzz(seed: u64, runs: u64) {
    let mut state = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut rnd = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let kinds = [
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
        "PlanStage",
    ];
    let mut ok_count = 0u64;
    let mut refused = 0u64;
    let dir = std::env::temp_dir().join(format!("wsrust-fuzz-{seed}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
    for i in 0..runs {
        let order = format!("f{i}");
        let stage = format!("s{}", rnd() % 5);
        let _ = engine.send(Job {
            command_id: "plan".into(),
            command: Command::Plan(PlanCmd {
                stage: stage.clone(),
                run: "cargo test".into(),
                ..Default::default()
            }),
            order: order.clone(),
        });
        for step in 0..40 {
            let kind = kinds[(rnd() as usize) % kinds.len()];
            let input = WireInput {
                stage: stage.clone(),
                session: "fuzz".into(),
                attempt: (rnd() % 3) as u32,
                change: format!("c{step}"),
                reason: "because".into(),
                cause: "found".into(),
                commit: "abc".into(),
                run: "cargo test".into(),
                ..Default::default()
            };
            let r = engine.send(Job {
                command_id: format!("f{i}-{step}"),
                command: Command::from_kind_str(kind, input).unwrap(),
                order: order.clone(),
            });
            match r {
                Ok(None) => ok_count += 1,
                Ok(Some(_)) => refused += 1,
                Err(e) => panic!("fold fuzz engine error at run {i} step {step}: {e}"),
            }
        }

        let mut task = Task::new("x");
        let done: HashSet<String> = HashSet::new();
        work_system_rust::model::refresh(&mut task, &done);
        for s in legal_from("OfferStage") {
            assert_eq!(*s, TaskState::Ready);
        }
    }
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
    println!("fold-fuzz ok={ok_count} refused={refused} runs={runs}");
}

fn replay_journal(dir: &str, order: &str) {
    let mut engine = match Engine::open(std::path::Path::new(dir), 1_000_000_000) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("replay-journal: {err}");
            std::process::exit(2);
        }
    };
    let board = engine.board(order);
    for (id, task) in &*board {
        println!(
            "{}|{}|{}|{}|{}|{}",
            id,
            task.state.as_str(),
            task.owner,
            task.attempt,
            task.round,
            task.changes.join(",")
        );
    }
}

fn route_batch(file: &str) {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("route-batch: {e}");
            std::process::exit(2);
        }
    };
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let input: work_system_rust::router::AnomalyInput = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("route-batch: {e}");
                std::process::exit(2);
            }
        };
        println!(
            "{}",
            work_system_rust::router::route_anomaly(&input).as_str()
        );
    }
}

fn doctor(root: &str) -> i32 {
    let report = work_system_rust::mcp::doctor_report_pub(root);
    if report.starts_with("doctor: clean") {
        println!("{report}");
        0
    } else {
        eprintln!("{report}");
        2
    }
}

const CONTRACT_REGISTRY: &[(&str, &str)] = &[
    ("src/engine.rs", "work-system-rust-engine"),
    ("src/mmaplog.rs", "work-system-rust-storage"),
    ("src/model.rs", "work-system-rust-model"),
    ("src/transitions.rs", "work-system-rust-kernel"),
    ("src/mcp.rs", "work-system-rust-surface"),
    ("src/snapshot.rs", "work-system-rust-snapshot"),
    ("src/ship.rs", "work-system-rust-ship"),
    ("src/router.rs", "work-system-rust-router"),
];

fn contract(path: &str) -> i32 {
    let normalized = path.strip_prefix("./").unwrap_or(path);
    match CONTRACT_REGISTRY.iter().find(|(p, _)| *p == normalized) {
        Some((_, system)) => {
            println!("contract: {path} -> system {system}");
            0
        }
        None => {
            eprintln!("contract: 沒有系統登錄 {path}");
            2
        }
    }
}

fn ship_materialize(repo: &str, message: &str) -> i32 {
    match work_system_rust::ship::materialize_commit(std::path::Path::new(repo), message) {
        Ok(commit) => {
            println!("ship-materialize: commit {commit}");
            0
        }
        Err(e) => {
            eprintln!("ship-materialize: {e}");
            2
        }
    }
}

fn percentile(sorted: &[u128], q_num: u128, q_den: u128) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as u128 * q_num) / q_den).min(sorted.len() as u128 - 1) as usize;
    sorted[idx]
}

fn bench1000(base: &str) {
    use std::time::Instant;
    let base_path = std::path::Path::new(base);
    let dir1 = base_path.join("tier1");
    let mut engine = Engine::open(&dir1, 1_000_000_000).unwrap();
    let mut lat_us: Vec<u128> = Vec::new();
    let mut ok = 0u64;
    let mut refused = 0u64;
    let started = Instant::now();
    for i in 0..1000 {
        let stage = format!("s{i}");
        let session = "bench".to_string();
        let jobs = [
            Job {
                command_id: format!("p{i}"),
                command: Command::Plan(PlanCmd {
                    stage: stage.clone(),
                    line: "feature".into(),
                    run: "cargo test".into(),
                    outcome: "bench".into(),
                    ..Default::default()
                }),
                order: "900".into(),
            },
            Job {
                command_id: format!("o{i}"),
                command: Command::Offer(OfferCmd {
                    stage: stage.clone(),
                    session: session.clone(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                order: "900".into(),
            },
            Job {
                command_id: format!("t{i}"),
                command: Command::Take(TakeCmd {
                    role: String::new(),
                    stage: stage.clone(),
                    session: session.clone(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
                order: "900".into(),
            },
            Job {
                command_id: format!("c{i}"),
                command: Command::Commit(CommitCmd {
                    stage: stage.clone(),
                    session: session.clone(),
                    attempt: 1,
                    change: "change-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                order: "900".into(),
            },
            Job {
                command_id: format!("h{i}"),
                command: Command::HandIn(HandInCmd {
                    stage: stage.clone(),
                    session: session.clone(),
                    attempt: 1,
                    changes: vec![engine.mint_proven("change-1".into())],
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                order: "900".into(),
            },
        ];
        for job in jobs {
            let t0 = Instant::now();
            let r = engine.send(job).unwrap();
            lat_us.push(t0.elapsed().as_micros());
            match r {
                None => ok += 1,
                Some(_) => refused += 1,
            }
        }
    }
    let tier1_ms = started.elapsed().as_millis();
    let board_n = engine.board("900").len();
    engine.close().unwrap();
    lat_us.sort();

    let dir2 = base_path.join("tier2");
    let mut engine2 = Engine::open(&dir2, 1_000_000_000).unwrap();
    let t2 = Instant::now();
    let jobs2: Vec<Job> = (0..1000)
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
    let results2 = engine2.send_batch(jobs2);
    let tier2_ms = t2.elapsed().as_millis();
    let tier2_ok = results2.iter().filter(|r| matches!(r, Ok(None))).count();
    engine2.close().unwrap();

    let mut lane_parts: Vec<String> = Vec::new();
    for lanes in [1u64, 10, 100, 500] {
        let dir = base_path.join(format!("lane{lanes}"));
        let mut eng = Engine::open(&dir, 1_000_000_000).unwrap();
        let total = lanes * 20;
        let jobs: Vec<Job> = (0..total)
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
        let rs = eng.send_batch(jobs);
        let el = t0.elapsed().as_micros().max(1);
        let good = rs.iter().filter(|r| matches!(r, Ok(None))).count() as u128;
        lane_parts.push(format!("{lanes}:{}", (good * 1_000_000) / el));
        eng.close().unwrap();
    }
    println!(
        "bench1000 tier1Ms={tier1_ms} tier1Ok={} tier1Refused={} boardN={} tier2Ms={tier2_ms} tier2Ok={tier2_ok} seqP50Us={} seqP99Us={} seqP999Us={} lanes={}",
        ok / 5,
        refused,
        board_n,
        percentile(&lat_us, 50, 100),
        percentile(&lat_us, 99, 100),
        percentile(&lat_us, 999, 1000),
        lane_parts.join(",")
    );
}

fn fold_only() {
    use std::time::Instant;
    use work_system_rust::model::{Task, offer};
    use work_system_rust::transitions::TaskState;
    let mut base = Task::new("s1");
    base.state = TaskState::Ready;
    base.run = "cargo test".to_string();
    let n: u128 = 100_000;
    let mut lat: Vec<u128> = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let mut task = base.clone();
        let t0 = Instant::now();
        offer(&mut task, "sess", "2026-12-12T00:00:00.000Z").unwrap();
        lat.push(t0.elapsed().as_nanos());
    }
    lat.sort_unstable();
    println!(
        "fold-only offer p50Ns={} p99Ns={} p999Ns={}",
        percentile(&lat, 50, 100),
        percentile(&lat, 99, 100),
        percentile(&lat, 999, 1000)
    );
}

fn mmaplog_child(path: &str) {
    use std::io::Write;
    let mut log = work_system_rust::mmaplog::MmapLog::open(std::path::Path::new(path)).unwrap();
    log.append(b"child-1").unwrap();
    log.sync_key().unwrap();
    log.append(b"child-2").unwrap();
    println!("READY");
    let _ = std::io::stdout().flush();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

fn mmaplog_bench(dir: &str) {
    use std::time::Instant;
    let _ = std::fs::create_dir_all(dir);
    let n: u128 = 100_000;
    let mut log = work_system_rust::mmaplog::MmapLog::open(std::path::Path::new(dir)).unwrap();
    let t0 = Instant::now();
    for i in 0..n {
        log.append_with_rotate(format!("record-{i}").as_bytes())
            .unwrap();
    }
    let append_ns = t0.elapsed().as_nanos() / n;
    let t1 = Instant::now();
    for i in 0..n {
        log.append_with_rotate(format!("record-{i}").as_bytes())
            .unwrap();
        if i % 1000 == 999 {
            log.sync_key().unwrap();
        }
    }
    let sync_ns = t1.elapsed().as_nanos() / n;
    println!(
        "mmaplog bench path={dir} os={} appendOnlyNsPerOp={append_ns} syncEvery1000NsPerOp={sync_ns} syncs=100",
        std::env::consts::OS
    );
}

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "work-system-rust",
    version,
    about = "Work system kernel (no subcommand: MCP stdio server)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Sub>,
}

#[derive(Subcommand)]
enum Sub {
    Doctor {
        root: String,
    },
    Contract {
        path: String,
    },
    ShipMaterialize {
        repo: String,
        msg: Option<String>,
    },
    DumpTransitions,
    ReplayJournal {
        dir: String,
        order: String,
    },
    JournalMigrate {
        dir: String,
    },
    RouteBatch {
        file: String,
    },
    Bench1000 {
        dir: Option<String>,
    },
    FoldFuzz {
        seed: Option<u64>,
        runs: Option<u64>,
    },
    FoldOnly,
    MmaplogChild {
        path: String,
    },
    MmaplogBench {
        dir: Option<String>,
    },
    SnapshotManifest {
        root: String,
    },
    Perflong {
        dir: Option<String>,
    },
    ReadyLines {
        dir: String,
    },
}

fn perflong(dir: &str) {
    use std::time::Instant;
    let base = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(base);
    let mut engine = Engine::open(&base.join("long"), 1_000_000_000).unwrap();
    engine
        .send(Job {
            command_id: "p".into(),
            command: Command::Plan(PlanCmd {
                stage: "long".into(),
                line: "feature".into(),
                run: "cargo test".into(),
                outcome: "perf".into(),
                ..Default::default()
            }),
            order: "perf".into(),
        })
        .unwrap();
    engine
        .send(Job {
            command_id: "o".into(),
            command: Command::Offer(OfferCmd {
                stage: "long".into(),
                session: "bench".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
            order: "perf".into(),
        })
        .unwrap();
    engine
        .send(Job {
            command_id: "t".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "long".into(),
                session: "bench".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
            order: "perf".into(),
        })
        .unwrap();
    let commits: Vec<Job> = (0..1000)
        .map(|i| Job {
            command_id: format!("c{i}"),
            command: Command::Commit(CommitCmd {
                stage: "long".into(),
                session: "bench".into(),
                attempt: 1,
                change: format!("change-{i}"),
                pubkey: String::new(),
                sig: String::new(),
            }),
            order: "perf".into(),
        })
        .collect();
    let t0 = Instant::now();
    let results = engine.send_batch(commits);
    let commit_ms = t0.elapsed().as_millis();
    assert!(results.iter().all(|r| matches!(r, Ok(None))));
    let t1 = Instant::now();
    engine
        .send(Job {
            command_id: "h".into(),
            command: Command::HandIn(HandInCmd {
                stage: "long".into(),
                session: "bench".into(),
                attempt: 1,
                changes: vec![engine.mint_proven("change-999".into())],
                pubkey: String::new(),
                sig: String::new(),
            }),
            order: "perf".into(),
        })
        .unwrap();
    let handin_us = t1.elapsed().as_micros();
    engine.close().unwrap();

    let mut chain = Engine::open(&base.join("chain"), 1_000_000_000).unwrap();
    let plans: Vec<Job> = (0..1000)
        .map(|i| Job {
            command_id: format!("cp{i}"),
            command: Command::Plan(PlanCmd {
                stage: format!("s{i}"),
                line: "feature".into(),
                run: "cargo test".into(),
                outcome: "chain".into(),
                needs: if i == 0 {
                    vec![]
                } else {
                    vec![format!("s{}", i - 1)]
                },
                ..Default::default()
            }),
            order: "chain".into(),
        })
        .collect();
    let t2 = Instant::now();
    let chain_results = chain.send_batch(plans);
    let chain_ms = t2.elapsed().as_millis();
    assert!(chain_results.iter().all(|r| matches!(r, Ok(None))));
    let t3 = Instant::now();
    let board = chain.board("chain");
    let board_us = t3.elapsed().as_micros();
    let again = chain.board("chain");
    let same = std::sync::Arc::ptr_eq(&board, &again);
    chain.close().unwrap();
    println!(
        "perflong path={dir} os={} longCommitsMs={commit_ms} commitPerOpUs={:.1} handinUs={handin_us} chainPlanMs={chain_ms} boardFirstUs={board_us} boardShared={same}",
        std::env::consts::OS,
        commit_ms as f64 * 1000.0 / 1000.0
    );
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.cmd {
        None => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_io()
                .enable_time()
                .build()
                .expect("tokio runtime");
            match rt.block_on(work_system_rust::mcp::serve_stdio()) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("serve: {e}");
                    2
                }
            }
        }
        Some(Sub::ReadyLines { dir }) => {
            match work_system_rust::engine::Engine::open_readonly(std::path::Path::new(&dir)) {
                Ok(mut engine) => {
                    let seq = engine.stats().0;
                    for line in engine.ready_lines("") {
                        let (order, rest) = line.split_once(':').unwrap_or((line.as_str(), ""));
                        let stage = rest.trim_end_matches(" ready");
                        let effective = engine
                            .board(order)
                            .get(stage)
                            .map(|t| {
                                work_system_rust::orderdef::effective_priority(
                                    t.priority,
                                    t.ready_since_seq,
                                    seq,
                                )
                            })
                            .unwrap_or_default();
                        println!("{line} priority={}", effective.as_str());
                    }
                    0
                }
                Err(e) => {
                    eprintln!("ready-lines: {e}");
                    1
                }
            }
        }
        Some(Sub::DumpTransitions) => {
            dump_transitions();
            0
        }
        Some(Sub::ReplayJournal { dir, order }) => {
            replay_journal(&dir, &order);
            0
        }
        Some(Sub::JournalMigrate { dir }) => {
            match work_system_rust::engine::Engine::migrate_journal(std::path::Path::new(&dir)) {
                Ok(n) => {
                    println!("migrated {n} records to journal v3");
                    0
                }
                Err(e) => {
                    eprintln!("journal-migrate: {e}");
                    1
                }
            }
        }
        Some(Sub::RouteBatch { file }) => {
            route_batch(&file);
            0
        }
        Some(Sub::Bench1000 { dir }) => {
            bench1000(dir.as_deref().unwrap_or("/tmp/wsrust-bench"));
            0
        }
        Some(Sub::FoldFuzz { seed, runs }) => {
            fold_fuzz(seed.unwrap_or(129), runs.unwrap_or(100));
            0
        }
        Some(Sub::FoldOnly) => {
            fold_only();
            0
        }
        Some(Sub::MmaplogChild { path }) => {
            mmaplog_child(&path);
            0
        }
        Some(Sub::MmaplogBench { dir }) => {
            mmaplog_bench(dir.as_deref().unwrap_or("/tmp/wsrust-mmaplog-bench"));
            0
        }
        Some(Sub::SnapshotManifest { root }) => {
            let root_path = std::path::Path::new(&root);
            let blobs = root_path.join(".wsrust/blobs");
            match work_system_rust::snapshot::scan(
                root_path,
                &std::collections::BTreeMap::new(),
                &blobs,
            ) {
                Ok(outcome) => {
                    for (path, entry) in &outcome.manifest {
                        println!("{} {}", path, entry.hash.as_deref().unwrap_or("-"));
                    }
                    0
                }
                Err(e) => {
                    eprintln!("snapshot-manifest: {e}");
                    2
                }
            }
        }
        Some(Sub::Perflong { dir }) => {
            perflong(dir.as_deref().unwrap_or("/tmp/wsrust-perflong"));
            0
        }
        Some(Sub::Doctor { root }) => doctor(&root),
        Some(Sub::Contract { path }) => contract(&path),
        Some(Sub::ShipMaterialize { repo, msg }) => {
            ship_materialize(&repo, msg.as_deref().unwrap_or("handin materialize"))
        }
    };
    std::process::exit(code);
}

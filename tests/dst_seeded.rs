//! Seeded crash-enumeration (DST-lite): deterministic pseudo-random
//! command interleavings run against a crashable on-disk engine and
//! a never-crashing in-memory oracle. The crash engine is dropped
//! without close at seeded points and reopened; after every reopen
//! its board must equal the oracle's board exactly.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use work_system_rust::engine::{
    AcceptCmd, ArchiveCmd, Command, CommitCmd, Engine, HandInCmd, Job, MergeCmd, OfferCmd, PlanCmd,
    TakeCmd,
};
use work_system_rust::model::Task;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> usize {
        (self.next() % n) as usize
    }
}

fn tempdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ws-dst-test-{}-{}-{}", std::process::id(), tag, n));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn job(order: &str, command_id: &str, command: Command) -> Job {
    Job {
        command_id: command_id.to_string(),
        command,
        order: order.to_string(),
    }
}

fn board_keys(board: &BTreeMap<String, Task>) -> Vec<(String, String, Vec<String>, String, u32)> {
    board
        .values()
        .map(|t| (t.id.clone(), t.state.as_str().to_string(), t.changes.clone(), t.owner.clone(), t.attempt))
        .collect()
}

fn assert_boards_agree(oracle: &mut Engine, crash: &mut Engine, where_: &str) {
    let expected = board_keys(&oracle.board("900"));
    let actual = board_keys(&crash.board("900"));
    assert_eq!(actual, expected, "boards diverge at {where_}");
}

fn reopen_crash(dir: &std::path::Path) -> Engine {
    (0..50)
        .find_map(|_| match Engine::open_no_sync(dir, 1_000_000_000) {
            Ok(engine) => Some(engine),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen after crash releases the segment lock")
}

/// phase: 0 plan, 1 offer, 2 take, 3 commit, 4 handin, 5 accept, 6 merge, 7 archive, 8 done
fn run_seed(seed: u64) {
    let tag = format!("seed{seed}");
    let crash_dir = tempdir(&format!("{tag}-crash"));
    let oracle_dir = tempdir(&format!("{tag}-oracle"));
    let mut crash = Engine::open_no_sync(&crash_dir, 1_000_000_000).expect("open crash engine");
    let mut oracle = Engine::open_memory(&oracle_dir, 1_000_000_000).expect("open oracle engine");
    let mut rng = Rng(seed | 1);

    let stages: Vec<String> = (0..6).map(|i| format!("s{i}")).collect();
    let mut phase: Vec<u8> = vec![0; stages.len()];
    let mut command_seq: u64 = 0;

    for _step in 0..400 {
        if phase.iter().all(|p| *p >= 8) {
            break;
        }
        // Crash without close at seeded points, then reopen and compare.
        if rng.below(13) == 0 {
            drop(crash);
            crash = reopen_crash(&crash_dir);
            assert_boards_agree(&mut oracle, &mut crash, "post-crash reopen");
        }

        let candidates: Vec<usize> = phase
            .iter()
            .enumerate()
            .filter(|(_, p)| **p < 8)
            .map(|(i, _)| i)
            .collect();
        let idx = candidates[rng.below(candidates.len() as u64)];
        let stage = stages[idx].clone();
        let session = "sess-1";
        let change = format!("change-{stage}");
        command_seq += 1;
        let cid = format!("seed{seed}-cmd{command_seq}");

        let issue = |engine: &mut Engine, phase: u8, cid: &str| {
            let command = match phase {
                0 => Command::Plan(PlanCmd {
                    stage: stage.clone(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "deliver".into(),
                    ..Default::default()
                }),
                1 => Command::Offer(OfferCmd { stage: stage.clone(), session: session.into(), intent: None }),
                2 => Command::Take(TakeCmd { stage: stage.clone(), session: session.into(), attempt: 1 }),
                3 => Command::Commit(CommitCmd {
                    stage: stage.clone(),
                    session: session.into(),
                    attempt: 1,
                    change: change.clone(),
                }),
                4 => Command::HandIn(HandInCmd {
                    stage: stage.clone(),
                    session: session.into(),
                    attempt: 1,
                    changes: vec![engine.mint_proven(change.clone())],
                }),
                5 => Command::Accept(AcceptCmd { stage: stage.clone(), session: String::new() }),
                6 => Command::Merge(MergeCmd { stage: stage.clone(), commit: format!("merge-{stage}") }),
                _ => Command::Archive(ArchiveCmd { stage: stage.clone() }),
            };
            engine.send(job("900", cid, command)).expect("send accepted")
        };

        let oracle_reply = issue(&mut oracle, phase[idx], &cid);
        let crash_reply = issue(&mut crash, phase[idx], &cid);
        assert_eq!(crash_reply, oracle_reply, "reply divergence seed={seed} step={command_seq} stage={stage}");
        assert!(oracle_reply.is_none(), "legal pipeline steps never refuse: {oracle_reply:?}");
        phase[idx] += 1;
    }

    assert!(phase.iter().all(|p| *p >= 8), "seed {seed} drove every stage to archived");
    assert_boards_agree(&mut oracle, &mut crash, "final");
    let verified = crash.verify_replay("900").expect("crash engine replay verifies");
    assert!(verified.is_none(), "crash engine replays cleanly: {verified:?}");
    let _ = crash.close();
    let _ = oracle.close();
}

#[test]
fn seeded_crash_enumeration_matches_oracle() {
    for seed in [1u64, 42, 0x5eed] {
        run_seed(seed);
    }
}

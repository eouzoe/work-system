mod common;
use common::{job, tempdir};

use std::collections::BTreeMap;

use work_system_rust::engine::{
    AcceptCmd, ArchiveCmd, Command, CommitCmd, Engine, HandInCmd, MergeCmd, OfferCmd, PlanCmd,
    TakeCmd, apply_command_signature,
};
use work_system_rust::model::Task;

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

fn board_keys(board: &BTreeMap<String, Task>) -> Vec<(String, String, Vec<String>, String, u32)> {
    board
        .values()
        .map(|t| {
            (
                t.id.clone(),
                t.state.as_str().to_string(),
                t.changes.clone(),
                t.owner.clone(),
                t.attempt,
            )
        })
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
            let mut command = match phase {
                0 => Command::Plan(PlanCmd {
                    stage: stage.clone(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "deliver".into(),
                    ..Default::default()
                }),
                1 => Command::Offer(OfferCmd {
                    stage: stage.clone(),
                    session: session.into(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                2 => Command::Take(TakeCmd {
                    role: String::new(),
                    stage: stage.clone(),
                    session: session.into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
                3 => Command::Commit(CommitCmd {
                    stage: stage.clone(),
                    session: session.into(),
                    attempt: 1,
                    change: change.clone(),
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                4 => Command::HandIn(HandInCmd {
                    stage: stage.clone(),
                    session: session.into(),
                    attempt: 1,
                    changes: vec![engine.mint_proven(change.clone())],
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                5 => Command::Accept(AcceptCmd {
                    stage: stage.clone(),
                    session: "judge-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    sealed: Vec::new(),
                }),
                6 => Command::Merge(MergeCmd {
                    stage: stage.clone(),
                    commit: format!("merge-{stage}"),
                }),
                _ => Command::Archive(ArchiveCmd {
                    stage: stage.clone(),
                }),
            };
            if phase == 5 {
                apply_command_signature(&[5u8; 32], cid, "900", &mut command);
            }
            engine
                .send(job("900", cid, command))
                .expect("send accepted")
        };

        let oracle_reply = issue(&mut oracle, phase[idx], &cid);
        let crash_reply = issue(&mut crash, phase[idx], &cid);
        assert_eq!(
            crash_reply, oracle_reply,
            "reply divergence seed={seed} step={command_seq} stage={stage}"
        );
        assert!(
            oracle_reply.is_none(),
            "legal pipeline steps never refuse: {oracle_reply:?}"
        );
        phase[idx] += 1;
    }

    assert!(
        phase.iter().all(|p| *p >= 8),
        "seed {seed} drove every stage to archived"
    );
    assert_boards_agree(&mut oracle, &mut crash, "final");
    let verified = crash
        .verify_replay("900")
        .expect("crash engine replay verifies");
    assert!(
        verified.is_none(),
        "crash engine replays cleanly: {verified:?}"
    );
    let _ = crash.close();
    let _ = oracle.close();
}

#[test]
fn seeded_crash_enumeration_matches_oracle() {
    let extra: usize = std::env::var("WS_DST_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let mut seeds = vec![1u64, 42, 0x5eed];
    for i in 3..extra {
        seeds.push(0xd57_0000 + i as u64 * 7919);
    }
    for seed in seeds {
        run_seed(seed);
    }
}

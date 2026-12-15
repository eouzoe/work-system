//! DST 故障後端首輪掃描（167 第一步，報告 185 定版）。
//!
//! 兩層：
//! 1. `common::fault_journal::FaultJournal` 單體語意測試（lost/torn/kill 邊界、種子確定性）。
//! 2. Engine 層 oracle harness：小鏈 workload（plan/offer/take/commit/handin/accept
//!    ＋dedup 重送）× 種子掃描。種子經 `FaultPlan::from_seed` 決定故障種類與邊界步；
//!    crash step 之後直接 drop 引擎（不呼叫 close＝模擬行程死亡），再把 journal.log
//!    回退/截斷到故障邊界的前沿快照，重新開啟並比對：
//!    - 已 ack 且已 sync（關鍵節點）命令必存活；
//!    - 已 ack 但未 sync 命令若被 lost 丟棄，逐條登記（分類 acked-unsynced-lost）；
//!    - dedup 重送不重複生效；
//!    - recovery 後 board == fold(prefix)（另加顯式 checkpoint() 後 verify_replay 比對）；
//!    - torn 尾端不得 panic：回復失敗或前綴不符皆登記而非中斷掃描。
//!
//! 已知接縫限制：`Engine` 無公開 journal 注入建構子，`FaultJournal` 不能直接插入
//! 引擎，file 層邊界套用的是同形故障決策；插入接縫需改 `src/`，依派工停手回報。

mod common;
use common::fault_journal::{FaultJournal, FaultKind, FaultPlan};
use common::{job, tempdir};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use work_system_rust::engine::{
    apply_command_signature, AcceptCmd, Command, CommitCmd, Engine, HandInCmd, OfferCmd, PlanCmd,
    TakeCmd,
};
use work_system_rust::journal::{Journal, MemoryJournal};
use work_system_rust::model::Task;

// ---------- 第一層：FaultJournal 單體語意 ----------

#[test]
fn fault_journal_lost_discards_unsynced_batch() {
    let plan = FaultPlan {
        kind: FaultKind::LostWrite,
        at_op: 3,
        torn_keep: 50,
    };
    let mut j = FaultJournal::with_plan(MemoryJournal::new(), plan);
    j.append("a\n").unwrap();
    j.sync().unwrap(); // ops=2，已持久
    j.append("b\n").unwrap(); // ops=3 到邊界：未 sync 整批丟棄＋死亡
    assert!(j.is_dead());
    assert_eq!(j.durable_image(), "a\n");
    assert_eq!(j.read_all(), "a\n", "死亡後讀取只見持久層");
    assert!(j.append("c\n").is_err(), "死亡後 append 應拒絕");
    assert!(j.sync().is_err(), "死亡後 sync 應拒絕");
}

#[test]
fn fault_journal_torn_keeps_prefix_only() {
    let plan = FaultPlan {
        kind: FaultKind::TornWrite,
        at_op: 1,
        torn_keep: 50,
    };
    let mut j = FaultJournal::with_plan(MemoryJournal::new(), plan);
    j.append("0123456789\n").unwrap();
    j.sync().unwrap(); // 第 1 次 sync 撕裂：只入前綴
    let durable = j.durable_image();
    assert!(
        durable.len() < 11,
        "torn 必真截斷，實際 len={} content={durable:?}",
        durable.len()
    );
    assert!(
        "0123456789\n".starts_with(&durable),
        "torn 內容必為原批前綴：{durable:?}"
    );
    assert!(!durable.is_empty());
    assert!(j.is_dead());
}

#[test]
fn fault_journal_kill_at_boundary_preserves_synced_only() {
    let plan = FaultPlan {
        kind: FaultKind::KillAtBoundary,
        at_op: 3,
        torn_keep: 50,
    };
    let mut j = FaultJournal::with_plan(MemoryJournal::new(), plan);
    j.append("a\n").unwrap(); // ops=1
    j.sync().unwrap(); // ops=2，a 持久
    j.append("b\n").unwrap(); // ops=3 邊界完成後死亡，b 未 sync
    assert!(j.is_dead());
    assert_eq!(j.durable_image(), "a\n");
    assert_eq!(j.read_all(), "a\n");
}

#[test]
fn fault_journal_none_is_passthrough() {
    let mut j = FaultJournal::with_plan(MemoryJournal::new(), FaultPlan::none());
    j.append("x\n").unwrap();
    j.sync().unwrap();
    j.append("y\n").unwrap();
    assert!(!j.is_dead());
    assert_eq!(j.read_all(), "x\ny\n");
    j.reset().unwrap();
    assert_eq!(j.read_all(), "");
}

#[test]
fn fault_plan_seed_determinism_and_coverage() {
    let wrapped = FaultJournal::from_seed(MemoryJournal::new(), 42);
    assert_eq!(wrapped.plan(), FaultPlan::from_seed(42));
    assert_eq!(FaultPlan::from_seed(42), FaultPlan::from_seed(42));
    assert_ne!(
        FaultPlan::from_seed(66),
        FaultPlan::from_seed(67),
        "偶奇種子不得塌成同一計畫"
    );
    let kinds: std::collections::BTreeSet<String> = (1..=90u64)
        .map(|s| FaultPlan::from_seed(s).kind.as_str().to_string())
        .collect();
    assert_eq!(kinds.len(), 3, "種子 1..=90 應覆蓋三種故障：{kinds:?}");
}

// ---------- 第二層：Engine oracle harness ----------

const ORDER: &str = "900";
const SESSION: &str = "sess-1";
const HUGE: u64 = 1_000_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Plan,
    Offer,
    Take,
    Commit,
    HandIn,
    Accept,
    DedupTake,
    DedupCommit,
}

const STEPS: [Step; 8] = [
    Step::Plan,
    Step::Offer,
    Step::Take,
    Step::Commit,
    Step::HandIn,
    Step::Accept,
    Step::DedupTake,
    Step::DedupCommit,
];

impl Step {
    fn name(&self) -> &'static str {
        match self {
            Step::Plan => "plan",
            Step::Offer => "offer",
            Step::Take => "take",
            Step::Commit => "commit",
            Step::HandIn => "handin",
            Step::Accept => "accept",
            Step::DedupTake => "dedup-take",
            Step::DedupCommit => "dedup-commit",
        }
    }

    /// 關鍵節點：引擎在含此命令的批會 sync（sync_key_nodes 路徑）。
    fn is_key(&self) -> bool {
        matches!(
            self,
            Step::Take | Step::HandIn | Step::Accept | Step::DedupTake
        )
    }

    fn base(&self) -> Step {
        match self {
            Step::DedupTake => Step::Take,
            Step::DedupCommit => Step::Commit,
            s => *s,
        }
    }
}

fn cid_for(seed: u64, step: Step) -> String {
    // dedup 重送沿用原命令 id（Take/Commit 第一次的 cid）。
    let origin = step.base();
    let idx = STEPS
        .iter()
        .position(|s| *s == origin)
        .expect("base step exists");
    format!("fault{seed}-cmd{idx}")
}

fn issue(
    engine: &mut Engine,
    seed: u64,
    step: Step,
) -> Result<Option<String>, work_system_rust::errors::KernelError> {
    let cid = cid_for(seed, step);
    let stage = "s1".to_string();
    let mut command = match step.base() {
        Step::Plan => Command::Plan(PlanCmd {
            stage: stage.clone(),
            line: "feature".into(),
            run: "true".into(),
            outcome: "deliver".into(),
            ..Default::default()
        }),
        Step::Offer => Command::Offer(OfferCmd {
            stage: stage.clone(),
            session: SESSION.into(),
            intent: None,
            pubkey: String::new(),
            sig: String::new(),
        }),
        Step::Take => Command::Take(TakeCmd {
            stage: stage.clone(),
            session: SESSION.into(),
            attempt: 1,
            pubkey: String::new(),
            sig: String::new(),
        }),
        Step::Commit => Command::Commit(CommitCmd {
            stage: stage.clone(),
            session: SESSION.into(),
            attempt: 1,
            change: "change-s1".into(),
            pubkey: String::new(),
            sig: String::new(),
        }),
        Step::HandIn => Command::HandIn(HandInCmd {
            stage: stage.clone(),
            session: SESSION.into(),
            attempt: 1,
            changes: vec![engine.mint_proven("change-s1".to_string())],
            pubkey: String::new(),
            sig: String::new(),
        }),
        Step::Accept => Command::Accept(AcceptCmd {
            stage: stage.clone(),
            session: "judge-1".into(),
            pubkey: String::new(),
            sig: String::new(),
            sealed: Vec::new(),
        }),
        Step::DedupTake | Step::DedupCommit => unreachable!("base() 已正規化"),
    };
    if step.base() == Step::Accept {
        apply_command_signature(&[5u8; 32], &cid, ORDER, &mut command);
    }
    engine.send(job(ORDER, &cid, command))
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

fn snapshot_journal(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("journal.log")).unwrap_or_default()
}

fn reopen(dir: &Path) -> Result<Engine, work_system_rust::errors::KernelError> {
    let mut last_err = None;
    for _ in 0..20 {
        match Engine::open(dir, HUGE) {
            Ok(e) => return Ok(e),
            Err(e) => {
                last_err = Some(e);
                let msg = last_err.as_ref().unwrap().to_string();
                if !msg.contains("locked") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    Err(last_err.expect("reopen attempted"))
}

fn write_frontier(dir: &Path, journal: &[u8]) {
    std::fs::write(dir.join("journal.log"), journal).expect("rewrite journal frontier");
}

/// torn：只撕裂故障步新增的 delta（journal 只 append），保留前綴比例由 plan 決定。
/// delta 為空（dedup 命中不寫 journal）時 torn 無目標，回傳原 journal。
fn torn_truncate_step(before: &[u8], after: &[u8], torn_keep_pct: usize) -> Vec<u8> {
    if !after.starts_with(before) {
        return after.to_vec();
    }
    let delta = &after[before.len()..];
    if delta.len() <= 1 {
        return after.to_vec();
    }
    let keep = (delta.len() * torn_keep_pct / 100).clamp(1, delta.len() - 1);
    after[..before.len() + keep].to_vec()
}

type OracleSnap = Vec<(String, String, Vec<String>, String, u32)>;

fn run_seed(seed: u64) -> (Vec<String>, Vec<String>) {
    let mut violations: Vec<String> = Vec::new();
    let mut infos: Vec<String> = Vec::new();
    let plan = FaultPlan::from_seed(seed);
    let kind = plan.kind;
    let fault_idx = ((plan.at_op - 1) % STEPS.len() as u64) as usize; // 邊界步 0..=7

    let tag = format!("fault{seed}");
    let crash_dir: PathBuf = tempdir(&format!("{tag}-crash"));
    let oracle_dir: PathBuf = tempdir(&format!("{tag}-oracle"));

    let mut crash = Engine::open(&crash_dir, HUGE).expect("open crash engine");
    let mut oracle = Engine::open_memory(&oracle_dir, HUGE).expect("open oracle engine");

    // snaps[0] = 初始（未跑任何步）；snaps[i+1] = 第 i 步之後。
    let mut journal_snaps: Vec<Vec<u8>> = vec![snapshot_journal(&crash_dir)];
    let mut oracle_snaps: Vec<OracleSnap> =
        vec![board_keys(&oracle.board(ORDER))];

    for (i, step) in STEPS.iter().enumerate() {
        if i > fault_idx {
            break;
        }
        let oracle_reply = issue(&mut oracle, seed, *step);
        let crash_reply = issue(&mut crash, seed, *step);
        match (&oracle_reply, &crash_reply) {
            (Ok(None), Ok(None)) => {}
            (o, c) => violations.push(format!(
                "seed={seed} kind={} step={} pre-fault-reply-diverge oracle={o:?} crash={c:?}",
                kind.as_str(),
                step.name()
            )),
        }
        journal_snaps.push(snapshot_journal(&crash_dir));
        oracle_snaps.push(board_keys(&oracle.board(ORDER)));
        if crash_reply.is_err() || oracle_reply.is_err() {
            return (violations, infos);
        }
    }
    // oracle 已跑完前沿，後續以 oracle_snaps 為 fold(prefix) 基準；drop oracle（memory，無 lock 殘留問題）。
    drop(oracle);

    // 故障目標前沿（snaps 索引）。
    let synced_idx = (0..=fault_idx)
        .filter(|i| STEPS[*i].is_key())
        .map(|i| i + 1)
        .max()
        .unwrap_or(0);
    // torn 只作用於故障步 delta：delta 空時無撕裂，expected 為故障步之後。
    let torn_delta_empty = kind == FaultKind::TornWrite
        && journal_snaps[fault_idx + 1].starts_with(&journal_snaps[fault_idx])
        && journal_snaps[fault_idx + 1].len() == journal_snaps[fault_idx].len();
    let expected_idx = match kind {
        FaultKind::KillAtBoundary => fault_idx + 1,
        FaultKind::LostWrite => synced_idx,
        FaultKind::TornWrite => {
            if torn_delta_empty {
                fault_idx + 1
            } else {
                fault_idx
            }
        }
        FaultKind::None => fault_idx + 1,
    };

    // 模擬行程死亡：直接 drop，不呼叫 close（close 會寫 checkpoint，掩蓋故障）。
    drop(crash);
    match kind {
        FaultKind::KillAtBoundary | FaultKind::None => {
            // journal.log 已是邊界後完整內容。
        }
        FaultKind::LostWrite => write_frontier(&crash_dir, &journal_snaps[synced_idx]),
        FaultKind::TornWrite => {
            if !torn_delta_empty {
                let torn = torn_truncate_step(
                    &journal_snaps[fault_idx],
                    &journal_snaps[fault_idx + 1],
                    plan.torn_keep,
                );
                write_frontier(&crash_dir, &torn);
            }
        }
    }

    let mut recovered = match reopen(&crash_dir) {
        Ok(e) => e,
        Err(e) => {
            let cat = if kind == FaultKind::TornWrite {
                "torn-recovery-error"
            } else {
                "recovery-error"
            };
            violations.push(format!(
                "seed={seed} kind={} step={} {cat}: {e}",
                kind.as_str(),
                STEPS[fault_idx].name()
            ));
            return (violations, infos);
        }
    };

    let recovered_board = board_keys(&recovered.board(ORDER));
    let expected_board = &oracle_snaps[expected_idx];
    let prefix_matches = recovered_board == *expected_board;
    if !prefix_matches {
        violations.push(format!(
            "seed={seed} kind={} step={} prefix-mismatch expected_after_step={} recovered={recovered_board:?} expected={expected_board:?}",
            kind.as_str(),
            STEPS[fault_idx].name(),
            if expected_idx == 0 { "none".to_string() } else { STEPS[expected_idx - 1].name().to_string() }
        ));
    }

    // ack 存活分類。
    match kind {
        FaultKind::LostWrite => {
            // 已 ack 且其 after 索引 > synced 前沿的步全部遺失（關鍵步定義上不落此區間）。
            for (step_i, step) in STEPS.iter().enumerate().take(fault_idx + 1) {
                // dedup 重送無增量效果，不列 ack 遺失（其原命令效果已在原步計）。
                if matches!(step, Step::DedupTake | Step::DedupCommit) {
                    continue;
                }
                let after = step_i + 1;
                if after > synced_idx {
                    violations.push(format!(
                        "seed={seed} kind=lost step={} acked-unsynced-lost",
                        step.name()
                    ));
                }
            }
        }
        FaultKind::TornWrite => {
            // torn 步崩於 flush 完成前（send_batch 尚未回 ack），批遺失屬模型內資訊，不列違規；
            // 真違規是回復失敗（torn-recovery-error）與部分批生效（prefix-mismatch）。
            if prefix_matches
                && !torn_delta_empty
                && !matches!(STEPS[fault_idx], Step::DedupTake | Step::DedupCommit)
            {
                infos.push(format!(
                    "seed={seed} kind=torn step={} torn-batch-lost",
                    STEPS[fault_idx].name()
                ));
            }
        }
        _ => {}
    }

    // dedup 探針：存活的 take/commit 以原 cid 重送，board 不得變化。
    if prefix_matches {
        let survived_through = expected_idx; // snaps 索引
        for (dedup_step, base_after_idx) in [(Step::DedupTake, 3usize), (Step::DedupCommit, 4usize)]
        {
            if survived_through >= base_after_idx {
                let before = board_keys(&recovered.board(ORDER));
                match issue(&mut recovered, seed, dedup_step) {
                    Ok(reply) => {
                        let after = board_keys(&recovered.board(ORDER));
                        if after != before {
                            violations.push(format!(
                                "seed={seed} kind={} step={} dedup-repeat-effect before={before:?} after={after:?}",
                                kind.as_str(),
                                dedup_step.name()
                            ));
                        } else if reply.is_some() {
                            violations.push(format!(
                                "seed={seed} kind={} step={} dedup-reply reply={reply:?}",
                                kind.as_str(),
                                dedup_step.name()
                            ));
                        }
                    }
                    Err(e) => violations.push(format!(
                        "seed={seed} kind={} step={} dedup-error: {e}",
                        kind.as_str(),
                        dedup_step.name()
                    )),
                }
            }
        }
    }

    // checkpoint 重放比對：顯式 checkpoint 後 verify_replay 須與目前 board 一致。
    if prefix_matches {
        match recovered.checkpoint() {
            Ok(()) => match recovered.verify_replay(ORDER) {
                Ok(None) => {}
                Ok(Some(reason)) => violations.push(format!(
                    "seed={seed} kind={} step={} verify-replay-diverges: {reason}",
                    kind.as_str(),
                    STEPS[fault_idx].name()
                )),
                Err(e) => violations.push(format!(
                    "seed={seed} kind={} step={} verify-replay-error: {e}",
                    kind.as_str(),
                    STEPS[fault_idx].name()
                )),
            },
            Err(e) => violations.push(format!(
                "seed={seed} kind={} step={} checkpoint-error: {e}",
                kind.as_str(),
                STEPS[fault_idx].name()
            )),
        }
    }

    (violations, infos)
}

fn categorize(v: &str) -> &str {
    for cat in [
        "acked-unsynced-lost",
        "torn-batch-lost",
        "torn-recovery-error",
        "recovery-error",
        "prefix-mismatch",
        "dedup-repeat-effect",
        "dedup-reply",
        "dedup-error",
        "verify-replay-diverges",
        "verify-replay-error",
        "checkpoint-error",
        "pre-fault-reply-diverge",
        "panic",
    ] {
        if v.contains(cat) {
            return cat;
        }
    }
    "other"
}

#[test]
fn dst_fault_backend_seed_scan() {
    let n: usize = std::env::var("WS_DST_FAULT_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let mut all: Vec<String> = Vec::new();
    let mut infos_all: Vec<String> = Vec::new();
    for seed in 1..=(n as u64) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_seed(seed)));
        match result {
            Ok((violations, infos)) => {
                all.extend(violations);
                infos_all.extend(infos);
            }
            Err(payload) => {
                let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                    s.to_string()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "未知 panic 載荷".to_string()
                };
                all.push(format!("seed={seed} panic: {msg}"));
            }
        }
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for v in &all {
        *counts.entry(categorize(v)).or_default() += 1;
    }
    println!(
        "dst-fault-scan seeds={n} violations={} by-category={counts:?}",
        all.len()
    );
    for v in all.iter().take(80) {
        println!("  {v}");
    }
    println!(
        "dst-fault-scan infos={} (torn 批遺失屬模型內資訊)",
        infos_all.len()
    );
    for v in infos_all.iter().take(20) {
        println!("  info {v}");
    }
    assert!(
        all.is_empty(),
        "dst-fault violations ({}):\n{}",
        all.len(),
        all.join("\n")
    );
}

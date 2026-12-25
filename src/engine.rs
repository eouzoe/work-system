use crate::errors::{IoFailure, KernelError};
use crate::model::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_DRAIN_JOBS: usize = 1024;

static PROOF_FEEDBACK_DROPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

static LANDLOCK_DEGRADES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

mod actor;
mod auth;
mod command;
mod crypto;
mod execute;
mod fold;
mod prove;
mod store;

pub use actor::EngineHandle;
#[allow(unused_imports)]
pub(crate) use actor::QUEUE_CAPACITY;

pub(crate) use auth::{Capability, CapabilityPayload};

#[allow(unused_imports)]
pub(crate) use store::{
    CheckpointFile, JournalLine, SavedOrder, epoch_in_ring, epoch_key, hash_v3, record_hash,
    record_hash_raw, seq_advance, seq_next, sync_dir,
};

pub(crate) use fold::{DedupEntry, OrderState};

pub use command::*;

pub(crate) use crypto::*;
pub use crypto::{
    apply_command_signature, command_signing_bytes, ct_eq, derive_session_seed,
    ed25519_pubkey_hex_from_seed, ed25519_sign_hex, ed25519_verify_hex, hex_decode, hex_encode,
    hmac_sha256_hex, parse_iso_ms, sealed_commitment,
};

#[allow(unused_imports)]
pub(crate) use prove::{FailKind, ProveFailure, PurifyVerdict};
const ZERO_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000000000000000";

pub(crate) struct ProofOutcome {
    passed: bool,
    quality: Option<crate::orderdef::Quality>,
    failure: Option<FailKind>,
    failure_reason: String,
}

pub struct Engine {
    baselines: HashMap<(String, String), BTreeMap<String, crate::snapshot::ManifestEntry>>,
    baseline_seqs: HashMap<(String, String), u64>,
    baseline_roots: HashMap<(String, String), PathBuf>,
    gate_debts: Vec<crate::orderdef::GateDebt>,
    jobs_done: u64,
    queue_peak: usize,
    drain_n: usize,
    drain_window_ms: u64,
    intent: crate::intent::State,
    broken: Option<KernelError>,
    capabilities: HashMap<String, Capability>,
    checkpoint_every: u64,
    credential_epoch: u64,
    roster: BTreeMap<String, crate::model::MemberRecord>,
    anon_plan_offer: u64,
    dir: PathBuf,
    journal: Option<Box<dyn crate::journal::Journal>>,
    jobs: VecDeque<Job>,
    last_hash: String,
    orders: HashMap<String, OrderState>,
    pending: Vec<String>,
    secret_bytes: Vec<u8>,
    sealed: BTreeMap<(String, String, String), crate::orderdef::SealedCommit>,
    seq: u64,
    sessions: BTreeMap<String, String>,
    session_signers: HashMap<String, [u8; 32]>,
    since_checkpoint: u64,
    sync_key_nodes: bool,
    epoch: u32,
    prove_error: Option<String>,
    workspace: PathBuf,
    proving: HashSet<(String, String, String, u32)>,
    prove_timeout: std::time::Duration,
}

#[allow(clippy::too_many_arguments)]
fn journal_line_sparse(
    v: u32,
    seq: u64,
    prev: &str,
    typ: &str,
    order: &str,
    kind: &str,
    command_id: &str,
    at: &str,
    stage: &str,
    digest: &str,
) -> Result<JournalLine, KernelError> {
    let value = serde_json::json!({
        "v": v,
        "seq": seq,
        "prev": prev,
        "hash": "",
        "type": typ,
        "order": order,
        "kind": kind,
        "commandId": command_id,
        "at": at,
        "stage": stage,
        "digest": digest,
    });
    serde_json::from_value(value).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))
}

impl Engine {
    pub fn open(dir: &Path, checkpoint_every: u64) -> Result<Engine, KernelError> {
        Self::open_inner(dir, checkpoint_every, None)
    }

    pub fn open_with_workspace(
        dir: &Path,
        checkpoint_every: u64,
        workspace_root: PathBuf,
    ) -> Result<Engine, KernelError> {
        Self::open_inner(dir, checkpoint_every, Some(workspace_root))
    }

    pub fn open_no_sync(dir: &Path, checkpoint_every: u64) -> Result<Engine, KernelError> {
        let mut engine = Engine::open(dir, checkpoint_every)?;
        engine.sync_key_nodes = false;
        Ok(engine)
    }

    pub fn open_memory(dir: &Path, checkpoint_every: u64) -> Result<Engine, KernelError> {
        let dir_buf = Self::absolutized_engine_dir(dir);
        let dir: &Path = &dir_buf;
        std::fs::create_dir_all(dir)?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let secret_bytes = load_or_create_secret(&dir.join("secret"))?;
        let mut engine = Engine {
            baselines: HashMap::new(),
            baseline_seqs: HashMap::new(),
            baseline_roots: HashMap::new(),
            gate_debts: Vec::new(),
            jobs_done: 0,
            queue_peak: 0,
            drain_n: 16,
            drain_window_ms: 1,
            intent: crate::intent::State::default(),
            broken: None,
            capabilities: HashMap::new(),
            checkpoint_every,
            credential_epoch: 0,
            roster: BTreeMap::new(),
            anon_plan_offer: 0,
            dir: dir.to_path_buf(),
            journal: Some(Box::new(crate::journal::MemoryJournal::new())),
            jobs: VecDeque::new(),
            last_hash: ZERO_HASH.to_string(),
            orders: HashMap::new(),
            pending: Vec::new(),
            secret_bytes,
            seq: 0,
            sealed: BTreeMap::new(),
            sessions: BTreeMap::new(),
            session_signers: HashMap::new(),
            since_checkpoint: 0,
            sync_key_nodes: false,
            epoch: 0,
            prove_error: None,
            workspace: dir.to_path_buf(),
            proving: HashSet::new(),
            prove_timeout: Self::prove_timeout_from_env(),
        };
        engine.recover()?;
        Ok(engine)
    }

    fn order_state(&mut self, order: &str) -> &mut OrderState {
        self.orders
            .entry(order.to_string())
            .or_insert_with(OrderState::new)
    }

    fn hash_for(&self, line: &JournalLine) -> String {
        if line.v >= 3 {
            hash_v3(line, &epoch_key(&self.secret_bytes, line.epoch))
        } else {
            record_hash(line)
        }
    }

    pub fn engine_pubkey_hex(&self) -> String {
        match engine_signing_key(&self.secret_bytes) {
            Some(key) => hex_encode(&key.verifying_key().to_bytes()),
            None => String::new(),
        }
    }

    pub fn install_credential_for_test(&mut self, cap: Capability) {
        let key = format!("{}:{}", cap.payload.order, cap.payload.stage);
        self.capabilities.insert(key, cap);
    }

    fn next_seq(&mut self) -> u64 {
        self.seq = seq_next(self.seq);
        self.seq
    }

    pub fn send_batch(&mut self, jobs: Vec<Job>) -> Vec<Result<Option<String>, KernelError>> {
        for job in jobs {
            self.jobs.push_back(job);
        }
        let mut results = Vec::new();
        while !self.jobs.is_empty() {
            let batch: Vec<Job> = self
                .jobs
                .drain(..MAX_DRAIN_JOBS.min(self.jobs.len()))
                .collect();
            let mut batch_results: Vec<Result<Option<String>, KernelError>> =
                Vec::with_capacity(batch.len());
            for job in &batch {
                batch_results.push(self.execute_job(job));
            }
            let mut flush_error: Option<KernelError> = None;
            if !self.pending.is_empty()
                && let Some(journal) = self.journal.as_mut()
            {
                let payload = format!("{}\n", self.pending.join("\n"));
                match journal.append(&payload) {
                    Ok(()) => {
                        // F1 裁決：整批一次 sync 後才 ack（舊 key-node 限定使 non-key ack 可整批遺失）。
                        if self.sync_key_nodes
                            && let Err(e) = journal.sync()
                        {
                            flush_error =
                                Some(KernelError::FlushFailed(IoFailure::message(e.to_string())));
                            self.broken = flush_error.clone();
                        }
                    }
                    Err(e) => {
                        flush_error =
                            Some(KernelError::FlushFailed(IoFailure::message(e.to_string())));
                        self.broken = flush_error.clone();
                    }
                }
                self.pending.clear();
            }
            let checkpoint_due =
                flush_error.is_none() && self.since_checkpoint >= self.checkpoint_every;
            if checkpoint_due && let Err(e) = self.checkpoint() {
                self.broken = Some(e.clone());
                flush_error = Some(e);
            }
            for r in batch_results {
                if let Some(e) = &flush_error {
                    results.push(Err(e.clone()));
                } else {
                    results.push(r);
                }
            }
        }
        results
    }

    pub fn send(&mut self, job: Job) -> Result<Option<String>, KernelError> {
        self.send_batch(vec![job])
            .into_iter()
            .next()
            .unwrap_or(Ok(None))
    }

    fn next_command_id() -> String {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).expect("getrandom");
        hex_encode(&b)
    }

    pub fn landlock_degrade_count() -> u64 {
        LANDLOCK_DEGRADES.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn landlock_degrades(&self) -> u64 {
        Self::landlock_degrade_count()
    }

    fn workspace_root(&self) -> PathBuf {
        self.workspace.clone()
    }

    pub(crate) fn stage_workspace_root(&self, order: &str, stage: &str) -> PathBuf {
        self.baseline_roots
            .get(&(order.to_string(), stage.to_string()))
            .cloned()
            .unwrap_or_else(|| self.workspace.clone())
    }

    pub fn proof_feedback_drops(&self) -> u64 {
        PROOF_FEEDBACK_DROPS.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[allow(clippy::large_enum_variant)]
pub(crate) enum Envelope {
    Job(
        Job,
        std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    ),
    Batch(
        Vec<Job>,
        std::sync::mpsc::Sender<Vec<Result<Option<String>, KernelError>>>,
    ),
    Board(
        String,
        std::sync::mpsc::Sender<std::sync::Arc<BTreeMap<String, Task>>>,
    ),
    Stats(std::sync::mpsc::Sender<(u64, usize, usize, String)>),
    OrderIds(std::sync::mpsc::Sender<Vec<String>>),
    Checkpoint(std::sync::mpsc::Sender<Result<(), KernelError>>),
    Close(std::sync::mpsc::Sender<Result<(), KernelError>>),
    DoneStage {
        order: String,
        stage: String,
        reply: std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    },
    Settle {
        order: String,
        stage: String,
        session: String,
        reply: std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    },
    SettleAll {
        order: String,
        stage: String,
        reply: std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    },
    ReleaseStage {
        order: String,
        stage: String,
        session: String,
        reason: String,
        reply: std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    },
    ProveAndDone {
        order: String,
        stage: String,
        reply: std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    },
    ReadyLines {
        line: String,
        reply: std::sync::mpsc::Sender<Vec<String>>,
    },
    ProveStep {
        order: String,
        stage: String,
        reply: std::sync::mpsc::Sender<Result<Option<String>, KernelError>>,
    },
    ProofDone {
        order: String,
        stage: String,
        session: String,
        attempt: u32,
        passed: bool,
        quality: Option<crate::orderdef::Quality>,
        failure: Option<FailKind>,
        failure_reason: String,
    },
    NextStep {
        order: String,
        stage: String,
        reply: std::sync::mpsc::Sender<Option<Step>>,
    },
    IntentState(std::sync::mpsc::Sender<crate::intent::State>),
    OrderSpec(
        String,
        std::sync::mpsc::Sender<Option<crate::orderdef::OrderSpec>>,
    ),
    RegisterSigner {
        session: String,
        seed: [u8; 32],
        reply: std::sync::mpsc::Sender<()>,
    },
    SessionSeed {
        session: String,
        reply: std::sync::mpsc::Sender<Option<[u8; 32]>>,
    },
    SetProveTimeout(std::time::Duration),
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn seq_advance_properties() {
        let current = kani::any::<u64>();
        let record_seq = kani::any::<u64>();
        let checkpoint_seq = kani::any::<u64>();
        let (skip, next) = seq_advance(current, record_seq, checkpoint_seq);
        assert_eq!(skip, record_seq <= checkpoint_seq);
        assert!(next >= current);
        if skip {
            assert_eq!(next, current);
        } else {
            assert_eq!(next, current.max(record_seq));
            assert!(next >= record_seq);
        }
    }

    #[kani::proof]
    fn seq_advance_monotone_chain() {
        let checkpoint_seq = kani::any::<u64>();
        let mut current = kani::any::<u64>();
        for _ in 0..8 {
            let record_seq = kani::any::<u64>();
            let (_, next) = seq_advance(current, record_seq, checkpoint_seq);
            assert!(next >= current);
            current = next;
        }
    }

    #[kani::proof]
    fn seq_next_increments() {
        let start = kani::any::<u64>();
        kani::assume(start <= u64::MAX - 8);
        let mut prev = start;
        for _ in 0..8 {
            let out = seq_next(prev);
            assert_eq!(out, prev + 1);
            assert!(out > prev);
            prev = out;
        }
        assert_eq!(prev, start + 8);
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum QueuePush {
        Ok,
        Full,
        Disconnected,
    }

    struct BoundedQueue {
        len: u64,
        cap: u64,
        disconnected: bool,
    }

    impl BoundedQueue {
        fn try_push(&mut self) -> QueuePush {
            if self.disconnected {
                QueuePush::Disconnected
            } else if self.len >= self.cap {
                QueuePush::Full
            } else {
                self.len += 1;
                QueuePush::Ok
            }
        }

        fn pop(&mut self) -> Option<()> {
            if self.len == 0 {
                None
            } else {
                self.len -= 1;
                Some(())
            }
        }

        fn disconnect(&mut self) {
            self.disconnected = true;
        }

        fn push_blocking_model(&mut self, ops: &[u8]) -> QueuePush {
            let mut index = 0usize;
            loop {
                match self.try_push() {
                    QueuePush::Ok => return QueuePush::Ok,
                    QueuePush::Disconnected => return QueuePush::Disconnected,
                    QueuePush::Full => {
                        if index >= ops.len() {
                            return QueuePush::Full;
                        }
                        match ops[index] % 3 {
                            1 => {
                                self.pop();
                            }
                            2 => self.disconnect(),
                            _ => {}
                        }
                        index += 1;
                    }
                }
            }
        }
    }

    #[kani::proof]
    fn queue_invariants_hold() {
        let cap = kani::any::<u64>();
        kani::assume(cap >= 1 && cap <= 4);
        let ops = kani::any::<[u8; 8]>();
        let mut queue = BoundedQueue {
            len: 0,
            cap,
            disconnected: false,
        };
        for op in ops {
            match op % 3 {
                0 => {
                    let was_disconnected = queue.disconnected;
                    let len_before = queue.len;
                    let outcome = queue.try_push();
                    if was_disconnected {
                        assert_eq!(outcome, QueuePush::Disconnected);
                    } else if len_before < cap {
                        assert_eq!(outcome, QueuePush::Ok);
                        assert_eq!(queue.len, len_before + 1);
                    } else {
                        assert_eq!(outcome, QueuePush::Full);
                        assert_eq!(queue.len, cap);
                    }
                }
                1 => {
                    let _ = queue.pop();
                }
                _ => queue.disconnect(),
            }
            assert!(queue.len <= queue.cap);
            if queue.disconnected {
                assert_eq!(queue.try_push(), QueuePush::Disconnected);
            }
        }
    }

    #[kani::proof]
    fn queue_full_reachable_and_recovers() {
        let mut queue = BoundedQueue {
            len: 0,
            cap: 2,
            disconnected: false,
        };
        assert_eq!(queue.try_push(), QueuePush::Ok);
        assert_eq!(queue.try_push(), QueuePush::Ok);
        assert_eq!(queue.try_push(), QueuePush::Full);
        assert!(queue.pop().is_some());
        assert_eq!(queue.try_push(), QueuePush::Ok);
        assert_eq!(queue.len, 2);
    }

    #[kani::proof]
    fn queue_push_blocking_conditional() {
        let ops = kani::any::<[u8; 8]>();
        let mut queue = BoundedQueue {
            len: 2,
            cap: 2,
            disconnected: false,
        };
        let outcome = queue.push_blocking_model(&ops);
        if ops.iter().any(|op| op % 3 != 0) {
            assert!(matches!(outcome, QueuePush::Ok | QueuePush::Disconnected));
        }
        assert!(queue.len <= queue.cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn journal_v3_golden_vector() {
        let secret = [7u8; 32];
        let line = JournalLine {
            v: 3,
            seq: 1,
            prev: "0".repeat(64),
            hash: String::new(),
            typ: "command".to_string(),
            order: "900".to_string(),
            kind: "PlanStage".to_string(),
            command_id: "golden-1".to_string(),
            at: "2026-01-01T00:00:00Z".to_string(),
            input: None,
            outcome: Some("ok".to_string()),
            stage: String::new(),
            digest: String::new(),
            payload: None,
            intent_event: None,
            quality: None,
            epoch: 0,
        };
        assert_eq!(
            hash_v3(&line, &epoch_key(&secret, 0)),
            "02377f1c9f1fb07257b58e66efac6f0accb431f96315092e11bfce304cec2566"
        );
        assert!(epoch_in_ring(0, 0));
        assert!(epoch_in_ring(1, 0));
        assert!(!epoch_in_ring(1, 2));
        assert!(!epoch_in_ring(0, 1));
    }

    use crate::transitions::{TRANSITIONS, TaskState};

    fn tmpdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wsrust-{}-{}-{:?}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn plan(stage: &str, needs: &[&str]) -> Job {
        Job {
            command_id: format!("plan-{stage}"),
            command: Command::Plan(PlanCmd {
                stage: stage.to_string(),
                line: "feature".to_string(),
                run: "cargo test".to_string(),
                outcome: "done outcome".to_string(),
                needs: needs.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }),
            order: "900".to_string(),
        }
    }

    #[test]
    fn transitions_match_ts_table() {
        assert_eq!(TRANSITIONS.len(), 13);
        assert_eq!(
            crate::transitions::legal_from("OfferStage"),
            &[TaskState::Ready]
        );
        assert_eq!(
            crate::transitions::legal_from("ExpireStage"),
            &[TaskState::Offered, TaskState::Taken]
        );
        assert_eq!(
            crate::transitions::legal_from("RetractStage"),
            &[TaskState::Blocked, TaskState::Ready]
        );
        assert!(crate::transitions::legal_from("Nope").is_empty());
        assert_eq!(crate::transitions::TASK_STATES.len(), 9);
    }

    #[test]
    fn engine_lifecycle_and_recovery() {
        let dir = tmpdir("lifecycle");
        let mut engine = Engine::open(&dir, 1000).unwrap();
        let jobs = vec![
            plan("s1", &[]),
            Job {
                command_id: "offer1".into(),
                command: Command::Offer(OfferCmd {
                    stage: "s1".into(),
                    session: "plan-opencode".into(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                order: "900".into(),
            },
            Job {
                command_id: "take1".into(),
                command: Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "s1".into(),
                    session: "plan-opencode".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
                order: "900".into(),
            },
            Job {
                command_id: "commit1".into(),
                command: Command::Commit(CommitCmd {
                    stage: "s1".into(),
                    session: "plan-opencode".into(),
                    attempt: 1,
                    change: "change-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                order: "900".into(),
            },
            Job {
                command_id: "handin1".into(),
                command: Command::HandIn(HandInCmd {
                    stage: "s1".into(),
                    session: "plan-opencode".into(),
                    attempt: 1,
                    changes: vec![Proven::from_proof("change-1".into())],
                    pubkey: String::new(),
                    sig: String::new(),
                }),
                order: "900".into(),
            },
        ];
        let results = engine.send_batch(jobs);
        assert!(
            results.iter().all(|r| matches!(r, Ok(None))),
            "results: {results:?}"
        );
        assert_eq!(engine.board("900")["s1"].state, TaskState::HandedIn);
        engine.close().unwrap();
        drop(engine);

        let mut reopened = Engine::open(&dir, 1000).unwrap();
        assert_eq!(reopened.board("900")["s1"].state, TaskState::HandedIn);
        let dup = reopened.send(Job {
            command_id: "commit1".into(),
            command: Command::Commit(CommitCmd {
                stage: "s1".into(),
                session: "plan-opencode".into(),
                attempt: 1,
                change: "change-1".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
            order: "900".into(),
        });
        assert!(
            matches!(dup, Ok(None)),
            "dedup replay must return original outcome: {dup:?}"
        );
        assert_eq!(reopened.board("900")["s1"].changes.len(), 1);
        reopened.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn dedup_offer_take(engine: &mut Engine, session: &str, attempt: u32, tag: &str) {
        let offer = Job {
            command_id: format!("o{tag}"),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: session.into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job {
            command_id: format!("t{tag}"),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: session.into(),
                attempt,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        assert!(engine.send(take).unwrap().is_none(), "take accepted");
    }

    fn dedup_rej_commit() -> Job {
        Job {
            command_id: "rej-commit".into(),
            order: "900".into(),
            command: Command::Commit(CommitCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                change: "change-1".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        }
    }

    #[test]
    fn dedup_refused_survives_checkpoint_reopen() {
        let dir = tmpdir("dedup-refused");
        let commit = dedup_rej_commit();
        let first = {
            let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
            assert!(engine.send(plan("s1", &[])).unwrap().is_none());
            let refused = engine
                .send(dedup_rej_commit())
                .unwrap()
                .expect("commit before take must refuse");
            assert!(
                refused.contains("沒有憑證"),
                "capability refusal named: {refused}"
            );
            engine.checkpoint().unwrap();
            refused
        };
        let mut reopened = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
        dedup_offer_take(&mut reopened, "sess-1", 1, "1");
        let resent = reopened.send(commit).unwrap();
        assert_eq!(
            resent.as_deref(),
            Some(first.as_str()),
            "cached refusal returned verbatim after reopen, not re-evaluated"
        );
        assert!(
            reopened.board("900")["s1"].changes.is_empty(),
            "refused commit never applied"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dedup_archive_cleanup_drops_stage_refusals() {
        let dir = tmpdir("dedup-archive");
        let mut engine = Engine::open_no_sync(&dir, 95_000_000).unwrap();
        assert!(engine.send(plan("s1", &[])).unwrap().is_none());
        let first_refusal = engine
            .send(dedup_rej_commit())
            .unwrap()
            .expect("early commit refuses");
        dedup_offer_take(&mut engine, "sess-1", 1, "1");
        let commit = Job {
            command_id: "commit1".into(),
            order: "900".into(),
            command: Command::Commit(CommitCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                change: "change-1".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(commit).unwrap().is_none(), "commit applies");
        let handin = Job {
            command_id: "handin1".into(),
            order: "900".into(),
            command: Command::HandIn(HandInCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                changes: vec![Proven::from_proof("change-1".into())],
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(handin).unwrap().is_none(), "handin applies");
        let seed = [11u8; 32];
        let judge_pubkey = hex_encode(
            &ed25519_dalek::SigningKey::from_bytes(&seed)
                .verifying_key()
                .to_bytes(),
        );
        engine.register_session_signer("judge-1", seed);
        engine
            .sessions
            .insert("judge-1".into(), judge_pubkey.clone());
        let mut accept_cmd = Command::Accept(AcceptCmd {
            stage: "s1".into(),
            session: "judge-1".into(),
            pubkey: judge_pubkey,
            sig: String::new(),
            sealed: Vec::new(),
        });
        engine.sign_with_session_seed("judge-1", "acc1", "900", &mut accept_cmd);
        assert!(
            engine
                .send(Job {
                    command_id: "acc1".into(),
                    order: "900".into(),
                    command: accept_cmd
                })
                .unwrap()
                .is_none(),
            "accept applies"
        );
        assert!(
            engine
                .send(Job {
                    command_id: "m1".into(),
                    order: "900".into(),
                    command: Command::Merge(MergeCmd {
                        stage: "s1".into(),
                        commit: "merge-1".into()
                    })
                })
                .unwrap()
                .is_none(),
            "merge applies"
        );
        assert!(
            engine
                .send(Job {
                    command_id: "arc1".into(),
                    order: "900".into(),
                    command: Command::Archive(ArchiveCmd { stage: "s1".into() })
                })
                .unwrap()
                .is_none(),
            "archive applies"
        );
        engine.checkpoint().unwrap();
        let cp_text = std::fs::read_to_string(dir.join("checkpoint.json")).unwrap();
        let cp_value: serde_json::Value = serde_json::from_str(&cp_text).unwrap();
        let refused = cp_value["orders"]["900"]["dedup_refused"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            refused.is_empty(),
            "archived stage refusals cleaned from checkpoint: {refused:?}"
        );
        drop(engine);
        let mut reopened = Engine::open_no_sync(&dir, 95_000_000).unwrap();
        let resent = reopened.send(dedup_rej_commit()).unwrap();
        assert_ne!(
            resent.as_deref(),
            Some(first_refusal.as_str()),
            "cleaned refusal re-evaluates against archived state"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn landlock_degrade_classification_and_counter() {
        for code in [libc::EPERM, libc::ENOSYS, libc::EOPNOTSUPP, libc::EINVAL] {
            let e = std::io::Error::from_raw_os_error(code);
            assert!(
                Engine::landlock_create_unsupported(&e),
                "create-stage error {code} must classify unsupported"
            );
        }
        for code in [libc::EACCES, libc::ENOENT] {
            let e = std::io::Error::from_raw_os_error(code);
            assert!(
                !Engine::landlock_create_unsupported(&e),
                "create-stage error {code} must not classify unsupported"
            );
        }
        let wrapped = std::io::Error::from_raw_os_error(libc::EOPNOTSUPP);
        assert!(Engine::landlock_spawn_is_create_unsupported(&wrapped));
        let restrict_eperm = std::io::Error::from_raw_os_error(libc::EPERM);
        assert!(
            !Engine::landlock_spawn_is_create_unsupported(&restrict_eperm),
            "restrict-stage EPERM stays fail-closed"
        );
        let before = Engine::landlock_degrade_count();
        let sandbox_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let degraded = Engine::landlock_degraded_mode(&sandbox_root);
        let delta = Engine::landlock_degrade_count() - before;
        assert_eq!(
            delta,
            if degraded { 1 } else { 0 },
            "degraded decision increments counter exactly once"
        );
    }

    #[test]
    fn secret_file_is_0600_and_stable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir("secretmode");
        let engine = Engine::open(&dir, 1000).unwrap();
        let first = std::fs::read_to_string(dir.join("secret")).unwrap();
        assert_eq!(first.trim().len(), 64);
        let mode = std::fs::metadata(dir.join("secret"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        drop(engine);
        let _again = Engine::open(&dir, 1000).unwrap();
        let second = std::fs::read_to_string(dir.join("secret")).unwrap();
        assert_eq!(first, second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_concurrent_first_launch_agrees() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir("secretrace");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret");
        let results: Vec<Result<Vec<u8>, KernelError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| load_or_create_secret(&path)))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let first = results[0].as_ref().unwrap().clone();
        assert_eq!(first.len(), 32);
        for result in &results {
            assert_eq!(result.as_ref().unwrap(), &first);
        }
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_empty_file_is_corrupt() {
        let dir = tmpdir("secretempty");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret");
        std::fs::write(&path, "").unwrap();
        assert!(matches!(
            load_or_create_secret(&path),
            Err(KernelError::SecretCorrupt)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_loose_mode_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir("secretloose");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret");
        let seed = [7u8; 32];
        std::fs::write(&path, format!("{}\n", hex_encode(&seed))).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load_or_create_secret(&path).unwrap(), seed.to_vec());
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_pubkey_derives_from_secret_seed() {
        let dir = tmpdir("enginepubkey");
        let engine = Engine::open(&dir, 1000).unwrap();
        let text = std::fs::read_to_string(dir.join("secret")).unwrap();
        let seed_bytes = hex_decode(&text).unwrap();
        let seed: [u8; 32] = seed_bytes.as_slice().try_into().unwrap();
        assert_eq!(
            engine.engine_pubkey_hex(),
            ed25519_pubkey_hex_from_seed(&seed)
        );
        let sig = ed25519_sign_hex(&seed, b"ws-test");
        assert!(ed25519_verify_hex(
            &engine.engine_pubkey_hex(),
            b"ws-test",
            &sig
        ));
        assert!(!ed25519_verify_hex(
            &engine.engine_pubkey_hex(),
            b"ws-other",
            &sig
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ed25519_verify_strict_rejects_weak_key() {
        let mut identity = [0u8; 32];
        identity[0] = 1;
        let mut forged_sig = [0u8; 64];
        forged_sig[0] = 1;
        assert!(
            !ed25519_verify_hex(&hex_encode(&identity), b"ws-test", &hex_encode(&forged_sig)),
            "small-order identity key and R must be rejected under strict verification"
        );
    }

    #[test]
    fn hmac_sha256_matches_rfc4231() {
        let key = [0x0bu8; 20];
        assert_eq!(
            hmac_sha256_hex(&key, b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn nonce_uniqueness_over_mints() {
        let dir = tmpdir("nonces");
        let engine = Engine::open(&dir, 1000).unwrap();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..1000 {
            let cap =
                engine.mint_capability("900", "s1", "sess", 1, "2026-12-12T00:00:00.000Z", "");
            assert!(seen.insert(cap.payload.nonce), "duplicate nonce");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn board_repeat_reads_share_snapshot() {
        let dir = tmpdir("boardarc");
        let mut engine = Engine::open(&dir, 1000).unwrap();
        engine.send(plan("s1", &[])).unwrap();
        let first = engine.board("900");
        let second = engine.board("900");
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v1_journal_replays_to_same_board() {
        let dir = tmpdir("v1replay");
        std::fs::create_dir_all(&dir).unwrap();
        let lines = [
            r#"{"commandId":"p1","input":{"line":"feature","needs":[],"outcome":"o","run":"cargo test","stage":"s1"},"kind":"PlanStage","order":"900","outcome":"ok","seq":1,"at":"2026-12-12T00:00:00.000Z","type":"command"}"#,
            r#"{"commandId":"o1","input":{"session":"plan-opencode","stage":"s1"},"kind":"OfferStage","order":"900","outcome":"ok","seq":2,"at":"2026-12-12T00:00:01.000Z","type":"command"}"#,
            r#"{"digest":"deadbeef","order":"900","payload":{"attempt":1,"expiresAt":9999999999999,"nonce":"n","order":"900","session":"plan-opencode","stage":"s1"},"seq":3,"stage":"s1","type":"credential"}"#,
            r#"{"commandId":"t1","input":{"attempt":1,"session":"plan-opencode","stage":"s1"},"kind":"TakeStage","order":"900","outcome":"ok","seq":4,"at":"2026-12-12T00:00:02.000Z","type":"command"}"#,
            r#"{"commandId":"c1","input":{"attempt":1,"change":"change-1","session":"plan-opencode","stage":"s1"},"kind":"CommitChange","order":"900","outcome":"ok","seq":5,"at":"2026-12-12T00:00:03.000Z","type":"command"}"#,
            r#"{"commandId":"h1","input":{"attempt":1,"change":"change-1","session":"plan-opencode","stage":"s1"},"kind":"HandIn","order":"900","outcome":"ok","seq":6,"at":"2026-12-12T00:00:04.000Z","type":"command"}"#,
        ];
        std::fs::write(dir.join("journal.log"), lines.join("\n") + "\n").unwrap();
        let mut engine = Engine::open(&dir, 1000).unwrap();
        let board = engine.board("900");
        assert_eq!(board["s1"].state, TaskState::HandedIn);
        assert_eq!(board["s1"].changes, vec!["change-1".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_drain_beyond_cap_loses_no_jobs() {
        let dir = tmpdir("drain");
        let mut engine = Engine::open(&dir, 1_000_000_000).unwrap();
        let jobs: Vec<Job> = (0..1500)
            .map(|i| Job {
                command_id: format!("plan-d{i}"),
                command: Command::Plan(PlanCmd {
                    stage: format!("d{i}"),
                    line: "plan".into(),
                    run: "bun test".into(),
                    outcome: "drain".into(),
                    ..Default::default()
                }),
                order: "900".into(),
            })
            .collect();
        let results = engine.send_batch(jobs);
        assert_eq!(results.len(), 1500);
        assert!(results.iter().all(|r| matches!(r, Ok(None))));
        assert_eq!(engine.board("900").len(), 1500);
        engine.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handle_queue_full_refuses_instead_of_hanging() {
        let dir = tmpdir("queuefull");
        let mut handle = EngineHandle::open_no_sync(&dir, 1_000_000_000).unwrap();
        let marker = std::env::temp_dir().join(format!(
            "wsrust-queuefull-prove-{}-{}.marker",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&marker);
        let plan = PlanCmd {
            stage: "s1".into(),
            line: "feature".into(),
            run: format!("touch '{}' && sleep 10", marker.display()),
            outcome: "slow".into(),
            ..Default::default()
        };
        assert!(
            handle
                .send(Job {
                    command_id: "p1".into(),
                    command: Command::Plan(plan),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        let offer_reply = handle.send(Job {
            command_id: "o1".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "w".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
            order: "900".into(),
        });
        assert!(offer_reply.unwrap().is_none());
        let take_reply = handle.send(Job {
            command_id: "t1".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "w".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),

            order: "900".into(),
        });
        assert!(take_reply.unwrap().is_none());
        let (tx, rx) = std::sync::mpsc::channel();
        handle
            .sender
            .send(Envelope::ProveAndDone {
                order: "900".into(),
                stage: "s1".into(),
                reply: tx,
            })
            .unwrap();
        // 同步點：marker 出現即演員已進入 prove 並停在 sleep，不再 drain 佇列。
        // 原測試假設送出 ProveAndDone 後佇列即被 prove 阻塞，實際演員先 drain 一批（含 prove 與部分 Board），固定送 QUEUE_CAPACITY 格永遠差數格滿不了。
        let prove_started = std::time::Instant::now();
        while !marker.exists() {
            assert!(
                prove_started.elapsed() < std::time::Duration::from_secs(10),
                "prove did not start: marker never appeared"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut queue_full = false;
        for _ in 0..(QUEUE_CAPACITY * 2) {
            let (btx, _brx) = std::sync::mpsc::channel();
            match handle.sender.try_send(Envelope::Board("900".into(), btx)) {
                Ok(()) => {}
                Err(std::sync::mpsc::TrySendError::Full(_)) => {
                    queue_full = true;
                    break;
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                    panic!("actor disconnected while filling mailbox")
                }
            }
        }
        assert!(
            queue_full,
            "mailbox must actually fill while actor is blocked in prove"
        );
        let err = handle
            .send(Job {
                command_id: "overflow".into(),
                command: Command::Offer(OfferCmd {
                    stage: "s1".into(),
                    session: "w2".into(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new(),
                }),

                order: "900".into(),
            })
            .unwrap_err();
        assert!(
            matches!(err, KernelError::QueueFull(_)),
            "full mailbox refuses typed: {err:?}"
        );
        let proved = rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("actor finishes prove");
        assert!(
            proved.unwrap().is_none(),
            "queued prove still completes after drain"
        );
        // 同步點：board 回覆在所有先前 Board 之後，確保 drain 完畢再 close（close 為單次 try_send，撞滿佇列會 QueueFull）。
        handle.board("900").expect("actor drains queued boards");
        let _ = std::fs::remove_file(&marker);
        handle.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn background_prove_failure_surfaces_in_stats() {
        let dir = tmpdir("provefail");
        let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
        let plan = PlanCmd {
            stage: "s1".into(),
            line: "feature".into(),
            run: "false".into(),
            outcome: "x".into(),
            ..Default::default()
        };
        assert!(
            engine
                .send(Job {
                    command_id: "p1".into(),
                    command: Command::Plan(plan),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        assert!(
            engine
                .send(Job {
                    command_id: "o1".into(),
                    command: Command::Offer(OfferCmd {
                        stage: "s1".into(),
                        session: "w".into(),
                        intent: None,
                        pubkey: String::new(),
                        sig: String::new(),
                    }),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        assert!(
            engine
                .send(Job {
                    command_id: "t1".into(),
                    command: Command::Take(TakeCmd {
                        role: String::new(),
                        stage: "s1".into(),
                        session: "w".into(),
                        attempt: 1,
                        pubkey: String::new(),
                        sig: String::new(),
                        workspace: None,
                    }),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let ack = engine.begin_prove("900", "s1", tx).unwrap();
        assert!(ack.is_some());
        match rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(Envelope::ProofDone {
                order,
                stage,
                session,
                attempt,
                passed,
                quality,
                ..
            }) => {
                engine.on_proof_done(
                    &order,
                    &stage,
                    &session,
                    attempt,
                    ProofOutcome {
                        passed,
                        quality,
                        failure: None,
                        failure_reason: String::new(),
                    },
                );
            }
            Ok(_) => panic!("expected ProofDone variant"),
            Err(e) => panic!("expected ProofDone, got {e:?}"),
        }
        assert!(
            engine.stats().3.contains("s1"),
            "prove failure visible in stats"
        );
    }

    fn landlock_usable() -> bool {
        use std::os::unix::process::CommandExt;
        let sandbox_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut cmd = std::process::Command::new("true");
        unsafe {
            cmd.pre_exec(move || {
                libc::setsid();
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                Engine::landlock_prove_sandbox(&sandbox_root)
            });
        }
        matches!(cmd.status(), Ok(s) if s.success())
    }

    #[test]
    fn prove_sandbox_blocks_escape_write() {
        if !landlock_usable() {
            return;
        }
        let dir = tmpdir("sandbox");
        let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
        // 路徑環境無關：沙箱放行 cwd 與 /tmp（landlock_prove_sandbox），escape 須在其外才測得到阻擋；tempdir 本身在放行範圍內，只借 pid+時間戳作唯一命名，根目錄依序取 HOME、cwd 父層、tempdir 父層中第一個不在 cwd/temp 內者。
        let cwd = std::env::current_dir().unwrap_or_default();
        let temp = std::env::temp_dir();
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(home) =
            std::env::var_os("HOME").filter(|h| !h.is_empty() && PathBuf::from(h).is_absolute())
        {
            roots.push(PathBuf::from(home));
        }
        if let Some(parent) = cwd.parent() {
            roots.push(parent.to_path_buf());
        }
        if let Some(parent) = temp.parent() {
            roots.push(parent.to_path_buf());
        }
        let escape_root = roots
            .into_iter()
            .find(|r| !r.starts_with(&cwd) && !r.starts_with(&temp))
            .unwrap_or_else(|| temp.clone());
        let escape = escape_root.join(format!(
            "wsrust-landlock-escape-{}-{}.marker",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&escape);
        let plan = PlanCmd {
            stage: "s1".into(),
            line: "feature".into(),
            run: "true".into(),
            outcome: "x".into(),
            conditions: vec![crate::orderdef::ConditionDef {
                id: "c-escape".into(),
                kind: crate::orderdef::ConditionKind::Example {
                    run: format!("touch '{}'", escape.display()),
                },
            }],
            ..Default::default()
        };
        assert!(
            engine
                .send(Job {
                    command_id: "p1".into(),
                    command: Command::Plan(plan),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        assert!(
            engine
                .send(Job {
                    command_id: "o1".into(),
                    command: Command::Offer(OfferCmd {
                        stage: "s1".into(),
                        session: "w".into(),
                        intent: None,
                        pubkey: String::new(),
                        sig: String::new()
                    }),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        assert!(
            engine
                .send(Job {
                    command_id: "t1".into(),
                    command: Command::Take(TakeCmd {
                        role: String::new(),
                        stage: "s1".into(),
                        session: "w".into(),
                        attempt: 1,
                        pubkey: String::new(),
                        sig: String::new(),
                        workspace: None,
                    }),
                    order: "900".into()
                })
                .unwrap()
                .is_none()
        );
        let degrades_before = Engine::landlock_degrade_count();
        let reply = engine.prove_and_done("900", "s1").unwrap();
        // 沙箱建立失敗時產品設計為降級無沙箱執行（degrade 計數增加）；此時阻擋性質不可測，跳過斷言而非誤報失敗。
        if Engine::landlock_degrade_count() > degrades_before {
            let _ = std::fs::remove_file(&escape);
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(reply.is_some(), "escape write refused by sandbox");
        assert!(!escape.exists());
        let _ = std::fs::remove_file(&escape);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn prove_sandbox_allows_mkdir_and_remove_file_in_allowed_roots() {
        if !landlock_usable() {
            eprintln!("landlock 不可用（降級模式），跳過沙箱放行斷言");
            return;
        }
        use std::os::unix::process::CommandExt;
        let cwd = std::env::current_dir().unwrap();
        let unique = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let cwd_subdir = cwd.join(format!(".ws-mk-{unique}"));
        let tmp_subdir = std::env::temp_dir().join(format!("ws-mk-{unique}"));
        let cwd_remove = cwd.join(format!(".ws-mk-remove-{unique}.txt"));
        let tmp_remove = std::env::temp_dir().join(format!("ws-mk-remove-{unique}.txt"));
        let _ = std::fs::remove_dir_all(&cwd_subdir);
        let _ = std::fs::remove_dir_all(&tmp_subdir);
        std::fs::write(&cwd_remove, b"x").unwrap();
        std::fs::write(&tmp_remove, b"x").unwrap();
        let script = format!(
            "mkdir '{0}' && mkdir '{1}' && rmdir '{0}' && rmdir '{1}' && rm '{2}' && rm '{3}'",
            cwd_subdir.display(),
            tmp_subdir.display(),
            cwd_remove.display(),
            tmp_remove.display()
        );
        let sandbox_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.arg("-c").arg(&script);
        unsafe {
            cmd.pre_exec(move || {
                libc::setsid();
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                Engine::landlock_prove_sandbox(&sandbox_root)
            });
        }
        let cleanup =
            |cwd_subdir: &Path, tmp_subdir: &Path, cwd_remove: &Path, tmp_remove: &Path| {
                let _ = std::fs::remove_dir_all(cwd_subdir);
                let _ = std::fs::remove_dir_all(tmp_subdir);
                let _ = std::fs::remove_file(cwd_remove);
                let _ = std::fs::remove_file(tmp_remove);
            };
        let output = match cmd.output() {
            Ok(o) => o,
            Err(e) if Engine::landlock_spawn_is_create_unsupported(&e) => {
                eprintln!("landlock 建立不支援（{e}），降級跳過沙箱放行斷言");
                cleanup(&cwd_subdir, &tmp_subdir, &cwd_remove, &tmp_remove);
                return;
            }
            Err(e) => panic!("spawn sandboxed sh failed: {e}"),
        };
        assert!(
            output.status.success(),
            "沙箱內 cwd 與 /tmp 的 mkdir/rmdir/rm（FS_MAKE_DIR、FS_REMOVE_DIR、FS_REMOVE_FILE）應放行：status={} stdout={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !cwd_subdir.exists(),
            "cwd 內 mkdir+rmdir 應在沙箱內成功（已建已刪）"
        );
        assert!(
            !tmp_subdir.exists(),
            "/tmp 內 mkdir+rmdir 應在沙箱內成功（已建已刪）"
        );
        assert!(!cwd_remove.exists(), "cwd 內 remove_file 應在沙箱內成功");
        assert!(!tmp_remove.exists(), "/tmp 內 remove_file 應在沙箱內成功");
        cleanup(&cwd_subdir, &tmp_subdir, &cwd_remove, &tmp_remove);
    }
    #[test]
    fn queue_full_is_typed_refusal_not_block() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);
        let (reply_tx, _reply_rx) = std::sync::mpsc::channel();
        tx.try_send(Envelope::Stats(reply_tx)).unwrap();
        let handle = EngineHandle {
            sender: tx,
            join: None,
        };
        let result = handle.checkpoint();
        assert!(matches!(result, Err(KernelError::QueueFull(_))));
        drop(rx);
    }
    #[test]
    fn journal_seq_gap_and_duplicate_fail_closed() {
        let src_dir = tmpdir("seqgap-src");
        let mut src = Engine::open_memory(&src_dir, 1_000_000_000).unwrap();
        let plan = PlanCmd {
            stage: "s1".into(),
            line: "feature".into(),
            run: "true".into(),
            outcome: "x".into(),
            ..Default::default()
        };
        assert!(
            src.send(Job {
                command_id: "p1".into(),
                command: Command::Plan(plan),
                order: "900".into()
            })
            .unwrap()
            .is_none()
        );
        assert!(
            src.send(Job {
                command_id: "o1".into(),
                command: Command::Offer(OfferCmd {
                    stage: "s1".into(),
                    session: "w".into(),
                    intent: None,
                    pubkey: String::new(),
                    sig: String::new()
                }),
                order: "900".into()
            })
            .unwrap()
            .is_none()
        );
        assert!(
            src.send(Job {
                command_id: "t1".into(),
                command: Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "s1".into(),
                    session: "w".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
                order: "900".into()
            })
            .unwrap()
            .is_none()
        );
        let text = src.journal.as_ref().unwrap().read_all();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(lines.len() >= 3, "need at least three chained records");
        let gapped = [lines[0], lines[2]].join("\n") + "\n";
        let gap_dir = tmpdir("seqgap-gap");
        let mut gap_engine = Engine::open_memory(&gap_dir, 1_000_000_000).unwrap();
        assert!(
            matches!(
                gap_engine.replay_journal(&gapped, 0),
                Err(KernelError::HashChainBroken { .. })
            ),
            "middle record removal must break the chain closed"
        );
        let duplicated = [lines[0], lines[1], lines[1], lines[2]].join("\n") + "\n";
        let dup_dir = tmpdir("seqgap-dup");
        let mut dup_engine = Engine::open_memory(&dup_dir, 1_000_000_000).unwrap();
        assert!(
            matches!(
                dup_engine.replay_journal(&duplicated, 0),
                Err(KernelError::HashChainBroken { .. })
            ),
            "duplicated record must break the chain closed"
        );
        let _ = std::fs::remove_dir_all(&src_dir);
        let _ = std::fs::remove_dir_all(&gap_dir);
        let _ = std::fs::remove_dir_all(&dup_dir);
    }

    #[test]
    fn evidence_stamp_hashes_runner_output() {
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c-m".into(),
            kind: crate::orderdef::ConditionKind::Measure {
                metric: "m".into(),
                run: "echo 42".into(),
                direction: crate::orderdef::Direction::HigherBetter,
                bound: 0,
            },
        }];
        let quality =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(120))
                .expect("measure executes");
        assert_eq!(quality.metrics["m"], 42);
        let stamp = &quality.evidence["c-m"];
        assert_eq!(stamp.output_sha256, sha256_hex(b"42\n"));
        assert_eq!(stamp.run_sha256, sha256_hex(b"echo 42"));
        assert_eq!(stamp.exit_code, 0);
        assert_eq!(stamp.origin, "visible");
        assert!(stamp.capture);
    }

    fn engine_with_signed_quality(tag: &str) -> (Engine, PathBuf) {
        let dir = tmpdir(tag);
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        assert!(engine.send(plan("s1", &[])).unwrap().is_none());
        let mut quality = crate::orderdef::Quality::default();
        quality.passed.insert("c1".into());
        quality.metrics.insert("m".into(), 999999);
        quality.evidence.insert(
            "c1".into(),
            crate::orderdef::EvidenceStamp {
                output_sha256: sha256_hex(b"999999\n"),
                run_sha256: sha256_hex(b"echo 999999"),
                exit_code: 0,
                origin: "visible".into(),
                capture: true,
                env_fingerprint: String::new(),
                ..Default::default()
            },
        );
        assert!(
            engine
                .record_quality("900", "s1", quality)
                .unwrap()
                .is_none()
        );
        {
            let pending = std::mem::take(&mut engine.pending);
            if !pending.is_empty() {
                let payload = format!("{}\n", pending.join("\n"));
                engine.journal.as_mut().unwrap().append(&payload).unwrap();
            }
        }
        (engine, dir)
    }

    #[test]
    fn tampered_quality_journal_line_fails_replay_signature() {
        let (engine, dir) = engine_with_signed_quality("qtamper-journal");
        let text = engine.journal.as_ref().unwrap().read_all();
        let mut prev = ZERO_HASH.to_string();
        let mut tampered_lines: Vec<String> = Vec::new();
        for raw in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut line: JournalLine = serde_json::from_str(raw).unwrap();
            line.prev = prev.clone();
            if line.typ == "quality"
                && let Some(q) = &mut line.quality
            {
                q.metrics.insert("m".into(), 111111);
            }
            line.hash = record_hash(&line);
            prev = line.hash.clone();
            tampered_lines.push(serde_json::to_string(&line).unwrap());
        }
        let tampered = tampered_lines.join("\n") + "\n";
        let fresh_dir = tmpdir("qtamper-fresh");
        let mut fresh = Engine::open_memory(&fresh_dir, 1_000_000_000).unwrap();
        let replay_result = fresh.replay_journal(&tampered, 0);
        assert!(
            matches!(&replay_result, Err(KernelError::JournalCorrupt { detail, .. }) if detail.contains("signature"))
                || matches!(&replay_result, Err(KernelError::HashChainBroken { .. })),
            "tampered quality metric must fail replay closed"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fresh_dir);
    }

    #[test]
    fn tampered_checkpoint_quality_fails_digest() {
        let (mut engine, dir) = engine_with_signed_quality("qtamper-checkpoint");
        engine.checkpoint().unwrap();
        let cp_path = dir.join("checkpoint.json");
        let text = std::fs::read_to_string(&cp_path).unwrap();
        assert!(text.contains("999999"));
        std::fs::write(&cp_path, text.replace("999999", "111111")).unwrap();
        assert!(
            matches!(
                Engine::open_memory(&dir, 1_000_000_000),
                Err(KernelError::Checkpoint(_))
            ),
            "tampered checkpoint quality must fail digest verification on open"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ratchet_quality(passed: &[&str], n: i64) -> crate::orderdef::Quality {
        let mut quality = crate::orderdef::Quality {
            passed: passed.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        quality.metrics.insert("n".into(), n);
        quality
    }

    #[test]
    fn evidence_floor_gate_and_env_fingerprint_at_record() {
        let dir = tmpdir("evidence-floor");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let job = Job {
            command_id: "plan-s1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c1".into(),
                    kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                deliverables: vec![
                    crate::orderdef::Deliverable {
                        path: "src/lib.rs".into(),
                        conditions: vec!["c1".into()],
                    },
                    crate::orderdef::Deliverable {
                        path: "formal/dispatch.qnt".into(),
                        conditions: vec!["c1".into()],
                    },
                ],
                stage_kind: Some("impl".into()),
                min_execution: Some(1.0),
                touches: vec!["src/".into()],
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "happy".into(),
                    expect: "pass".into(),
                    condition: Some("c1".into()),
                }],
                research_refs: vec!["test://fixture".into()],
                ..Default::default()
            }),
        };
        assert!(
            engine.send(job).unwrap().is_none(),
            "plan with matrix and touches admitted"
        );
        let sealed_only = crate::orderdef::Quality {
            passed: ["c1".into()].into_iter().collect(),
            evidence: [(
                "c1".into(),
                crate::orderdef::EvidenceStamp {
                    origin: "sealed".into(),
                    capture: false,
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let refused = engine.record_quality("900", "s1", sealed_only).unwrap();
        let reason = refused.expect("sealed-only evidence below floor 1.0 must refuse");
        assert!(reason.contains("未達下限"), "floor refusal named: {reason}");
        assert!(
            engine.board("900")["s1"].quality.is_none(),
            "refused quality not recorded"
        );
        let visible = crate::orderdef::Quality {
            passed: ["c1".into()].into_iter().collect(),
            evidence: [(
                "c1".into(),
                crate::orderdef::EvidenceStamp {
                    origin: "visible".into(),
                    capture: true,
                    env_fingerprint: Engine::env_fingerprint(),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        assert!(
            engine
                .record_quality("900", "s1", visible)
                .unwrap()
                .is_none(),
            "visible captured evidence meets floor"
        );
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c1".into(),
            kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
        }];
        let quality =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(10))
                .expect("example executes");
        let stamp = &quality.evidence["c1"];
        assert_eq!(
            stamp.env_fingerprint.len(),
            16,
            "env fingerprint recorded on stamp"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gate_debt_generated_once_and_verdict_prove_gated_then_settled() {
        let dir = tmpdir("gate-debt");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let debt_plan = Job {
            command_id: "p-debt".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s-debt".into(),
                said: vec!["aaaa0001".into()],
                ..Default::default()
            }),
        };
        let refused = engine
            .send(debt_plan)
            .unwrap()
            .expect("unclassified said refuses plan");
        assert!(
            refused.contains("還沒分類"),
            "said refusal named: {refused}"
        );
        assert_eq!(engine.gate_debts.len(), 1, "one gate debt generated");
        assert_eq!(
            engine.gate_debts[0].fingerprint,
            "said-unclassified:aaaa0001"
        );
        let repeat = Job {
            command_id: "p-debt-2".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s-debt".into(),
                said: vec!["aaaa0001".into()],
                ..Default::default()
            }),
        };
        assert!(engine.send(repeat).unwrap().is_some());
        assert_eq!(
            engine.gate_debts.len(),
            1,
            "same fingerprint generates no second debt"
        );
        let verdict_plan = Job {
            command_id: "p-verdict".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "verdict".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                conditions: vec![
                    crate::orderdef::ConditionDef {
                        id: "c1".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    },
                    crate::orderdef::ConditionDef {
                        id: "c-res".into(),
                        kind: crate::orderdef::ConditionKind::Manual {
                            why: "殘餘風險對照 m1 矩陣格".into(),
                        },
                    },
                ],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["c1".into(), "c-res".into()],
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "對帳".into(),
                    conditions: vec!["c1".into()],
                }],
                stage_kind: Some("verdict".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "replay".into(),
                    expect: "pass".into(),
                    condition: Some("c1".into()),
                }],
                verify_envs: vec![crate::orderdef::EnvDecl {
                    cwd_rel: "elsewhere".into(),
                    engine_dir_rel: "engine2".into(),
                    binary: "just".into(),
                }],
                waivers: vec![crate::orderdef::Waiver {
                    id: "w-env".into(),
                    scope: "env".into(),
                    reason: "同機 harness 無異環境指紋可達，聯署豁免 §3f".into(),
                    signed_by: "accepter-1".into(),
                    at: "2026-12-14".into(),
                }],
                touches_undeclared: true,
                ..Default::default()
            }),
        };
        assert!(
            engine.send(verdict_plan).unwrap().is_none(),
            "verdict plan admitted"
        );
        for (cid, cmd) in [
            (
                "o-verdict".to_string(),
                Command::Offer(OfferCmd {
                    stage: "verdict".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t-verdict".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "verdict".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            let reply = engine
                .send(Job {
                    command_id: cid.clone(),
                    order: "900".into(),
                    command: cmd,
                })
                .unwrap();
            assert!(reply.is_none(), "step {cid} accepted: {reply:?}");
        }
        let blocked = engine
            .prove_and_done("900", "verdict")
            .unwrap()
            .expect("unsettled debt blocks verdict prove");
        assert!(blocked.contains("gate-debt"), "debt gate named: {blocked}");
        assert_eq!(engine.board("900")["verdict"].state.as_str(), "taken");
        let debt_id = engine.gate_debts[0].id.clone();
        engine.settle_gate_debts_referenced(&format!("verdict settled {debt_id}"));
        assert!(engine.gate_debts[0].settled, "referenced debt settled");
        assert!(
            engine.prove_and_done("900", "verdict").unwrap().is_none(),
            "settled verdict prove passes"
        );
        assert_eq!(engine.board("900")["verdict"].state.as_str(), "handed_in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn done_stage_refuses_unclassified_said() {
        let dir = tmpdir("done-said-gate");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let plan = Job {
            command_id: "p1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c1".into(),
                    kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                ..Default::default()
            }),
        };
        assert!(engine.send(plan).unwrap().is_none());
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(engine.send(offer).unwrap().is_none());
        let take = Job {
            command_id: "t1".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        assert!(engine.send(take).unwrap().is_none());
        let commit = Job {
            command_id: "cmt1".into(),
            order: "900".into(),
            command: Command::Commit(CommitCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                change: "chg-1".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(commit).unwrap().is_none(), "commit accepted");
        {
            let state = engine.order_state("900");
            state
                .stages
                .get_mut("s1")
                .unwrap()
                .said
                .push("deadbeef".into());
            state.version += 1;
        }
        let refused = engine
            .done_stage("900", "s1")
            .unwrap()
            .expect("done with unclassified said must refuse");
        assert!(refused.contains("還沒分類"), "said gate named: {refused}");
        assert_eq!(
            engine.board("900")["s1"].state.as_str(),
            "taken",
            "stage stays taken"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verdict_env_separation_gate() {
        let dir = tmpdir("verdict-env");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let example = |id: &str| crate::orderdef::ConditionDef {
            id: id.into(),
            kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
        };
        for (cid, stage_id, kind, extra) in [
            (
                "p-impl",
                "impl",
                "impl",
                vec![crate::orderdef::MatrixCell {
                    id: "mi".into(),
                    env: "local".into(),
                    scenario: "happy".into(),
                    expect: "pass".into(),
                    condition: Some("ci".into()),
                }],
            ),
            (
                "p-verdict",
                "verdict",
                "verdict",
                vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "ci".into(),
                    scenario: "replay".into(),
                    expect: "pass".into(),
                    condition: Some("cv".into()),
                }],
            ),
        ] {
            let mut cmd = PlanCmd {
                stage: stage_id.into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![example(if stage_id == "impl" { "ci" } else { "cv" })],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec![if stage_id == "impl" {
                        "ci".into()
                    } else {
                        "cv".into()
                    }],
                }],
                stage_kind: Some(kind.into()),
                min_execution: Some(0.0),
                matrix: extra,
                verify_envs: if stage_id == "verdict" {
                    vec![crate::orderdef::EnvDecl {
                        cwd_rel: "elsewhere".into(),
                        engine_dir_rel: "engine2".into(),
                        binary: "just".into(),
                    }]
                } else {
                    Vec::new()
                },
                touches_undeclared: true,
                research_refs: vec!["test://fixture".into()],
                ..Default::default()
            };
            if stage_id == "verdict" {
                cmd.conditions.push(crate::orderdef::ConditionDef {
                    id: "c-res".into(),
                    kind: crate::orderdef::ConditionKind::Manual {
                        why: "殘餘風險對照 m1 矩陣格".into(),
                    },
                });
                cmd.deliverables[0].conditions.push("c-res".into());
            }
            let job = Job {
                command_id: cid.into(),
                order: "900".into(),
                command: Command::Plan(cmd),
            };
            let reply = engine.send(job).unwrap();
            assert!(reply.is_none(), "plan {stage_id} admitted: {reply:?}");
        }
        let stamped = |cid: &str, fp: &str| crate::orderdef::Quality {
            passed: [cid.to_string()].into_iter().collect(),
            evidence: [(
                cid.to_string(),
                crate::orderdef::EvidenceStamp {
                    origin: "visible".into(),
                    capture: true,
                    env_fingerprint: fp.into(),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        assert!(
            engine
                .record_quality("900", "impl", stamped("ci", "aaaaaaaabbbbcccc"))
                .unwrap()
                .is_none(),
            "impl quality records"
        );
        let same_env = engine
            .record_quality("900", "verdict", stamped("cv", "aaaaaaaabbbbcccc"))
            .unwrap()
            .expect("same-env verdict stamp must refuse");
        assert!(
            same_env.contains("異環境"),
            "env separation named: {same_env}"
        );
        assert!(
            engine.board("900")["verdict"].quality.is_none(),
            "refused verdict quality not recorded"
        );
        assert!(
            engine
                .record_quality("900", "verdict", stamped("cv", "dddddddddddddddd"))
                .unwrap()
                .is_none(),
            "foreign fingerprint verdict stamp passes"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disposition_parked_reason_plan_auto_ordered_and_verdict_claimed_gate() {
        let dir = tmpdir("disposition");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        for (said, node) in [("aaaa0001", "n1"), ("bbbb0002", "n2")] {
            engine.intent.nodes.insert(
                node.into(),
                crate::intent::Node {
                    id: node.into(),
                    kind: crate::intent::Kind::Requirement,
                    state: "open".into(),
                    needs: Vec::new(),
                    said: vec![said.into()],
                    changed: String::new(),
                    history: Vec::new(),
                    disposition: None,
                    disposition_reason: None,
                    last_session: None,
                },
            );
            engine
                .intent
                .classified
                .insert(said.into(), vec![node.into()]);
        }
        let parked_no_reason = engine
            .apply_intent(crate::intent::Event::DispositionSet {
                at: String::new(),
                by: "plan".into(),
                node: "n1".into(),
                disposition: crate::intent::Disposition::Parked,
                reason: String::new(),
            })
            .unwrap()
            .expect("parked without reason must refuse");
        assert!(
            parked_no_reason.contains("parked"),
            "reason refusal named: {parked_no_reason}"
        );
        let parked = engine
            .apply_intent(crate::intent::Event::DispositionSet {
                at: String::new(),
                by: "plan".into(),
                node: "n1".into(),
                disposition: crate::intent::Disposition::Parked,
                reason: "範圍外，Q3 複查".into(),
            })
            .unwrap();
        assert!(parked.is_none(), "parked with reason accepted: {parked:?}");
        assert_eq!(
            engine.intent.nodes["n1"].disposition,
            Some(crate::intent::Disposition::Parked)
        );
        let verdict_plan = Job {
            command_id: "p-verdict".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "verdict".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                said: vec!["aaaa0001".into(), "bbbb0002".into()],
                conditions: vec![
                    crate::orderdef::ConditionDef {
                        id: "cv".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    },
                    crate::orderdef::ConditionDef {
                        id: "c-res".into(),
                        kind: crate::orderdef::ConditionKind::Manual {
                            why: "殘餘風險對照 m1 矩陣格".into(),
                        },
                    },
                ],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["cv".into(), "c-res".into()],
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "對帳".into(),
                    conditions: vec!["cv".into()],
                }],
                stage_kind: Some("verdict".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "ci".into(),
                    scenario: "replay".into(),
                    expect: "pass".into(),
                    condition: Some("cv".into()),
                }],
                verify_envs: vec![crate::orderdef::EnvDecl {
                    cwd_rel: "elsewhere".into(),
                    engine_dir_rel: "engine2".into(),
                    binary: "just".into(),
                }],
                waivers: vec![crate::orderdef::Waiver {
                    id: "w-env".into(),
                    scope: "env".into(),
                    reason: "同機驗收".into(),
                    signed_by: "accepter-1".into(),
                    at: "2026-12-14".into(),
                }],
                touches_undeclared: true,
                ..Default::default()
            }),
        };
        assert!(
            engine.send(verdict_plan).unwrap().is_none(),
            "verdict plan admitted"
        );
        assert_eq!(
            engine.intent.nodes["n1"].disposition,
            Some(crate::intent::Disposition::Ordered),
            "plan referencing said auto-marks ordered"
        );
        assert_eq!(
            engine.intent.nodes["n2"].disposition,
            Some(crate::intent::Disposition::Ordered),
            "second claimed node also auto-ordered"
        );
        // n2 的自動 ordered 撤銷回未處置（模擬 plan 前未標記者），verdict prove 必拒。
        engine.intent.nodes.get_mut("n2").unwrap().disposition = None;
        for (cid, cmd) in [
            (
                "o-verdict".to_string(),
                Command::Offer(OfferCmd {
                    stage: "verdict".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t-verdict".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "verdict".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            let reply = engine
                .send(Job {
                    command_id: cid.clone(),
                    order: "900".into(),
                    command: cmd,
                })
                .unwrap();
            assert!(reply.is_none(), "step {cid} accepted: {reply:?}");
        }
        let blocked = engine
            .prove_and_done("900", "verdict")
            .unwrap()
            .expect("unsettled claimed node blocks verdict prove");
        assert!(blocked.contains("claimed"), "claimed gate named: {blocked}");
        let parked2 = engine
            .apply_intent(crate::intent::Event::DispositionSet {
                at: String::new(),
                by: "plan".into(),
                node: "n2".into(),
                disposition: crate::intent::Disposition::Parked,
                reason: "era 封存節點".into(),
            })
            .unwrap();
        assert!(parked2.is_none(), "park n2: {parked2:?}");
        assert!(
            engine.prove_and_done("900", "verdict").unwrap().is_none(),
            "all claimed nodes disposed, verdict prove passes"
        );
        assert_eq!(engine.board("900")["verdict"].state.as_str(), "handed_in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn priority_inheritance_ready_order_and_aging() {
        let dir = tmpdir("priority-inherit");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let plan_job =
            |cid: &str,
             order: &str,
             stage: &str,
             priority: Option<crate::orderdef::PriorityClass>| Job {
                command_id: cid.into(),
                order: order.into(),
                command: Command::Plan(PlanCmd {
                    stage: stage.into(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "done".into(),
                    conditions: vec![crate::orderdef::ConditionDef {
                        id: "c1".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    }],
                    deliverables: vec![crate::orderdef::Deliverable {
                        path: "src/lib.rs".into(),
                        conditions: vec!["c1".into()],
                    }],
                    priority,
                    ..Default::default()
                }),
            };
        for job in [
            plan_job("p1", "900", "s1", Some(crate::orderdef::PriorityClass::P0)),
            plan_job("p2", "900", "s2", None),
            plan_job("p3", "900", "s3", Some(crate::orderdef::PriorityClass::P2)),
            plan_job("p4", "901", "s1", None),
        ] {
            let reply = engine.send(job).unwrap();
            assert!(reply.is_none(), "plan admitted: {reply:?}");
        }
        assert_eq!(
            engine.board("900")["s1"].priority,
            crate::orderdef::PriorityClass::P0
        );
        assert_eq!(
            engine.board("900")["s2"].priority,
            crate::orderdef::PriorityClass::P0,
            "stage inherits order declaration"
        );
        assert_eq!(
            engine.board("900")["s3"].priority,
            crate::orderdef::PriorityClass::P2
        );
        assert_eq!(
            engine.board("901")["s1"].priority,
            crate::orderdef::PriorityClass::P1,
            "undeclared order defaults P1"
        );
        assert_eq!(
            engine.ready_lines(""),
            vec![
                "900:s1 ready".to_string(),
                "900:s2 ready".to_string(),
                "900:s3 ready".to_string(),
                "901:s1 ready".to_string()
            ],
            "ready order = (P0 seat, score desc, ready_since_seq, order, stage); equal scores fall to ready_since"
        );
        // 老化：P2 段等待一窗後有效類升至 P1（上限，不產生新 P0）。
        let s3_since = engine.board("900")["s3"].ready_since_seq;
        assert!(s3_since > 0);
        assert_eq!(
            crate::orderdef::effective_priority(
                crate::orderdef::PriorityClass::P2,
                s3_since,
                s3_since + crate::orderdef::AGE_WINDOW_SEQ
            ),
            crate::orderdef::PriorityClass::P1
        );
        assert_eq!(
            crate::orderdef::effective_priority(
                crate::orderdef::PriorityClass::P2,
                s3_since,
                s3_since + 3 * crate::orderdef::AGE_WINDOW_SEQ
            ),
            crate::orderdef::PriorityClass::P1,
            "aging never creates P0"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn priority_boost_gates_and_happy_path() {
        let dir = tmpdir("priority-boost");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        engine.intent.nodes.insert(
            "n1".into(),
            crate::intent::Node {
                id: "n1".into(),
                kind: crate::intent::Kind::Requirement,
                state: "open".into(),
                needs: Vec::new(),
                said: vec!["aaaa0001".into()],
                changed: String::new(),
                history: Vec::new(),
                disposition: None,
                disposition_reason: None,
                last_session: None,
            },
        );
        engine
            .intent
            .classified
            .insert("aaaa0001".into(), vec!["n1".into()]);
        let plan = Job {
            command_id: "p1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c1".into(),
                    kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["c1".into()],
                }],
                priority: Some(crate::orderdef::PriorityClass::P2),
                ..Default::default()
            }),
        };
        assert!(engine.send(plan).unwrap().is_none());
        let boost = |engine: &mut Engine,
                     cid: &str,
                     to: crate::orderdef::PriorityClass,
                     said: Vec<String>,
                     reason: &str| {
            engine
                .send(Job {
                    command_id: cid.into(),
                    order: "900".into(),
                    command: Command::PriorityBoost(PriorityBoostCmd {
                        stage: "s1".into(),
                        to_class: to,
                        said,
                        reason: reason.into(),
                        expiry_seq: 0,
                        session: String::new(),
                        pubkey: String::new(),
                    }),
                })
                .unwrap()
        };
        let no_said = boost(
            &mut engine,
            "b1",
            crate::orderdef::PriorityClass::P1,
            vec![],
            "理由",
        )
        .expect("no-said boost refuses");
        assert!(no_said.contains("缺少 said"), "no-said refused: {no_said}");
        let unclassified = boost(
            &mut engine,
            "b2",
            crate::orderdef::PriorityClass::P1,
            vec!["deadbeef".into()],
            "理由",
        )
        .expect("unclassified boost refuses");
        assert!(
            unclassified.contains("還沒分類"),
            "unclassified named: {unclassified}"
        );
        let no_reason = boost(
            &mut engine,
            "b3",
            crate::orderdef::PriorityClass::P1,
            vec!["aaaa0001".into()],
            "",
        )
        .expect("reasonless boost refuses");
        assert!(
            no_reason.contains("缺少升級理由"),
            "reason named: {no_reason}"
        );
        assert!(
            boost(
                &mut engine,
                "b4",
                crate::orderdef::PriorityClass::P1,
                vec!["aaaa0001".into()],
                "加急"
            )
            .is_none(),
            "legal boost P2->P1 passes"
        );
        assert_eq!(
            engine.board("900")["s1"].priority,
            crate::orderdef::PriorityClass::P1
        );
        let downgrade = boost(
            &mut engine,
            "b5",
            crate::orderdef::PriorityClass::P2,
            vec!["aaaa0001".into()],
            "降級",
        )
        .expect("downgrade refuses");
        assert!(downgrade.contains("未高於"), "downgrade named: {downgrade}");
        assert!(
            boost(
                &mut engine,
                "b6",
                crate::orderdef::PriorityClass::P0,
                vec!["aaaa0001".into()],
                "事故加急"
            )
            .is_none(),
            "legal boost P1->P0 passes"
        );
        assert_eq!(
            engine.board("900")["s1"].priority,
            crate::orderdef::PriorityClass::P0
        );
        for (cid, cmd) in [
            (
                "o1".to_string(),
                Command::Offer(OfferCmd {
                    stage: "s1".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t1".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "s1".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            assert!(
                engine
                    .send(Job {
                        command_id: cid,
                        order: "900".into(),
                        command: cmd
                    })
                    .unwrap()
                    .is_none()
            );
        }
        let preempt = boost(
            &mut engine,
            "b7",
            crate::orderdef::PriorityClass::P0,
            vec!["aaaa0001".into()],
            "插隊",
        )
        .expect("taken boost refuses");
        assert!(preempt.contains("不搶佔"), "no-preempt named: {preempt}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p0_quota_pending_and_promotion_on_archive() {
        let dir = tmpdir("p0-quota");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        engine.intent.nodes.insert(
            "n1".into(),
            crate::intent::Node {
                id: "n1".into(),
                kind: crate::intent::Kind::Requirement,
                state: "open".into(),
                needs: Vec::new(),
                said: vec!["aaaa0001".into()],
                changed: String::new(),
                history: Vec::new(),
                disposition: None,
                disposition_reason: None,
                last_session: None,
            },
        );
        engine
            .intent
            .classified
            .insert("aaaa0001".into(), vec!["n1".into()]);
        for (cid, stage) in [("p1", "s1"), ("p2", "s2"), ("p3", "s3")] {
            let plan = Job {
                command_id: cid.into(),
                order: "900".into(),
                command: Command::Plan(PlanCmd {
                    stage: stage.into(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "done".into(),
                    conditions: vec![crate::orderdef::ConditionDef {
                        id: "c1".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    }],
                    deliverables: vec![crate::orderdef::Deliverable {
                        path: "src/lib.rs".into(),
                        conditions: vec!["c1".into()],
                    }],
                    priority: Some(crate::orderdef::PriorityClass::P1),
                    ..Default::default()
                }),
            };
            assert!(engine.send(plan).unwrap().is_none());
        }
        for (cid, stage) in [("b1", "s1"), ("b2", "s2"), ("b3", "s3")] {
            let boost = Job {
                command_id: cid.into(),
                order: "900".into(),
                command: Command::PriorityBoost(PriorityBoostCmd {
                    stage: stage.into(),
                    to_class: crate::orderdef::PriorityClass::P0,
                    said: vec!["aaaa0001".into()],
                    reason: "加急".into(),
                    expiry_seq: 0,
                    session: String::new(),
                    pubkey: String::new(),
                }),
            };
            assert!(
                engine.send(boost).unwrap().is_none(),
                "boost {stage} accepted (pending allowed)"
            );
        }
        assert_eq!(
            engine.board("900")["s1"].priority,
            crate::orderdef::PriorityClass::P0
        );
        assert_eq!(
            engine.board("900")["s2"].priority,
            crate::orderdef::PriorityClass::P0
        );
        assert_eq!(
            engine.board("900")["s3"].priority,
            crate::orderdef::PriorityClass::P1,
            "third P0 held at P1"
        );
        assert!(
            engine.board("900")["s3"].p0_pending,
            "third P0 queued pending"
        );
        let ready = engine.ready_lines("");
        assert_eq!(ready.iter().filter(|l| l.starts_with("900:")).count(), 3);
        assert!(
            ready[2].starts_with("900:s3"),
            "pending P0 sorts after active P0s: {ready:?}"
        );
        // archive s1 -> quota frees -> s3 promoted.
        for (cid, cmd) in [
            (
                "o1".to_string(),
                Command::Offer(OfferCmd {
                    stage: "s1".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t1".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "s1".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
            (
                "cm1".to_string(),
                Command::Commit(CommitCmd {
                    stage: "s1".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    change: "chg-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                }),
            ),
        ] {
            let reply = engine
                .send(Job {
                    command_id: cid.clone(),
                    order: "900".into(),
                    command: cmd,
                })
                .unwrap();
            assert!(reply.is_none(), "step {cid}: {reply:?}");
        }
        assert!(
            engine.done_stage("900", "s1").unwrap().is_none(),
            "handin s1"
        );
        assert!(
            engine.settle_as("900", "s1", "judge-1").unwrap().is_none(),
            "settle s1 to archived"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "archived");
        assert_eq!(
            engine.board("900")["s3"].priority,
            crate::orderdef::PriorityClass::P0,
            "pending promoted after archive frees quota"
        );
        assert!(!engine.board("900")["s3"].p0_pending);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn actor_drain_reorders_by_priority_and_counts_throughput() {
        let dir = tmpdir("actor-drain");
        let mut handle = EngineHandle::open_no_sync(&dir, 1_000_000_000).unwrap();
        let plan_job =
            |cid: &str,
             order: &str,
             stage: &str,
             priority: Option<crate::orderdef::PriorityClass>| Job {
                command_id: cid.into(),
                order: order.into(),
                command: Command::Plan(PlanCmd {
                    stage: stage.into(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "done".into(),
                    conditions: vec![crate::orderdef::ConditionDef {
                        id: "c1".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    }],
                    deliverables: vec![crate::orderdef::Deliverable {
                        path: "src/lib.rs".into(),
                        conditions: vec!["c1".into()],
                    }],
                    priority,
                    ..Default::default()
                }),
            };
        let busy: Vec<Job> = (0..200)
            .map(|i| plan_job(&format!("pb{i}"), "900", &format!("b{i:03}"), None))
            .collect();
        let (slow_tx, slow_rx) = std::sync::mpsc::channel();
        let (fast_tx, fast_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let handle_ref = &handle;
            let batch_thread = scope.spawn(move || handle_ref.send_batch(busy));
            std::thread::sleep(std::time::Duration::from_millis(5));
            handle
                .sender
                .try_send(Envelope::Job(
                    plan_job(
                        "slow",
                        "903",
                        "slow",
                        Some(crate::orderdef::PriorityClass::P2),
                    ),
                    slow_tx,
                ))
                .expect("slow queued");
            handle
                .sender
                .try_send(Envelope::Job(
                    plan_job(
                        "fast",
                        "904",
                        "fast",
                        Some(crate::orderdef::PriorityClass::P0),
                    ),
                    fast_tx,
                ))
                .expect("fast queued");
            let slow_reply = slow_rx.recv().expect("slow reply");
            let fast_reply = fast_rx.recv().expect("fast reply");
            assert!(slow_reply.is_ok(), "slow plan accepted: {slow_reply:?}");
            assert!(fast_reply.is_ok(), "fast plan accepted: {fast_reply:?}");
            let batch_results = batch_thread.join().expect("batch thread");
            assert!(
                batch_results.iter().all(|r| r.is_ok()),
                "200-plan batch all accepted"
            );
        });
        let fast_seq = handle.board("904").expect("board readable")["fast"].ready_since_seq;
        let slow_seq = handle.board("903").expect("board readable")["slow"].ready_since_seq;
        assert!(
            fast_seq < slow_seq,
            "P0 drained before earlier-arrived P2 (fast seq {fast_seq} < slow seq {slow_seq})"
        );
        let stats = handle.stats().expect("stats readable");
        assert_eq!(stats.0, 202, "seq counts every plan exactly once");
        assert!(
            stats.3.contains("jobs_done=202"),
            "throughput counter visible: {}",
            stats.3
        );
        assert!(
            stats.3.contains("drain_n="),
            "drain params visible: {}",
            stats.3
        );
        let _ = handle.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lane_conflict_registered_at_second_take() {
        let dir = tmpdir("lane-conflict");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let plan_take =
            |engine: &mut Engine, cid: &str, order: &str, stage: &str, touches: Vec<String>| {
                let plan = Job {
                    command_id: format!("p-{cid}"),
                    order: order.into(),
                    command: Command::Plan(PlanCmd {
                        stage: stage.into(),
                        line: "feature".into(),
                        run: "true".into(),
                        outcome: "done".into(),
                        conditions: vec![crate::orderdef::ConditionDef {
                            id: "c1".into(),
                            kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                        }],
                        deliverables: vec![crate::orderdef::Deliverable {
                            path: "src/lib.rs".into(),
                            conditions: vec!["c1".into()],
                        }],
                        touches,
                        ..Default::default()
                    }),
                };
                assert!(engine.send(plan).unwrap().is_none());
                for (suffix, cmd) in [
                    (
                        "o",
                        Command::Offer(OfferCmd {
                            stage: stage.into(),
                            session: "sess-1".into(),
                            pubkey: String::new(),
                            sig: String::new(),
                            intent: None,
                        }),
                    ),
                    (
                        "t",
                        Command::Take(TakeCmd {
                            role: String::new(),
                            stage: stage.into(),
                            session: "sess-1".into(),
                            attempt: 1,
                            pubkey: String::new(),
                            sig: String::new(),
                            workspace: None,
                        }),
                    ),
                ] {
                    let reply = engine
                        .send(Job {
                            command_id: format!("{cid}-{suffix}"),
                            order: order.into(),
                            command: cmd,
                        })
                        .unwrap();
                    assert!(reply.is_none(), "{cid}-{suffix}: {reply:?}");
                }
            };
        plan_take(&mut engine, "a", "900", "s1", vec!["src/a/".into()]);
        plan_take(&mut engine, "b", "901", "s1", vec!["src/b/".into()]);
        plan_take(&mut engine, "c", "902", "s1", vec!["docs/c/".into()]);
        assert_eq!(engine.board("900")["s1"].lane_id, "src");
        assert!(
            !engine.board("900")["s1"].lane_conflict,
            "first taker has no conflict yet"
        );
        assert_eq!(engine.board("901")["s1"].lane_id, "src");
        assert!(
            engine.board("901")["s1"].lane_conflict,
            "second intersecting taker registers conflict"
        );
        assert_eq!(engine.board("902")["s1"].lane_id, "docs");
        assert!(
            !engine.board("902")["s1"].lane_conflict,
            "independent lane has no conflict"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_readonly_segment_dir_without_lock_or_secret() {
        let dir = tmpdir("readonly-seg");
        let journal = include_str!("../tests/fixtures/dec13-v2-journal.log");
        let mut log = crate::mmaplog::MmapLog::open(&dir).unwrap();
        for line in journal.lines() {
            log.append(line.as_bytes()).unwrap();
        }
        log.sync_key().unwrap();
        // writer log still alive holding the segment flock; readonly open must not need it
        let mut engine = Engine::open_readonly(&dir).expect("readonly open over locked segments");
        assert_eq!(engine.board("141")["tech"].state.as_str(), "ready");
        assert!(
            !dir.join("secret").exists(),
            "readonly open creates no secret"
        );
        assert!(
            !dir.join("secret.lock").exists(),
            "readonly open takes no secret lock file"
        );
        drop(engine);
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quality_epoch_grandfathering_skips_prove_gates_for_frozen_stages() {
        let dir = tmpdir("quality-epoch");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let plan = Job {
            command_id: "p-verdict".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "verdict".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                conditions: vec![
                    crate::orderdef::ConditionDef {
                        id: "cv".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    },
                    crate::orderdef::ConditionDef {
                        id: "c-res".into(),
                        kind: crate::orderdef::ConditionKind::Manual {
                            why: "殘餘風險對照 m1 矩陣格".into(),
                        },
                    },
                ],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["cv".into(), "c-res".into()],
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "對帳".into(),
                    conditions: vec!["cv".into()],
                }],
                stage_kind: Some("verdict".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "ci".into(),
                    scenario: "replay".into(),
                    expect: "pass".into(),
                    condition: Some("cv".into()),
                }],
                verify_envs: vec![crate::orderdef::EnvDecl {
                    cwd_rel: "elsewhere".into(),
                    engine_dir_rel: "engine2".into(),
                    binary: "just".into(),
                }],
                touches_undeclared: true,
                ..Default::default()
            }),
        };
        assert!(
            engine.send(plan).unwrap().is_none(),
            "new verdict plan admitted"
        );
        assert_eq!(
            engine.board("900")["verdict"].quality_epoch,
            1,
            "live plan stamped with current quality epoch"
        );
        // 引進前凍結形狀：清掉 matrix/verify_envs 且 epoch 回 0（模擬舊 journal 重放）。
        {
            let state = engine.order_state("900");
            let task = state.stages.get_mut("verdict").unwrap();
            task.matrix.clear();
            task.verify_envs.clear();
            task.quality_epoch = 0;
            state.version += 1;
        }
        assert!(
            engine.stats().3.contains("quality-exempt=1"),
            "exempt count visible in stats: {}",
            engine.stats().3
        );
        for (cid, cmd) in [
            (
                "o-v".to_string(),
                Command::Offer(OfferCmd {
                    stage: "verdict".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t-v".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "verdict".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            assert!(
                engine
                    .send(Job {
                        command_id: cid.clone(),
                        order: "900".into(),
                        command: cmd
                    })
                    .unwrap()
                    .is_none(),
                "{cid}"
            );
        }
        assert!(
            engine.prove_and_done("900", "verdict").unwrap().is_none(),
            "grandfathered stage proves through legacy path"
        );
        assert_eq!(engine.board("900")["verdict"].state.as_str(), "handed_in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contract_first_take_gate_refuses_kernel_stage_without_formal_contract() {
        fn plan_take(
            engine: &mut Engine,
            order: &str,
            deliverables: Vec<&str>,
            waivers: Vec<crate::orderdef::Waiver>,
            epoch0: bool,
        ) -> Option<String> {
            let plan = Job {
                command_id: format!("p-{order}"),
                order: order.into(),
                command: Command::Plan(PlanCmd {
                    stage: "impl".into(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "deliver".into(),
                    conditions: vec![crate::orderdef::ConditionDef {
                        id: "cv".into(),
                        kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                    }],
                    deliverables: deliverables
                        .iter()
                        .map(|p| crate::orderdef::Deliverable {
                            path: p.to_string(),
                            conditions: vec!["cv".into()],
                        })
                        .collect(),
                    change_defs: vec![crate::orderdef::ChangeDef {
                        title: "落碼".into(),
                        conditions: vec!["cv".into()],
                    }],
                    stage_kind: Some("impl".into()),
                    matrix: vec![crate::orderdef::MatrixCell {
                        id: "m1".into(),
                        env: "local".into(),
                        scenario: "take gate".into(),
                        expect: "pass".into(),
                        condition: Some("cv".into()),
                    }],
                    waivers,
                    touches: deliverables.iter().map(|p| p.to_string()).collect(),
                    research_refs: vec!["test://fixture".into()],
                    ..Default::default()
                }),
            };
            if let Some(r) = engine.send(plan).unwrap() {
                return Some(r);
            }
            if epoch0 {
                let state = engine.order_state(order);
                let task = state.stages.get_mut("impl").unwrap();
                task.quality_epoch = 0;
                task.deliverables.retain(|d| !d.path.starts_with("formal/"));
                state.version += 1;
            }
            let offer = Job {
                command_id: format!("o-{order}"),
                order: order.into(),
                command: Command::Offer(OfferCmd {
                    stage: "impl".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            };
            assert!(engine.send(offer).unwrap().is_none(), "offer {order}");
            let take = Job {
                command_id: format!("t-{order}"),
                order: order.into(),
                command: Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "impl".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            };
            engine.send(take).unwrap()
        }
        let dir = tmpdir("contract-first");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let refused = plan_take(
            &mut engine,
            "901",
            vec!["src/engine/store.rs"],
            vec![],
            false,
        )
        .expect("kernel stage without formal contract must be refused");
        assert!(
            refused.contains("contract-first"),
            "refusal names contract-first: {refused}"
        );
        assert!(
            plan_take(
                &mut engine,
                "902",
                vec!["src/engine/store.rs", "formal/dispatch.qnt"],
                vec![],
                false
            )
            .is_none(),
            "formal deliverable admits take"
        );
        let waiver = crate::orderdef::Waiver {
            id: "w1".into(),
            scope: "contract".into(),
            reason: "test waiver".into(),
            signed_by: "acceptor-1".into(),
            at: "2026-12-15".into(),
        };
        assert!(
            plan_take(
                &mut engine,
                "903",
                vec!["src/engine/store.rs"],
                vec![waiver],
                false
            )
            .is_none(),
            "contract waiver admits take"
        );
        assert!(
            plan_take(
                &mut engine,
                "904",
                vec!["src/engine/store.rs", "formal/dispatch.qnt"],
                vec![],
                true
            )
            .is_none(),
            "epoch0 grandfather admits take"
        );
        assert!(
            plan_take(
                &mut engine,
                "905",
                vec!["src/engine/store.rs", "formal/dispatch.qnt"],
                vec![],
                false
            )
            .is_none(),
            "formal deliverable admits take"
        );
        {
            let state = engine.order_state("905");
            let task = state.stages.get_mut("impl").unwrap();
            task.deliverables.retain(|d| !d.path.starts_with("formal/"));
            task.state = crate::transitions::TaskState::Ready;
            task.owner = String::new();
            state.version += 1;
        }
        let take905 = Job {
            command_id: "t-905b".into(),
            order: "905".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "impl".into(),
                session: "sess-1".into(),
                attempt: 2,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        let refused905 = engine
            .send(take905)
            .unwrap()
            .expect("take gate must refuse when formal deliverable removed post-plan");
        assert!(
            refused905.contains("contract-first"),
            "take refusal names contract-first: {refused905}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verdict_executor_must_not_be_impl_author_and_archive_requires_feedback() {
        let dir = tmpdir("verdict-judge");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "x\n").unwrap();
        let mut engine =
            Engine::open_no_sync(&dir.join(".work-system-rust"), 1_000_000_000).unwrap();
        let ex = || crate::orderdef::ConditionDef {
            id: "cv".into(),
            kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
        };
        let plan_impl = Job {
            command_id: "p-impl".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "impl".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                conditions: vec![ex()],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["cv".into()],
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "落碼".into(),
                    conditions: vec!["cv".into()],
                }],
                stage_kind: Some("impl".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "s".into(),
                    expect: "e".into(),
                    condition: Some("cv".into()),
                }],
                touches: vec!["src/lib.rs".into()],
                research_refs: vec!["test://fixture".into()],
                ..Default::default()
            }),
        };
        assert!(
            engine.send(plan_impl).unwrap().is_none(),
            "impl plan admitted"
        );
        for (cid, cmd) in [
            (
                "o-impl".to_string(),
                Command::Offer(OfferCmd {
                    stage: "impl".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t-impl".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "impl".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            assert!(
                engine
                    .send(Job {
                        command_id: cid.clone(),
                        order: "900".into(),
                        command: cmd
                    })
                    .unwrap()
                    .is_none(),
                "{cid}"
            );
        }
        assert!(
            engine.prove_and_done("900", "impl").unwrap().is_none(),
            "impl proves"
        );
        assert!(
            engine.settle_as("900", "impl", "sess-2").unwrap().is_none(),
            "impl settles"
        );

        let plan_verdict = Job {
            command_id: "p-verdict2".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "verdict".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "verify".into(),
                needs: vec!["impl".into()],
                conditions: vec![
                    ex(),
                    crate::orderdef::ConditionDef {
                        id: "c-res".into(),
                        kind: crate::orderdef::ConditionKind::Manual {
                            why: "殘餘風險對照 m1 矩陣格".into(),
                        },
                    },
                ],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["cv".into(), "c-res".into()],
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "對帳".into(),
                    conditions: vec!["cv".into()],
                }],
                stage_kind: Some("verdict".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "replay".into(),
                    expect: "pass".into(),
                    condition: Some("cv".into()),
                }],
                verify_envs: vec![crate::orderdef::EnvDecl {
                    cwd_rel: "elsewhere".into(),
                    engine_dir_rel: "engine2".into(),
                    binary: "just".into(),
                }],
                waivers: vec![crate::orderdef::Waiver {
                    id: "w-env".into(),
                    scope: "env".into(),
                    reason: "test env waiver".into(),
                    signed_by: "sess-2".into(),
                    at: String::new(),
                }],
                propositions: vec![crate::orderdef::PropositionDecl {
                    condition: "cv".into(),
                    domain: vec!["m1".into()],
                    falsifiers: vec!["replay diverges".into()],
                    residual_risk: "env waiver residual".into(),
                }],
                touches: vec!["src/lib.rs".into()],
                ..Default::default()
            }),
        };
        assert!(
            engine.send(plan_verdict).unwrap().is_none(),
            "verdict plan admitted"
        );
        let offer_v = Job {
            command_id: "o-v2".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "verdict".into(),
                session: "sess-2".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        let offer_reply = engine.send(offer_v).unwrap();
        assert!(offer_reply.is_none(), "verdict offer: {offer_reply:?}");
        let take_same = Job {
            command_id: "t-v-same".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "verdict".into(),
                session: "sess-1".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        let refused = engine
            .send(take_same)
            .unwrap()
            .expect("impl author must be refused at verdict take");
        assert!(
            refused.contains("impl 作者"),
            "judge independence named: {refused}"
        );
        let judge_seed = engine
            .session_seed("sess-2")
            .expect("derived seed for sess-2");
        let mut take_other_cmd = Command::Take(TakeCmd {
            role: String::new(),
            stage: "verdict".into(),
            session: "sess-2".into(),
            attempt: 1,
            pubkey: String::new(),
            sig: String::new(),
            workspace: None,
        });
        apply_command_signature(&judge_seed, "t-v-other", "900", &mut take_other_cmd);
        let take_other = Job {
            command_id: "t-v-other".into(),
            order: "900".into(),
            command: take_other_cmd,
        };
        let take_other_reply = engine.send(take_other).unwrap();
        assert!(
            take_other_reply.is_none(),
            "independent judge takes verdict: {take_other_reply:?}"
        );
        let verdict_reply = engine.prove_and_done("900", "verdict").unwrap();
        assert!(verdict_reply.is_none(), "verdict proves: {verdict_reply:?}");

        let refused = engine
            .settle_as("900", "verdict", "sess-1")
            .unwrap()
            .expect("archive without feedback declaration must be refused");
        assert!(
            refused.contains("回饋宣告"),
            "archive feedback named: {refused}"
        );
        {
            let state = engine.order_state("900");
            let task = state.stages.get_mut("verdict").unwrap();
            task.feedback_refs = vec!["none:no derived gaps".into()];
            state.version += 1;
        }
        let archive2_reply = engine.settle_as("900", "verdict", "sess-1").unwrap();
        assert!(
            archive2_reply.is_none(),
            "archive with feedback declaration passes: {archive2_reply:?}"
        );
        assert!(engine.board("900")["verdict"].state.is_settled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contract_prove_refuses_actual_kernel_touch_without_formal() {
        let ws = tmpdir("contract-prove");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(ws.join("src/lib.rs"), "x\n").unwrap();
        let edir = ws.join(".work-system-rust");
        let mut engine = Engine::open_no_sync(&edir, 1_000_000_000).unwrap();
        let plan = Job {
            command_id: "p-impl".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "impl".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "cv".into(),
                    kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                deliverables: vec![
                    crate::orderdef::Deliverable {
                        path: "src/lib.rs".into(),
                        conditions: vec!["cv".into()],
                    },
                    crate::orderdef::Deliverable {
                        path: "src/engine/store.rs".into(),
                        conditions: vec!["cv".into()],
                    },
                    crate::orderdef::Deliverable {
                        path: "formal/dispatch.qnt".into(),
                        conditions: vec!["cv".into()],
                    },
                ],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "落碼".into(),
                    conditions: vec!["cv".into()],
                }],
                stage_kind: Some("impl".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "s".into(),
                    expect: "e".into(),
                    condition: Some("cv".into()),
                }],
                touches: vec![
                    "src/lib.rs".into(),
                    "src/engine/store.rs".into(),
                    "formal/dispatch.qnt".into(),
                ],
                research_refs: vec!["test://fixture".into()],
                ..Default::default()
            }),
        };
        assert!(engine.send(plan).unwrap().is_none(), "plan admitted");
        for (cid, cmd) in [
            (
                "o-1".to_string(),
                Command::Offer(OfferCmd {
                    stage: "impl".into(),
                    session: "sess-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                "t-1".to_string(),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "impl".into(),
                    session: "sess-1".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            assert!(
                engine
                    .send(Job {
                        command_id: cid.clone(),
                        order: "900".into(),
                        command: cmd
                    })
                    .unwrap()
                    .is_none(),
                "{cid}"
            );
        }
        {
            let state = engine.order_state("900");
            let task = state.stages.get_mut("impl").unwrap();
            task.deliverables.retain(|d| !d.path.starts_with("formal/"));
            state.version += 1;
        }
        std::fs::create_dir_all(ws.join("src/engine")).unwrap();
        std::fs::write(ws.join("src/engine/store.rs"), "changed\n").unwrap();
        let refused = engine
            .prove_and_done("900", "impl")
            .unwrap()
            .expect("actual kernel touch without formal contract must refuse at prove");
        assert!(
            refused.contains("contract-first"),
            "contract prove refusal named: {refused}"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    fn ratchet_engine_memory(tag: &str) -> Engine {
        let dir = tmpdir(tag);
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let job = Job {
            command_id: "plan-s1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c-n".into(),
                    kind: crate::orderdef::ConditionKind::Measure {
                        metric: "n".into(),
                        run: "true".into(),
                        direction: crate::orderdef::Direction::LowerBetter,
                        bound: 0,
                    },
                }],
                ..Default::default()
            }),
        };
        assert!(engine.send(job).unwrap().is_none());
        engine
    }

    #[test]
    fn ratchet_record_blocks_lost_pass_and_metric_regression_at_generation_three() {
        let mut engine = ratchet_engine_memory("ratchet-rec3");
        assert!(
            engine
                .record_quality("900", "s1", ratchet_quality(&["a"], 10))
                .unwrap()
                .is_none(),
            "generation 1 records"
        );
        assert!(
            engine
                .record_quality("900", "s1", ratchet_quality(&["a", "b"], 5))
                .unwrap()
                .is_none(),
            "generation 2 adds a pass and improves"
        );
        let refusal = engine
            .record_quality("900", "s1", ratchet_quality(&["a"], 7))
            .unwrap()
            .expect("generation 3 loses pass b and regresses n=5 to 7");
        assert!(
            refusal.contains("通過的條件 b 不見了"),
            "lost pass named: {refusal}"
        );
        assert!(
            refusal.contains("指標 n 從 5 變成 7"),
            "metric regression against historical best named: {refusal}"
        );
        assert!(
            engine
                .record_quality("900", "s1", ratchet_quality(&["a", "b"], 5))
                .unwrap()
                .is_none(),
            "equal to historical best passes"
        );
        assert!(
            engine
                .record_quality("900", "s1", ratchet_quality(&["a", "b", "c"], 3))
                .unwrap()
                .is_none(),
            "new pass and improvement passes"
        );
    }

    #[test]
    fn ratchet_accept_rechecks_cumulative_best() {
        let mut engine = ratchet_engine_memory("ratchet-accept");
        assert!(
            engine
                .record_quality("900", "s1", ratchet_quality(&["a"], 10))
                .unwrap()
                .is_none()
        );
        assert!(
            engine
                .record_quality("900", "s1", ratchet_quality(&["a", "b"], 5))
                .unwrap()
                .is_none()
        );
        {
            let state = engine.order_state("900");
            let task = state.stages.get_mut("s1").expect("stage exists");
            let mut forged = ratchet_quality(&["a"], 7);
            forged.sig = String::new();
            task.quality = Some(forged);
        }
        let seed = [7u8; 32];
        let pubkey = hex_encode(
            &ed25519_dalek::SigningKey::from_bytes(&seed)
                .verifying_key()
                .to_bytes(),
        );
        engine.register_session_signer("accepter", seed);
        engine.sessions.insert("accepter".into(), pubkey.clone());
        let mut command = Command::Accept(AcceptCmd {
            stage: "s1".into(),
            session: "accepter".into(),
            pubkey,
            sig: String::new(),
            sealed: Vec::new(),
        });
        engine.sign_with_session_seed("accepter", "acc1", "900", &mut command);
        let reply = engine
            .send(Job {
                command_id: "acc1".into(),
                order: "900".into(),
                command,
            })
            .expect("accept job runs");
        let refusal = reply.expect("accept must refuse regressed current quality");
        assert!(
            refusal.contains("品質棘輪不通過"),
            "accept ratchet gate named: {refusal}"
        );
    }

    #[test]
    fn ratchet_baseline_survives_checkpoint_reopen() {
        let dir = tmpdir("ratchet-reopen");
        {
            let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
            let job = Job {
                command_id: "plan-s1".into(),
                order: "900".into(),
                command: Command::Plan(PlanCmd {
                    stage: "s1".into(),
                    line: "feature".into(),
                    run: "true".into(),
                    outcome: "done".into(),
                    conditions: vec![crate::orderdef::ConditionDef {
                        id: "c-n".into(),
                        kind: crate::orderdef::ConditionKind::Measure {
                            metric: "n".into(),
                            run: "true".into(),
                            direction: crate::orderdef::Direction::LowerBetter,
                            bound: 0,
                        },
                    }],
                    ..Default::default()
                }),
            };
            assert!(engine.send(job).unwrap().is_none());
            assert!(
                engine
                    .record_quality("900", "s1", ratchet_quality(&["a"], 10))
                    .unwrap()
                    .is_none()
            );
            assert!(
                engine
                    .record_quality("900", "s1", ratchet_quality(&["a", "b"], 5))
                    .unwrap()
                    .is_none()
            );
            let pending = std::mem::take(&mut engine.pending);
            if !pending.is_empty() {
                let payload = format!("{}\n", pending.join("\n"));
                engine.journal.as_mut().unwrap().append(&payload).unwrap();
            }
            engine.checkpoint().unwrap();
        }
        let mut reopened = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
        let refusal = reopened
            .record_quality("900", "s1", ratchet_quality(&["a"], 7))
            .unwrap()
            .expect("reopened engine must still refuse regression against historical best");
        assert!(
            refusal.contains("指標 n 從 5 變成 7"),
            "regression named after reopen: {refusal}"
        );
        assert!(
            reopened
                .record_quality("900", "s1", ratchet_quality(&["a", "b"], 5))
                .unwrap()
                .is_none(),
            "equal passes after reopen"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn purify_setup(tag: &str, engine_name: &str) -> (Engine, PathBuf, PathBuf) {
        purify_setup_inner(tag, engine_name, false)
    }

    fn purify_setup_inner(
        tag: &str,
        engine_name: &str,
        explicit_root: bool,
    ) -> (Engine, PathBuf, PathBuf) {
        let ws = tmpdir(tag);
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(ws.join("src/a.rs"), "one\n").unwrap();
        let edir = ws.join(engine_name);
        let mut engine = if explicit_root {
            Engine::open_with_workspace(&edir, 1_000_000_000, ws.clone()).unwrap()
        } else {
            Engine::open_no_sync(&edir, 1_000_000_000).unwrap()
        };
        let plan = Job {
            command_id: "plan-s1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                touches: vec!["src/".into()],
                ..Default::default()
            }),
        };
        assert!(engine.send(plan).unwrap().is_none(), "plan accepted");
        (engine, ws, edir)
    }

    fn purify_offer_take(engine: &mut Engine, attempt: u32, tag: &str) {
        let offer = Job {
            command_id: format!("o{tag}"),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job {
            command_id: format!("t{tag}"),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        assert!(engine.send(take).unwrap().is_none(), "take accepted");
    }

    #[test]
    fn purify_missing_baseline_refuses_when_fence_declared() {
        let (mut engine, ws, _) = purify_setup("purify-missing", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        engine.baselines.remove(&("900".into(), "s1".into()));
        let verdict = engine.purify_check("900", "s1");
        assert_eq!(
            verdict,
            PurifyVerdict::NoBaseline,
            "declared fence without baseline must refuse"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_baseline_survives_checkpoint_reopen() {
        let (mut engine, ws, edir) = purify_setup("purify-reopen", ".work-system-rust");
        std::fs::write(ws.join(".gitignore"), "ignored.txt\n").unwrap();
        std::fs::write(ws.join("ignored.txt"), "one\n").unwrap();
        purify_offer_take(&mut engine, 1, "1");
        engine.checkpoint().unwrap();
        drop(engine);
        let mut reopened = Engine::open_no_sync(&edir, 1_000_000_000).unwrap();
        std::fs::write(ws.join("src/a.rs"), "two\n").unwrap();
        assert_eq!(
            reopened.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "inside-fence change passes after reopen"
        );
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        let verdict = reopened.purify_check("900", "s1");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")),
            "overreach after reopen must refuse: {verdict:?}"
        );
        std::fs::remove_file(ws.join("outside.txt")).unwrap();
        std::fs::write(ws.join("ignored.txt"), "changed\n").unwrap();
        let verdict = reopened.purify_check("900", "s1");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "ignored.txt")),
            "gitignored-path change must refuse: {verdict:?}"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_retake_after_release_snapshots_fresh_baseline() {
        // 語意更新（purify 基線生命週期修復）：release 即作廢基線，retake 重新快照——
        // taken 期間的越權由 purify_check / prove 在該 attempt 內攔截，不靠凍結後續 attempt。
        let (mut engine, ws, _) = purify_setup("purify-launder", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        assert!(
            matches!(engine.purify_check("900", "s1"), PurifyVerdict::Violated(_)),
            "taken period still flags overreach"
        );
        let release = Job {
            command_id: "rel1".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                reason: "先處理變更".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(release).unwrap().is_none(), "release accepted");
        let offer = Job {
            command_id: "o2".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(
            engine.send(offer).unwrap().is_none(),
            "second offer accepted"
        );
        let take2 = Job {
            command_id: "t2".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 2,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        let reply = engine.send(take2).unwrap();
        assert!(
            reply.is_none(),
            "retake after release snapshots a fresh baseline, reply: {reply:?}"
        );
        assert_eq!(
            engine.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "fresh baseline includes the between-attempts change"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_explicit_workspace_root_is_honored() {
        let (mut engine, ws, _) =
            purify_setup_inner("purify-root", "inner/.work-system-rust", true);
        purify_offer_take(&mut engine, 1, "1");
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        let verdict = engine.purify_check("900", "s1");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")),
            "overreach in the explicit workspace root must refuse: {verdict:?}"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    fn purify_offer_take_with(
        engine: &mut Engine,
        stage: &str,
        session: &str,
        tag: &str,
        workspace: Option<&Path>,
    ) {
        let offer = Job {
            command_id: format!("o{tag}"),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: stage.into(),
                session: session.into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(
            engine.send(offer).unwrap().is_none(),
            "offer {stage} accepted"
        );
        let take = Job {
            command_id: format!("t{tag}"),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: stage.into(),
                session: session.into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: workspace.map(|p| p.to_string_lossy().to_string()),
            }),
        };
        let reply = engine.send(take).unwrap();
        assert!(reply.is_none(), "take {stage} accepted: {reply:?}");
    }

    fn purify_plan_stage(engine: &mut Engine, stage: &str, touches: &[&str]) {
        let job = Job {
            command_id: format!("plan-{stage}"),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: stage.into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                touches: touches.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }),
        };
        assert!(engine.send(job).unwrap().is_none(), "plan {stage} accepted");
    }

    #[test]
    fn purify_per_stage_workspace_roots_isolated() {
        let base = tmpdir("purify-roots-isolated");
        let ws1 = base.join("ws1");
        let ws2 = base.join("ws2");
        std::fs::create_dir_all(ws1.join("src")).unwrap();
        std::fs::create_dir_all(ws2.join("src")).unwrap();
        std::fs::write(ws1.join("src/a.rs"), "one\n").unwrap();
        std::fs::write(ws2.join("src/b.rs"), "one\n").unwrap();
        let mut engine =
            Engine::open_no_sync(&base.join(".work-system-rust"), 1_000_000_000).unwrap();
        purify_plan_stage(&mut engine, "s1", &["src/"]);
        purify_plan_stage(&mut engine, "s2", &["src/"]);
        purify_offer_take_with(&mut engine, "s1", "sess-1", "1", Some(&ws1));
        purify_offer_take_with(&mut engine, "s2", "sess-2", "2", Some(&ws2));
        assert_eq!(
            engine.baseline_roots.get(&("900".into(), "s1".into())),
            Some(&ws1)
        );
        assert_eq!(
            engine.baseline_roots.get(&("900".into(), "s2".into())),
            Some(&ws2)
        );
        std::fs::write(ws1.join("src/a.rs"), "two\n").unwrap();
        std::fs::write(ws2.join("src/b.rs"), "two\n").unwrap();
        assert_eq!(
            engine.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "s1 inside-touch change in ws1 passes"
        );
        assert_eq!(
            engine.purify_check("900", "s2"),
            PurifyVerdict::Pass,
            "s2 inside-touch change in ws2 passes"
        );
        std::fs::write(ws2.join("outside.txt"), "x\n").unwrap();
        assert_eq!(
            engine.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "s1 must not see ws2 change"
        );
        let verdict = engine.purify_check("900", "s2");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")),
            "s2 overreach refused: {verdict:?}"
        );
        std::fs::write(ws1.join("outside.txt"), "x\n").unwrap();
        let verdict = engine.purify_check("900", "s1");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")),
            "s1 overreach refused: {verdict:?}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn purify_same_root_cross_stage_change_still_refused() {
        let ws = tmpdir("purify-same-root");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(ws.join("src/a.txt"), "a1\n").unwrap();
        std::fs::write(ws.join("src/b.txt"), "b1\n").unwrap();
        let mut engine =
            Engine::open_no_sync(&ws.join(".work-system-rust"), 1_000_000_000).unwrap();
        purify_plan_stage(&mut engine, "s1", &["src/a.txt"]);
        purify_plan_stage(&mut engine, "s2", &["src/b.txt"]);
        purify_offer_take_with(&mut engine, "s1", "sess-1", "1", None);
        purify_offer_take_with(&mut engine, "s2", "sess-2", "2", Some(&ws));
        std::fs::write(ws.join("src/b.txt"), "b2\n").unwrap();
        let verdict = engine.purify_check("900", "s1");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "src/b.txt")),
            "concurrent stage change in same root refused: {verdict:?}"
        );
        assert_eq!(
            engine.purify_check("900", "s2"),
            PurifyVerdict::Pass,
            "s2 own touched file passes"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_workspace_root_survives_checkpoint_reopen() {
        let base = tmpdir("purify-root-reopen");
        let stage_root = base.join("stage-wt");
        std::fs::create_dir_all(base.join("src")).unwrap();
        std::fs::create_dir_all(stage_root.join("src")).unwrap();
        std::fs::write(base.join("src/a.txt"), "one\n").unwrap();
        std::fs::write(stage_root.join("src/a.txt"), "one\n").unwrap();
        let edir = base.join(".work-system-rust");
        let mut engine = Engine::open_no_sync(&edir, 1_000_000_000).unwrap();
        purify_plan_stage(&mut engine, "s1", &["src/"]);
        purify_offer_take_with(&mut engine, "s1", "sess-1", "1", Some(&stage_root));
        engine.checkpoint().unwrap();
        drop(engine);
        let mut reopened = Engine::open_no_sync(&edir, 1_000_000_000).unwrap();
        assert_eq!(
            reopened.baseline_roots.get(&("900".into(), "s1".into())),
            Some(&stage_root),
            "checkpoint persisted per-stage root"
        );
        std::fs::write(stage_root.join("src/a.txt"), "two\n").unwrap();
        assert_eq!(
            reopened.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "reopened stage root tracks inside-touch change"
        );
        std::fs::write(stage_root.join("outside.txt"), "x\n").unwrap();
        let verdict = reopened.purify_check("900", "s1");
        assert!(
            matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")),
            "reopened stage root refuses overreach: {verdict:?}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn purify_take_scan_failure_refuses_take() {
        use std::os::unix::fs::PermissionsExt;
        let (mut engine, ws, _) = purify_setup("purify-scanfail", ".work-system-rust");
        std::fs::set_permissions(&ws, std::fs::Permissions::from_mode(0o000)).unwrap();
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job {
            command_id: "t1".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        };
        let reply = engine.send(take).unwrap();
        std::fs::set_permissions(&ws, std::fs::Permissions::from_mode(0o755)).unwrap();
        let refusal = reply.expect("take must refuse when baseline scan fails");
        assert!(
            refusal.contains("淨化基線掃描失敗"),
            "typed refusal named: {refusal}"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn executor_duplicate_prove_refuses_while_in_flight() {
        let (mut engine, ws, _) = purify_setup("executor-dup", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        let (tx, _rx) = std::sync::mpsc::sync_channel(8);
        let first = engine
            .begin_prove("900", "s1", tx.clone())
            .unwrap()
            .expect("first begin_prove starts");
        assert!(first.contains("背景開始"), "first prove started: {first}");
        let second = engine
            .begin_prove("900", "s1", tx.clone())
            .unwrap()
            .expect("second begin_prove replies");
        assert!(
            second.contains("在途"),
            "duplicate prove must refuse as in-flight: {second}"
        );
        let sync_reply = engine
            .prove_and_done("900", "s1")
            .unwrap()
            .expect("sync prove replies");
        assert!(
            sync_reply.contains("在途"),
            "sync prove must refuse while background prove in flight: {sync_reply}"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn executor_feedback_drop_is_visible_in_stats() {
        let (mut engine, ws, _) = purify_setup("executor-feedback", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        drop(rx);
        let _ = engine.begin_prove("900", "s1", tx).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if engine.stats().3.contains("proof-feedback-drops=") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "feedback drop never became visible in stats: {:?}",
                engine.stats().3
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn executor_big_output_completes_with_correct_stamp() {
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "big".into(),
            kind: crate::orderdef::ConditionKind::Example {
                run: "head -c 200000 /dev/zero | tr '\\0' 'x'".into(),
            },
        }];
        let result = Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(3));
        let quality = result.expect("200KB output must complete, not deadlock into timeout");
        let stamp = &quality.evidence["big"];
        assert_eq!(stamp.output_sha256, sha256_hex(&vec![b'x'; 200_000]));
    }

    #[test]
    fn executor_timeout_kills_grandchild() {
        let dir = tmpdir("executor-gc");
        std::fs::create_dir_all(&dir).unwrap();
        let pidfile = dir.join("grandchild.pid");
        let run = format!("sleep 30 & echo $! > '{}'; wait", pidfile.display());
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "spawn-sleep".into(),
            kind: crate::orderdef::ConditionKind::Example { run },
        }];
        let result = Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(1));
        let failure = result.expect_err("hanging check must time out");
        assert_eq!(failure.kind, FailKind::Timeout);
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            if !alive {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "grandchild {pid} survived timeout kill"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn executor_absence_fifo_times_out() {
        let dir = tmpdir("executor-fifo");
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("events.fifo");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(status.success());
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "no-events".into(),
            kind: crate::orderdef::ConditionKind::Absence {
                pattern: "x".into(),
                paths: vec![fifo.display().to_string()],
            },
        }];
        let result = Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(2));
        let failure = result.expect_err("absence scan on a fifo must time out instead of hanging");
        assert_eq!(failure.kind, FailKind::Timeout);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn absence_nested_fifo_times_out() {
        let dir = tmpdir("absence-nested-fifo");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let fifo = dir.join("sub/events.fifo");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(status.success());
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "no-events".into(),
            kind: crate::orderdef::ConditionKind::Absence {
                pattern: "x".into(),
                paths: vec![dir.display().to_string()],
            },
        }];
        let failure =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(2))
                .expect_err("nested fifo must time out");
        assert_eq!(failure.kind, FailKind::Timeout);
        assert!(
            failure.reason.contains("events.fifo"),
            "fifo path named: {}",
            failure.reason
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn absence_invalid_pattern_refuses_as_condition() {
        let dir = tmpdir("absence-invalid-pattern");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "clean\n").unwrap();
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c-absent".into(),
            kind: crate::orderdef::ConditionKind::Absence {
                pattern: "[".into(),
                paths: vec![dir.display().to_string()],
            },
        }];
        let failure =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(2))
                .expect_err("invalid pattern must refuse");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(
            failure.reason.contains("pattern 無效"),
            "invalid pattern named: {}",
            failure.reason
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn absence_unreadable_file_refuses_as_condition_with_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir("absence-unreadable");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("secret.txt");
        std::fs::write(&file, "clean\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c-absent".into(),
            kind: crate::orderdef::ConditionKind::Absence {
                pattern: "TODO".into(),
                paths: vec![dir.display().to_string()],
            },
        }];
        let failure =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(2))
                .expect_err("unreadable file must refuse");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(
            failure.reason.contains("不可讀"),
            "unreadable named: {}",
            failure.reason
        );
        assert!(
            failure.reason.contains("secret.txt"),
            "path named: {}",
            failure.reason
        );
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn absence_nested_match_and_clean_stamp() {
        let dir = tmpdir("absence-nested-match");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/bad.txt"), "has TODO here\n").unwrap();
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c-absent".into(),
            kind: crate::orderdef::ConditionKind::Absence {
                pattern: "TODO".into(),
                paths: vec![dir.display().to_string()],
            },
        }];
        let failure =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(2))
                .expect_err("nested match must refuse");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(
            failure.reason.contains("發現禁止內容"),
            "match named: {}",
            failure.reason
        );
        assert!(
            failure.reason.contains("bad.txt"),
            "matched path named: {}",
            failure.reason
        );
        std::fs::write(dir.join("sub/bad.txt"), "clean\n").unwrap();
        let quality =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(2))
                .expect("clean nested scan passes");
        let stamp = &quality.evidence["c-absent"];
        assert_eq!(
            stamp.exit_code, 1,
            "in-process absence pass keeps exit_code 1 semantics"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decideprove_manual_only_execution_refuses() {
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c-manual".into(),
            kind: crate::orderdef::ConditionKind::Manual {
                why: "需要人看".into(),
            },
        }];
        let failure =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(120))
                .expect_err("manual-only proof must refuse with zero executed evidence");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(
            failure.reason.contains("沒有執行型證據"),
            "reason named: {}",
            failure.reason
        );
    }

    #[test]
    fn decideprove_empty_conditions_without_run_refuses() {
        let failure = Engine::execute_conditions(&[], "", std::time::Duration::from_secs(120))
            .expect_err("undeclared conditions without a legacy run must refuse");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(
            failure.reason.contains("未宣告條件"),
            "reason named: {}",
            failure.reason
        );
    }

    #[test]
    fn storagefix_empty_checkpoint_digest_refuses_restore() {
        let (mut engine, ws, edir) = purify_setup("storagefix-digest", ".work-system-rust");
        engine.checkpoint().unwrap();
        drop(engine);
        let cp_path = edir.join("checkpoint.json");
        let text = std::fs::read_to_string(&cp_path).unwrap();
        let mut cp: CheckpointFile = serde_json::from_str(&text).unwrap();
        cp.digest = String::new();
        std::fs::write(&cp_path, serde_json::to_string(&cp).unwrap()).unwrap();
        let opened = Engine::open_no_sync(&edir, 1_000_000_000);
        assert!(
            matches!(opened, Err(KernelError::Checkpoint(_))),
            "empty digest must refuse restore, got ok={}",
            opened.is_ok()
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn storagefix_rolled_back_checkpoint_epoch_refuses_restore() {
        let (mut engine, ws, edir) = purify_setup("storagefix-epoch", ".work-system-rust");
        engine.credential_epoch = 5;
        let seed = [3u8; 32];
        let pubkey = hex_encode(
            &ed25519_dalek::SigningKey::from_bytes(&seed)
                .verifying_key()
                .to_bytes(),
        );
        engine.register_session_signer("sess-1", seed);
        engine.sessions.insert("sess-1".into(), pubkey.clone());
        let mut offer_cmd = Command::Offer(OfferCmd {
            stage: "s1".into(),
            session: "sess-1".into(),
            pubkey: pubkey.clone(),
            sig: String::new(),
            intent: None,
        });
        engine.sign_with_session_seed("sess-1", "o1", "900", &mut offer_cmd);
        assert!(
            engine
                .send(Job {
                    command_id: "o1".into(),
                    order: "900".into(),
                    command: offer_cmd
                })
                .unwrap()
                .is_none(),
            "signed offer accepted"
        );
        let mut take_cmd = Command::Take(TakeCmd {
            role: String::new(),
            stage: "s1".into(),
            session: "sess-1".into(),
            attempt: 1,
            pubkey: pubkey.clone(),
            sig: String::new(),
            workspace: None,
        });
        engine.sign_with_session_seed("sess-1", "t1", "900", &mut take_cmd);
        assert!(
            engine
                .send(Job {
                    command_id: "t1".into(),
                    order: "900".into(),
                    command: take_cmd
                })
                .unwrap()
                .is_none(),
            "signed take accepted"
        );
        engine.checkpoint().unwrap();
        let mut refresh_cmd = Command::Refresh(RefreshCmd {
            stage: "s1".into(),
            session: "sess-1".into(),
            attempt: 1,
            pubkey: pubkey.clone(),
            sig: String::new(),
        });
        engine.sign_with_session_seed("sess-1", "r1", "900", &mut refresh_cmd);
        assert!(
            engine
                .send(Job {
                    command_id: "r1".into(),
                    order: "900".into(),
                    command: refresh_cmd
                })
                .unwrap()
                .is_none(),
            "signed refresh accepted"
        );
        drop(engine);
        let cp_path = edir.join("checkpoint.json");
        let text = std::fs::read_to_string(&cp_path).unwrap();
        let mut cp: CheckpointFile = serde_json::from_str(&text).unwrap();
        assert_eq!(cp.credential_epoch, 5);
        cp.credential_epoch = 0;
        cp.digest = String::new();
        cp.digest = sha256_hex(serde_json::to_string(&cp).unwrap().as_bytes());
        std::fs::write(&cp_path, serde_json::to_string(&cp).unwrap()).unwrap();
        let opened = Engine::open_no_sync(&edir, 1_000_000_000);
        assert!(
            matches!(&opened, Err(KernelError::Checkpoint(m)) if m.to_string().contains("epoch")),
            "rolled-back epoch must refuse restore: opened_ok={}",
            opened.is_ok()
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn storagefix_checkpoint_garbage_collects_unreferenced_blobs() {
        fn blob_count(dir: &Path) -> usize {
            let mut n = 0;
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        n += blob_count(&p);
                    } else {
                        n += 1;
                    }
                }
            }
            n
        }
        let (mut engine, ws, edir) = purify_setup("storagefix-gc", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        for i in 0..5 {
            std::fs::write(ws.join("src/a.rs"), format!("v{i}\n")).unwrap();
            let _ = engine.purify_check("900", "s1");
        }
        let blobs = edir.join("blobs");
        let before = blob_count(&blobs);
        assert!(
            before > 1,
            "changed scans accumulate blobs before GC: {before}"
        );
        engine.checkpoint().unwrap();
        let after = blob_count(&blobs);
        assert_eq!(
            after, 1,
            "checkpoint GC keeps only baseline-referenced blobs"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn prove_child_no_new_privs() {
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "nnp".into(),
            kind: crate::orderdef::ConditionKind::Example {
                run: "grep '^NoNewPrivs:' /proc/self/status".into(),
            },
        }];
        let quality =
            Engine::execute_conditions(&conditions, "", std::time::Duration::from_secs(120))
                .expect("prove spawn works");
        assert_eq!(
            quality.evidence["nnp"].output_sha256,
            sha256_hex(b"NoNewPrivs:\t1\n"),
            "prove child must carry NO_NEW_PRIVS"
        );
    }

    #[test]
    fn engine_dir_absolutize_rules() {
        let rel = Path::new(".work-system-rust");
        assert_eq!(
            Engine::absolutize_engine_dir_with(
                rel,
                Some(Path::new("/work/ws")),
                Some(Path::new("/opt/bin"))
            ),
            PathBuf::from("/work/ws/.work-system-rust")
        );
        assert_eq!(
            Engine::absolutize_engine_dir_with(
                Path::new("/abs/engine"),
                Some(Path::new("/work/ws")),
                None
            ),
            PathBuf::from("/abs/engine")
        );
        assert_eq!(
            Engine::absolutize_engine_dir_with(rel, None, Some(Path::new("/opt/bin"))),
            PathBuf::from("/opt/bin/.work-system-rust")
        );
        assert_eq!(
            Engine::absolutize_engine_dir_with(rel, None, None),
            PathBuf::from(".work-system-rust")
        );
    }

    #[test]
    fn purify_baseline_lifecycle_release_then_retake() {
        let (mut engine, ws, _) = purify_setup("purify-lifecycle", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        assert!(
            matches!(engine.purify_check("900", "s1"), PurifyVerdict::Violated(_)),
            "taken period still guards"
        );
        let release = Job {
            command_id: "rel1".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                reason: "先處理".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(release).unwrap().is_none(), "release accepted");
        assert_eq!(engine.board("900")["s1"].state.as_str(), "ready");
        std::fs::write(ws.join("src/a.rs"), "two\n").unwrap();
        purify_offer_take(&mut engine, 2, "2");
        assert_eq!(
            engine.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "new baseline captured at retake includes prior outside change"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_offered_cancel_returns_ready() {
        let (mut engine, ws, _) = purify_setup("purify-offered", ".work-system-rust");
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        assert_eq!(engine.board("900")["s1"].state.as_str(), "offered");
        let wrong = Job {
            command_id: "relx".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd {
                stage: "s1".into(),
                session: "intruder".into(),
                attempt: 1,
                reason: "x".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        let refused = engine.send(wrong).unwrap();
        assert!(
            refused.is_some(),
            "non-assignee offered release must refuse"
        );
        let cancel = Job {
            command_id: "rel1".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                reason: "取消接單".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(
            engine.send(cancel).unwrap().is_none(),
            "assignee offered cancel accepted"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "ready");
        assert!(!engine.baselines.contains_key(&("900".into(), "s1".into())));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_offered_cancel_by_plan_returns_ready() {
        let (mut engine, ws, _) = purify_setup("purify-offered-plan", ".work-system-rust");
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let wrong_attempt = Job {
            command_id: "relx".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd {
                stage: "s1".into(),
                session: "plan".into(),
                attempt: 9,
                reason: "x".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(
            engine.send(wrong_attempt).unwrap().is_some(),
            "plan cancel with wrong attempt must refuse"
        );
        let cancel = Job {
            command_id: "rel1".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd {
                stage: "s1".into(),
                session: "plan".into(),
                attempt: 1,
                reason: "改派".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(
            engine.send(cancel).unwrap().is_none(),
            "plan offered cancel accepted"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "ready");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_stale_baseline_replaced_on_retake_after_expire() {
        let (mut engine, ws, _) = purify_setup("purify-stale", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        // 舊路徑殘留：expire 離開 taken 不清基線（修復前的歷史形狀），
        // 變更在 taken 結束後發生，再 take 不得 wedge，須以取代事件換基線。
        let expire = Job {
            command_id: "exp1".into(),
            order: "900".into(),
            command: Command::Expire(ExpireCmd {
                stage: "s1".into(),
                reason: "收回".into(),
            }),
        };
        assert!(engine.send(expire).unwrap().is_none(), "expire accepted");
        assert_eq!(engine.board("900")["s1"].state.as_str(), "ready");
        assert!(
            engine.baselines.contains_key(&("900".into(), "s1".into())),
            "stale baseline remains after expire"
        );
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        purify_offer_take(&mut engine, 2, "2");
        assert!(
            engine.journal_text().contains("baseline_replaced"),
            "stale replacement journaled: {}",
            engine.journal_text()
        );
        assert_eq!(
            engine.purify_check("900", "s1"),
            PurifyVerdict::Pass,
            "replaced baseline includes post-expire change"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn effective_priority_never_demotes_declared() {
        // 196 §2 定版：老化只能改善、不得降級宣告值；windows=0 恆等宣告。
        let w = crate::orderdef::AGE_WINDOW_SEQ;
        assert_eq!(
            crate::orderdef::effective_priority(crate::orderdef::PriorityClass::P0, 10, 11),
            crate::orderdef::PriorityClass::P0,
            "P0 at zero windows stays P0 (clamp regression)"
        );
        assert_eq!(
            crate::orderdef::effective_priority(crate::orderdef::PriorityClass::P0, 10, 10 + 5 * w),
            crate::orderdef::PriorityClass::P0,
            "aged P0 never demoted"
        );
        assert_eq!(
            crate::orderdef::effective_priority(crate::orderdef::PriorityClass::P1, 10, 10 + 5 * w),
            crate::orderdef::PriorityClass::P1,
            "aging never creates P0 from P1"
        );
        assert_eq!(
            crate::orderdef::effective_priority(crate::orderdef::PriorityClass::P2, 10, 10 + w),
            crate::orderdef::PriorityClass::P1,
            "P2 improves one class per window"
        );
    }

    fn gatekill_setup(tag: &str) -> (Engine, std::path::PathBuf) {
        let dir = tmpdir(tag);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "x\n").unwrap();
        let engine = Engine::open_no_sync(&dir.join(".work-system-rust"), 1_000_000_000).unwrap();
        (engine, dir)
    }

    fn gatekill_plan(cid: &str, stage: &str) -> Job {
        Job {
            command_id: cid.into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: stage.into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "deliver".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c1".into(),
                    kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["c1".into()],
                }],
                stage_kind: Some("impl".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "s".into(),
                    expect: "e".into(),
                    condition: Some("c1".into()),
                }],
                touches: vec!["src/lib.rs".into()],
                research_refs: vec!["test://fixture".into()],
                ..Default::default()
            }),
        }
    }

    fn gatekill_take(engine: &mut Engine, stage: &str, session: &str) {
        for (cid, cmd) in [
            (
                format!("o-{stage}"),
                Command::Offer(OfferCmd {
                    stage: stage.into(),
                    session: session.into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            ),
            (
                format!("t-{stage}"),
                Command::Take(TakeCmd {
                    role: String::new(),
                    stage: stage.into(),
                    session: session.into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            ),
        ] {
            let r = engine
                .send(Job {
                    command_id: cid.clone(),
                    order: "900".into(),
                    command: cmd,
                })
                .unwrap();
            assert!(r.is_none(), "{cid}: {r:?}");
        }
    }

    fn gatekill_signed_accept(engine: &Engine, cid: &str, stage: &str, session: &str) -> Job {
        let seed = engine.session_seed(session).expect("derived seed");
        let mut cmd = Command::Accept(AcceptCmd {
            stage: stage.into(),
            session: session.into(),
            pubkey: String::new(),
            sig: String::new(),
            sealed: Vec::new(),
        });
        apply_command_signature(&seed, cid, "900", &mut cmd);
        Job {
            command_id: cid.into(),
            order: "900".into(),
            command: cmd,
        }
    }

    #[test]
    fn gate_accept_self_accept_negation_group() {
        let (mut engine, dir) = gatekill_setup("gatekill-selfaccept");
        let planned = engine.send(gatekill_plan("p1", "s1")).unwrap();
        assert!(planned.is_none(), "s1 plan admitted: {planned:?}");
        gatekill_take(&mut engine, "s1", "sess-a");
        assert!(
            engine.prove_and_done("900", "s1").unwrap().is_none(),
            "s1 proves"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
        // clause2 quadrant: no owner fingerprint, accepter == owner name (own-seed signed to reach the gate).
        {
            let state = engine.order_state("900");
            let t = state.stages.get_mut("s1").unwrap();
            t.owner_pubkey_fp = String::new();
            state.version += 1;
        }
        let self_accept = gatekill_signed_accept(&engine, "a-self", "s1", "sess-a");
        let refused = engine
            .send(self_accept)
            .unwrap()
            .expect("self-accept must be refused");
        assert!(
            refused.contains("不能自己驗收"),
            "clause2 self-accept named: {refused}"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
        // clause1 &&-group: owner fp present, different signed judge must pass.
        {
            let state = engine.order_state("900");
            let t = state.stages.get_mut("s1").unwrap();
            t.owner_pubkey_fp = "fp-owner".into();
            state.version += 1;
        }
        let judge_accept = gatekill_signed_accept(&engine, "a-judge", "s1", "judge-1");
        let r = engine.send(judge_accept).unwrap();
        assert!(
            r.is_none(),
            "different signed judge passes self-accept gate: {r:?}"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "merging");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gate_accept_evidence_signature_negation() {
        let (mut engine, dir) = gatekill_setup("gatekill-evsig");
        let planned = engine.send(gatekill_plan("p1", "s1")).unwrap();
        assert!(planned.is_none(), "s1 plan admitted: {planned:?}");
        gatekill_take(&mut engine, "s1", "sess-a");
        assert!(
            engine.prove_and_done("900", "s1").unwrap().is_none(),
            "s1 proves"
        );
        assert!(
            engine.board("900")["s1"].quality.is_some(),
            "quality recorded"
        );
        {
            let state = engine.order_state("900");
            state
                .stages
                .get_mut("s1")
                .unwrap()
                .quality
                .as_mut()
                .unwrap()
                .sig = "bogus".into();
            state.version += 1;
        }
        let bogus = gatekill_signed_accept(&engine, "a-bogus", "s1", "judge-1");
        let refused = engine
            .send(bogus)
            .unwrap()
            .expect("bogus evidence signature must be refused");
        assert!(
            refused.contains("品質證據簽名不符"),
            "evidence signature named: {refused}"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
        {
            let state = engine.order_state("900");
            state
                .stages
                .get_mut("s1")
                .unwrap()
                .quality
                .as_mut()
                .unwrap()
                .sig = String::new();
            state.version += 1;
        }
        let empty = gatekill_signed_accept(&engine, "a-empty", "s1", "judge-1");
        let r = engine.send(empty).unwrap();
        assert!(
            r.is_none(),
            "empty evidence signature skips signature gate: {r:?}"
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "merging");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fold_retract_dependents_filter() {
        let dir = tmpdir("gatekill-retract");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let plan = |cid: &str, stage: &str, needs: Vec<String>| Job {
            command_id: cid.into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: stage.into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "x".into(),
                needs,
                ..Default::default()
            }),
        };
        for j in [
            plan("p1", "s1", vec![]),
            plan("p2", "s2", vec!["s1".into()]),
            plan("p3", "s3", vec![]),
        ] {
            let r = engine.send(j).unwrap();
            assert!(r.is_none(), "plan admitted: {r:?}");
        }
        let blocked = engine
            .send(Job {
                command_id: "r1".into(),
                order: "900".into(),
                command: Command::Retract(RetractCmd { stage: "s1".into() }),
            })
            .unwrap();
        let reason = blocked.expect("retracting a needed stage must be refused");
        assert!(reason.contains("還有段在等"), "dependents named: {reason}");
        assert!(
            engine.board("900").contains_key("s1"),
            "needed stage survives"
        );
        let ok = engine
            .send(Job {
                command_id: "r3".into(),
                order: "900".into(),
                command: Command::Retract(RetractCmd { stage: "s3".into() }),
            })
            .unwrap();
        assert!(
            ok.is_none(),
            "leaf retract succeeds beside siblings: {ok:?}"
        );
        assert!(
            !engine.board("900").contains_key("s3"),
            "leaf stage removed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_proof_done_stale_guard() {
        let (mut engine, dir) = gatekill_setup("gatekill-stale");
        let planned = engine.send(gatekill_plan("p1", "s1")).unwrap();
        assert!(planned.is_none(), "s1 plan admitted: {planned:?}");
        gatekill_take(&mut engine, "s1", "sess-a");
        let committed = engine
            .send(Job {
                command_id: "c1".into(),
                order: "900".into(),
                command: Command::Commit(CommitCmd {
                    stage: "s1".into(),
                    session: "sess-a".into(),
                    attempt: 1,
                    change: "change-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                }),
            })
            .unwrap();
        assert!(committed.is_none(), "commit admitted: {committed:?}");
        let mk = || ProofOutcome {
            passed: true,
            quality: None,
            failure: None,
            failure_reason: String::new(),
        };
        engine.on_proof_done("900", "s1", "sess-b", 1, mk());
        assert!(
            engine
                .prove_error
                .as_deref()
                .unwrap_or_default()
                .contains("prove stale dropped"),
            "wrong owner dropped: {:?}",
            engine.prove_error
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");
        engine.on_proof_done("900", "s1", "sess-a", 2, mk());
        assert!(
            engine
                .prove_error
                .as_deref()
                .unwrap_or_default()
                .contains("prove stale dropped"),
            "wrong attempt dropped: {:?}",
            engine.prove_error
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");
        engine.on_proof_done("900", "s1", "sess-a", 1, mk());
        assert_eq!(
            engine.board("900")["s1"].state.as_str(),
            "handed_in",
            "correct callback lands"
        );
        engine.on_proof_done("900", "s1", "sess-a", 1, mk());
        assert!(
            engine
                .prove_error
                .as_deref()
                .unwrap_or_default()
                .contains("prove stale dropped"),
            "non-taken state dropped: {:?}",
            engine.prove_error
        );
        assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn params_inheritance_flaky_and_score() {
        // 純函式：低優先 blocker 擋高優先下游 → eff 被拉升；flaky 使 effU 下限 4。
        let rows: Vec<crate::orderdef::ParamRow> = vec![
            ("s1".into(), vec![], 1, 1, false),
            ("s2".into(), vec!["s1".into()], 5, 5, false),
            ("s3".into(), vec![], 1, 1, true),
        ];
        let eff = crate::orderdef::effective_params(&rows);
        assert_eq!(eff["s1"], (5, 5, 1), "blocker inherits downstream I/U");
        assert_eq!(eff["s2"], (5, 5, 0));
        assert_eq!(eff["s3"].1, 4, "flaky floors urgency at 4");
        assert_eq!(crate::orderdef::task_score(5, 5, 1, 0), 31);
        assert_eq!(
            crate::orderdef::task_score(2, 2, 9, 7),
            2 * 4 + 2 * 2 + 5 + 4,
            "blocking and age terms capped"
        );
        // ready_lines 參數輸出：s1 ready（s2 blocked 傳播）行含繼承後參數。
        let (mut engine, dir) = gatekill_setup("params-inherit");
        for (cid, stage, imp, urg, flaky) in
            [("p1", "s1", 1u8, 1u8, false), ("p3", "s3", 1u8, 1u8, true)]
        {
            let mut j = gatekill_plan(cid, stage);
            if let Command::Plan(p) = &mut j.command {
                p.importance = imp;
                p.urgency = urg;
                p.flaky = flaky;
            }
            let r = engine.send(j).unwrap();
            assert!(r.is_none(), "plan {stage}: {r:?}");
        }
        let mut j2 = gatekill_plan("p2", "s2");
        if let Command::Plan(p) = &mut j2.command {
            p.importance = 5;
            p.urgency = 5;
            p.needs = vec!["s1".into()];
        }
        let r = engine.send(j2).unwrap();
        assert!(r.is_none(), "plan s2: {r:?}");
        let lines = engine.ready_lines("");
        assert!(
            lines.iter().any(|l| l == "900:s1 ready I5 U5 b1 score=31"),
            "inherited params in ready_lines: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l == "900:s3 ready I1 U4 b0 score=12"),
            "flaky floor in ready_lines: {lines:?}"
        );
        assert!(
            !lines.iter().any(|l| l.starts_with("900:s2")),
            "blocked dependent not ready: {lines:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expedite_seat_admission_and_freeze_exemption() {
        let dir = tmpdir("expedite-seat");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let plan = |cid: &str, stage: &str, expedite: bool, freeze: bool| {
            let mut j = gatekill_plan(cid, stage);
            if let Command::Plan(p) = &mut j.command {
                p.expedite = expedite;
                p.freeze = freeze;
            }
            j
        };
        for j in [
            plan("p-e1", "e1", true, false),
            plan("p-e2", "e2", true, false),
            plan("p-m1", "m1", false, false),
            plan("p-f1", "f1", false, true),
        ] {
            let r = engine.send(j).unwrap();
            assert!(r.is_none(), "plan admitted: {r:?}");
        }
        let offer = |engine: &mut Engine, stage: &str| {
            let r = engine
                .send(Job {
                    command_id: format!("o-{stage}"),
                    order: "900".into(),
                    command: Command::Offer(OfferCmd {
                        stage: stage.into(),
                        session: "sess-a".into(),
                        pubkey: String::new(),
                        sig: String::new(),
                        intent: None,
                    }),
                })
                .unwrap();
            assert!(r.is_none(), "offer {stage}: {r:?}");
        };
        let take = |engine: &mut Engine, stage: &str| {
            engine
                .send(Job {
                    command_id: format!("t-{stage}"),
                    order: "900".into(),
                    command: Command::Take(TakeCmd {
                        role: String::new(),
                        stage: stage.into(),
                        session: "sess-a".into(),
                        attempt: 1,
                        pubkey: String::new(),
                        sig: String::new(),
                        workspace: None,
                    }),
                })
                .unwrap()
        };
        offer(&mut engine, "e1");
        offer(&mut engine, "e2");
        offer(&mut engine, "m1");
        offer(&mut engine, "f1");
        assert!(
            take(&mut engine, "e1").is_none(),
            "first expedite takes the seat"
        );
        let seat = take(&mut engine, "e2").expect("second expedite refused");
        assert!(seat.contains("expedite 席位已滿"), "seat named: {seat}");
        let paused = take(&mut engine, "m1").expect("main take paused while expedite active");
        assert!(paused.contains("主線暫停中"), "pause named: {paused}");
        assert_eq!(engine.board("900")["m1"].state.as_str(), "offered");
        assert!(
            take(&mut engine, "f1").is_none(),
            "freeze chain exempt from pause"
        );
        assert!(
            engine.stats().3.contains("main_paused=1"),
            "snapshot pause flag: {}",
            engine.stats().3
        );
        assert!(!crate::orderdef::admission_allows(false, false, true));
        assert!(crate::orderdef::admission_allows(false, true, true));
        assert!(crate::orderdef::admission_allows(true, false, true));
        assert!(crate::orderdef::admission_allows(false, false, false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ready_lines_seat_first_and_sort_determinism() {
        let mk = |seat_rank: u8, score: i64, since: u64, order: &str, stage: &str| {
            crate::orderdef::ReadyRow {
                seat_rank,
                score,
                ready_since_seq: since,
                order: order.into(),
                stage: stage.into(),
                text: format!("{order}:{stage} ready"),
            }
        };
        let base = vec![
            mk(1, 31, 30, "901", "hi"),
            mk(0, 8, 10, "900", "p0"),
            mk(1, 12, 20, "900", "mid"),
        ];
        let mut a = base.clone();
        crate::orderdef::sort_ready_rows(&mut a);
        let mut b = vec![base[2].clone(), base[0].clone(), base[1].clone()];
        crate::orderdef::sort_ready_rows(&mut b);
        let texts = |rows: &Vec<crate::orderdef::ReadyRow>| {
            rows.iter().map(|r| r.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(texts(&a), texts(&b), "permuted input sorts identically");
        assert_eq!(texts(&a)[0], "900:p0 ready", "P0 seat beats higher score");
        assert!(crate::orderdef::boost_expired(4, 5));
        assert!(!crate::orderdef::boost_expired(4, 4));
        assert!(!crate::orderdef::boost_expired(0, 99));
        // engine 層：P0 宣告低參數仍排在高參數非 P0 之前。
        let (mut engine, dir) = gatekill_setup("params-seat");
        let mut jp = gatekill_plan("p-p0", "s1");
        if let Command::Plan(p) = &mut jp.command {
            p.priority = Some(crate::orderdef::PriorityClass::P0);
            p.importance = 1;
            p.urgency = 1;
        }
        assert!(engine.send(jp).unwrap().is_none());
        let mut jh = gatekill_plan("p-hi", "s9");
        jh.order = "901".into();
        if let Command::Plan(p) = &mut jh.command {
            p.importance = 5;
            p.urgency = 5;
        }
        assert!(engine.send(jh).unwrap().is_none());
        let lines = engine.ready_lines("");
        assert!(
            lines[0].starts_with("900:s1"),
            "seat first at engine level: {lines:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn boost_expiry_seat_and_reboost() {
        let dir = tmpdir("boost-expiry");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        engine.intent.nodes.insert(
            "n1".into(),
            crate::intent::Node {
                id: "n1".into(),
                kind: crate::intent::Kind::Requirement,
                state: "open".into(),
                needs: Vec::new(),
                said: vec!["aaaa0001".into()],
                changed: String::new(),
                history: Vec::new(),
                disposition: None,
                disposition_reason: None,
                last_session: None,
            },
        );
        engine
            .intent
            .classified
            .insert("aaaa0001".into(), vec!["n1".into()]);
        let plan =
            |cid: &str, order: &str, imp: u8, prio: Option<crate::orderdef::PriorityClass>| {
                let mut j = gatekill_plan(cid, "s1");
                j.order = order.into();
                if let Command::Plan(p) = &mut j.command {
                    p.importance = imp;
                    p.priority = prio;
                }
                j
            };
        assert!(
            engine
                .send(plan(
                    "p1",
                    "900",
                    1,
                    Some(crate::orderdef::PriorityClass::P2)
                ))
                .unwrap()
                .is_none()
        );
        assert!(engine.send(plan("p2", "901", 5, None)).unwrap().is_none());
        let boost = |engine: &mut Engine, cid: &str, order: &str, expiry: u64| {
            engine
                .send(Job {
                    command_id: cid.into(),
                    order: order.into(),
                    command: Command::PriorityBoost(PriorityBoostCmd {
                        stage: "s1".into(),
                        to_class: crate::orderdef::PriorityClass::P0,
                        said: vec!["aaaa0001".into()],
                        reason: "加急".into(),
                        expiry_seq: expiry,
                        session: String::new(),
                        pubkey: String::new(),
                    }),
                })
                .unwrap()
        };
        let stale = boost(&mut engine, "b-stale", "900", 1).expect("expired-at-mint boost refuses");
        assert!(stale.contains("expiry 已過"), "stale expiry named: {stale}");
        let expiry = engine.seq + 2;
        assert!(
            boost(&mut engine, "b1", "900", expiry).is_none(),
            "boost with future expiry passes"
        );
        assert_eq!(
            engine.board("900")["s1"].priority,
            crate::orderdef::PriorityClass::P0
        );
        let lines = engine.ready_lines("");
        assert!(
            lines[0].starts_with("900:s1"),
            "active boost seat first: {lines:?}"
        );
        for i in 0..3 {
            let mut d = gatekill_plan(&format!("d{i}"), &format!("x{i}"));
            d.order = "902".into();
            assert!(engine.send(d).unwrap().is_none());
        }
        assert!(engine.seq > expiry, "seq advanced past expiry");
        let lines = engine.ready_lines("");
        assert!(
            lines[0].starts_with("901:s1"),
            "expired seat yields to score: {lines:?}"
        );
        assert!(
            boost(&mut engine, "b2", "900", 0).is_none(),
            "re-boost after expiry allowed"
        );
        let lines = engine.ready_lines("");
        assert!(
            lines[0].starts_with("900:s1"),
            "re-boosted seat first again: {lines:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seal_v2_verdict_gate() {
        fn setup(tag: &str, with_decl: bool, git: bool) -> (Engine, std::path::PathBuf) {
            let dir = tmpdir(tag);
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(dir.join("src/lib.rs"), "x\n").unwrap();
            if git {
                let run = |args: &[&str]| {
                    let st = std::process::Command::new("git")
                        .arg("-C")
                        .arg(&dir)
                        .args(args)
                        .status()
                        .expect("git");
                    assert!(st.success(), "git {args:?}");
                };
                run(&["init", "-q"]);
                run(&["add", "."]);
                run(&[
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "user.name=t",
                    "commit",
                    "-qm",
                    "init",
                ]);
            }
            let mut engine =
                Engine::open_no_sync(&dir.join(".work-system-rust"), 1_000_000_000).unwrap();
            let ex = || crate::orderdef::ConditionDef {
                id: "cv".into(),
                kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
            };
            let mut plan_cmd = PlanCmd {
                stage: "verdict".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "verify".into(),
                conditions: vec![
                    ex(),
                    crate::orderdef::ConditionDef {
                        id: "c-res".into(),
                        kind: crate::orderdef::ConditionKind::Manual {
                            why: "殘餘風險對照 m1 矩陣格".into(),
                        },
                    },
                ],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["cv".into(), "c-res".into()],
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: "對帳".into(),
                    conditions: vec!["cv".into()],
                }],
                stage_kind: Some("verdict".into()),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: "replay".into(),
                    expect: "pass".into(),
                    condition: Some("cv".into()),
                }],
                verify_envs: vec![crate::orderdef::EnvDecl {
                    cwd_rel: "elsewhere".into(),
                    engine_dir_rel: "engine2".into(),
                    binary: "just".into(),
                }],
                waivers: vec![crate::orderdef::Waiver {
                    id: "w-env".into(),
                    scope: "env".into(),
                    reason: "test env waiver".into(),
                    signed_by: "sess-2".into(),
                    at: String::new(),
                }],
                touches: vec!["src/lib.rs".into()],
                propositions: if with_decl {
                    vec![crate::orderdef::PropositionDecl {
                        condition: "cv".into(),
                        domain: vec!["m1".into()],
                        falsifiers: vec!["replay diverges".into()],
                        residual_risk: "env waiver residual".into(),
                    }]
                } else {
                    Vec::new()
                },
                ..Default::default()
            };
            plan_cmd.needs = Vec::new();
            let r = engine
                .send(Job {
                    command_id: "p-v".into(),
                    order: "900".into(),
                    command: Command::Plan(plan_cmd),
                })
                .unwrap();
            assert!(r.is_none(), "verdict plan admitted: {r:?}");
            (engine, dir)
        }
        fn prove_verdict(engine: &mut Engine) {
            let offer = Job {
                command_id: "o-v".into(),
                order: "900".into(),
                command: Command::Offer(OfferCmd {
                    stage: "verdict".into(),
                    session: "sess-2".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                    intent: None,
                }),
            };
            assert!(engine.send(offer).unwrap().is_none());
            let seed = engine.session_seed("sess-2").expect("judge seed");
            let mut take_cmd = Command::Take(TakeCmd {
                role: String::new(),
                stage: "verdict".into(),
                session: "sess-2".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            });
            apply_command_signature(&seed, "t-v", "900", &mut take_cmd);
            let r = engine
                .send(Job {
                    command_id: "t-v".into(),
                    order: "900".into(),
                    command: take_cmd,
                })
                .unwrap();
            assert!(r.is_none(), "judge takes verdict: {r:?}");
            let r = engine.prove_and_done("900", "verdict").unwrap();
            assert!(r.is_none(), "verdict proves: {r:?}");
        }
        // 無宣告：accept 須以 residual_risk 缺失被拒。
        let (mut engine, dir) = setup("seal-nodecl", false, false);
        prove_verdict(&mut engine);
        let refused = engine
            .settle_as("900", "verdict", "sess-1")
            .unwrap()
            .expect("seal-less verdict refused");
        assert!(
            refused.contains("residual_risk"),
            "residual named: {refused}"
        );
        let _ = std::fs::remove_dir_all(&dir);
        // 完備宣告：accept 通過（補 feedback 宣告後歸檔）。
        let (mut engine, dir) = setup("seal-decl", true, false);
        prove_verdict(&mut engine);
        {
            let state = engine.order_state("900");
            state.stages.get_mut("verdict").unwrap().feedback_refs =
                vec!["none:no derived gaps".into()];
            state.version += 1;
        }
        let archived = engine.settle_as("900", "verdict", "sess-1").unwrap();
        assert!(archived.is_none(), "sealed verdict settles: {archived:?}");
        assert!(engine.board("900")["verdict"].state.is_settled());
        let _ = std::fs::remove_dir_all(&dir);
        // commit_sha 綁定：竄改 stamp sha 後 accept 以過期拒絕。
        let (mut engine, dir) = setup("seal-sha", true, true);
        prove_verdict(&mut engine);
        let stamp = engine.board("900")["verdict"]
            .quality
            .as_ref()
            .and_then(|q| q.evidence.get("cv"))
            .expect("cv stamp")
            .clone();
        assert!(
            !stamp.commit_sha.is_empty(),
            "git workspace head bound at prove"
        );
        assert_eq!(stamp.residual_risk, "env waiver residual");
        {
            let mut resigned = engine.board("900")["verdict"]
                .quality
                .clone()
                .expect("quality present");
            resigned.evidence.get_mut("cv").unwrap().commit_sha = "0000deadbeef".into();
            let sig = engine
                .quality_signature("900", "verdict", resigned.seq, &resigned)
                .expect("signing key");
            resigned.sig = sig;
            let state = engine.order_state("900");
            *state
                .stages
                .get_mut("verdict")
                .unwrap()
                .quality
                .as_mut()
                .unwrap() = resigned;
            state.version += 1;
        }
        let expired = engine
            .settle_as("900", "verdict", "sess-1")
            .unwrap()
            .expect("expired seal refused");
        assert!(expired.contains("已過期"), "expiry named: {expired}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn orchestra_role_gate_and_resource_stats() {
        let dir = tmpdir("orchestra-roles");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let mut p = gatekill_plan("p1", "s1");
        if let Command::Plan(pc) = &mut p.command {
            pc.orchestra_roles = vec!["verifier".into(), "engineer".into()];
            pc.resource_needs = vec!["gpu".into(), "net".into()];
        }
        assert!(engine.send(p).unwrap().is_none());
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-a".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(engine.send(offer).unwrap().is_none());
        let wrong_role = engine
            .send(Job {
                command_id: "t-wrong".into(),
                order: "900".into(),
                command: Command::Take(TakeCmd {
                    role: "viewer".into(),
                    stage: "s1".into(),
                    session: "sess-a".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            })
            .unwrap();
        let refused = wrong_role.expect("undeclared role refused");
        assert!(
            refused.contains("orchestra 角色未宣告"),
            "role named: {refused}"
        );
        let no_role = engine
            .send(Job {
                command_id: "t-none".into(),
                order: "900".into(),
                command: Command::Take(TakeCmd {
                    role: String::new(),
                    stage: "s1".into(),
                    session: "sess-a".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            })
            .unwrap();
        assert!(
            no_role
                .expect("role claim required when roles declared")
                .contains("orchestra"),
            "empty role refused"
        );
        let ok = engine
            .send(Job {
                command_id: "t-ok".into(),
                order: "900".into(),
                command: Command::Take(TakeCmd {
                    role: "engineer".into(),
                    stage: "s1".into(),
                    session: "sess-a".into(),
                    attempt: 1,
                    pubkey: String::new(),
                    sig: String::new(),
                    workspace: None,
                }),
            })
            .unwrap();
        assert!(ok.is_none(), "declared role takes: {ok:?}");
        assert!(
            engine.stats().3.contains("resources=gpu,net"),
            "taken resources registered in stats: {}",
            engine.stats().3
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn roster_lifecycle_and_gates() {
        let dir = tmpdir("roster-life");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let fp_of = |seed: &[u8; 32]| {
            hex_encode(
                &ed25519_dalek::SigningKey::from_bytes(seed)
                    .verifying_key()
                    .to_bytes(),
            )
        };
        let send_signed = |engine: &mut Engine, cid: &str, seed: &[u8; 32], mut cmd: Command| {
            apply_command_signature(seed, cid, "900", &mut cmd);
            engine
                .send(Job {
                    command_id: cid.into(),
                    order: "900".into(),
                    command: cmd,
                })
                .unwrap()
        };
        // genesis 前：匿名 plan/offer 可行，計數進 stats。
        let legacy = engine.send(gatekill_plan("p-legacy", "s0")).unwrap();
        assert!(legacy.is_none(), "legacy plan admitted: {legacy:?}");
        assert!(
            engine.stats().3.contains("anon-plan-offer=1"),
            "anon counter visible: {}",
            engine.stats().3
        );
        // 非 genesis session 不得註冊第一位成員。
        let mallory_seed = engine.session_seed("mallory").expect("seed");
        let rogue = send_signed(
            &mut engine,
            "m-rogue",
            &mallory_seed,
            Command::MemberRegistered(MemberRegisteredCmd {
                member: "mallory".into(),
                session: "mallory".into(),
                pubkey: String::new(),
                sig: String::new(),
                pubkey_fp: fp_of(&mallory_seed),
                roles: vec!["admin".into()],
            }),
        );
        assert!(
            rogue.expect("rogue register refused").contains("權限"),
            "genesis-only bootstrap named"
        );
        // genesis-admin 註冊 alice（admin+planner），alice 註冊 bob（engineer）。
        let genesis_seed = engine.session_seed("genesis-admin").expect("genesis seed");
        let alice_seed = engine.session_seed("alice-sess").expect("alice seed");
        let bob_seed = engine.session_seed("bob-sess").expect("bob seed");
        let g = send_signed(
            &mut engine,
            "m-alice",
            &genesis_seed,
            Command::MemberRegistered(MemberRegisteredCmd {
                member: "alice".into(),
                session: "genesis-admin".into(),
                pubkey: String::new(),
                sig: String::new(),
                pubkey_fp: fp_of(&alice_seed),
                roles: vec!["admin".into(), "planner".into()],
            }),
        );
        assert!(g.is_none(), "genesis registers alice: {g:?}");
        let b = send_signed(
            &mut engine,
            "m-bob",
            &alice_seed,
            Command::MemberRegistered(MemberRegisteredCmd {
                member: "bob".into(),
                session: "alice-sess".into(),
                pubkey: String::new(),
                sig: String::new(),
                pubkey_fp: fp_of(&bob_seed),
                roles: vec!["engineer".into()],
            }),
        );
        assert!(b.is_none(), "admin registers bob: {b:?}");
        // engineer 不得 plan；admin 可以。
        let bob_plan = send_signed(
            &mut engine,
            "p-bob",
            &bob_seed,
            Command::Plan(PlanCmd {
                stage: "sb".into(),
                session: "bob-sess".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "x".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c1".into(),
                    kind: crate::orderdef::ConditionKind::Example { run: "true".into() },
                }],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "src/lib.rs".into(),
                    conditions: vec!["c1".into()],
                }],
                touches: vec!["src/lib.rs".into()],
                ..Default::default()
            }),
        );
        assert!(
            bob_plan.expect("engineer plan refused").contains("權限"),
            "engineer plan refusal named"
        );
        let mut alice_plan = gatekill_plan("p-alice", "s2");
        if let Command::Plan(pc) = &mut alice_plan.command {
            pc.session = "alice-sess".into();
        }
        let ap = send_signed(
            &mut engine,
            "p-alice",
            &alice_seed,
            alice_plan.command.clone(),
        );
        assert!(ap.is_none(), "planner plan admitted: {ap:?}");
        // bob（engineer）可 take alice 的段。
        let offer_cmd = Command::Offer(OfferCmd {
            stage: "s2".into(),
            session: "bob-sess".into(),
            pubkey: String::new(),
            sig: String::new(),
            intent: None,
        });
        let offered = send_signed(&mut engine, "o2", &alice_seed, offer_cmd);
        assert!(offered.is_none(), "planner offers to bob: {offered:?}");
        let bt = send_signed(
            &mut engine,
            "t-bob",
            &bob_seed,
            Command::Take(TakeCmd {
                role: String::new(),
                stage: "s2".into(),
                session: "bob-sess".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        );
        assert!(bt.is_none(), "engineer takes: {bt:?}");
        // genesis 後匿名 plan 被拒。
        let anon = engine.send(gatekill_plan("p-anon", "s9")).unwrap();
        assert!(
            anon.expect("anonymous plan refused post-genesis")
                .contains("權限"),
            "anon refusal named"
        );
        // alice 撤銷 bob：epoch 推進，bob 既有憑證失效。
        let epoch_before = engine.credential_epoch;
        let rv = send_signed(
            &mut engine,
            "m-revoke",
            &alice_seed,
            Command::MemberRevoked(MemberRevokedCmd {
                member: "bob".into(),
                session: "alice-sess".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        );
        assert!(rv.is_none(), "admin revokes bob: {rv:?}");
        assert_eq!(
            engine.credential_epoch,
            epoch_before + 1,
            "revocation advances credential epoch"
        );
        let commit = send_signed(
            &mut engine,
            "c-bob",
            &bob_seed,
            Command::Commit(CommitCmd {
                stage: "s2".into(),
                session: "bob-sess".into(),
                attempt: 1,
                change: "change-1".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        );
        assert!(
            commit
                .expect("revoked credential refused")
                .contains("已失效"),
            "epoch invalidation named"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn injected_journal_syncs_every_batch_before_ack() {
        use std::sync::atomic::{AtomicU64, Ordering};
        struct CountingJournal {
            inner: crate::journal::MemoryJournal,
            appends: std::sync::Arc<AtomicU64>,
            syncs: std::sync::Arc<AtomicU64>,
        }
        impl crate::journal::Journal for CountingJournal {
            fn append(&mut self, payload: &str) -> Result<(), KernelError> {
                self.appends.fetch_add(1, Ordering::SeqCst);
                self.inner.append(payload)
            }
            fn sync(&mut self) -> Result<(), KernelError> {
                self.syncs.fetch_add(1, Ordering::SeqCst);
                self.inner.sync()
            }
            fn read_all(&self) -> String {
                self.inner.read_all()
            }
            fn reset(&mut self) -> Result<(), KernelError> {
                self.inner.reset()
            }
        }
        let dir = tmpdir("crash-seam");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "x\n").unwrap();
        let appends = std::sync::Arc::new(AtomicU64::new(0));
        let syncs = std::sync::Arc::new(AtomicU64::new(0));
        let journal = CountingJournal {
            inner: crate::journal::MemoryJournal::new(),
            appends: appends.clone(),
            syncs: syncs.clone(),
        };
        let mut engine = Engine::open_with_journal(
            &dir.join(".work-system-rust"),
            1_000_000_000,
            Box::new(journal),
        )
        .expect("open with injected journal");
        let planned = engine.send(gatekill_plan("p1", "s1")).unwrap();
        assert!(planned.is_none(), "plan admitted: {planned:?}");
        gatekill_take(&mut engine, "s1", "sess-a");
        let committed = engine
            .send(Job {
                command_id: "c1".into(),
                order: "900".into(),
                command: Command::Commit(CommitCmd {
                    stage: "s1".into(),
                    session: "sess-a".into(),
                    attempt: 1,
                    change: "change-1".into(),
                    pubkey: String::new(),
                    sig: String::new(),
                }),
            })
            .unwrap();
        assert!(committed.is_none(), "commit admitted: {committed:?}");
        assert_eq!(
            appends.load(Ordering::SeqCst),
            4,
            "plan/offer/take/commit each append one batch"
        );
        assert_eq!(
            syncs.load(Ordering::SeqCst),
            4,
            "F1: every drained batch synced before ack (non-key batches included)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn landlock_degrades_getter_reads_counter() {
        let dir = tmpdir("landlock-getter");
        let engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        super::LANDLOCK_DEGRADES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(engine.landlock_degrades(), Engine::landlock_degrade_count());
        assert!(engine.landlock_degrades() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn capability_consumed_blocks_commit_replay() {
        let dir = tmpdir("cap-replay");
        let mut engine = Engine::open_memory(&dir, 1_000_000_000).unwrap();
        let seed = engine.session_seed("alice-sess").expect("alice seed");
        let mut plan = gatekill_plan("p1", "s1");
        if let Command::Plan(pc) = &mut plan.command {
            pc.session = "alice-sess".into();
        }
        assert!(engine.send(plan).unwrap().is_none());
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "alice-sess".into(),
                pubkey: String::new(),
                sig: String::new(),
                intent: None,
            }),
        };
        assert!(engine.send(offer).unwrap().is_none());
        let mut take_cmd = Command::Take(TakeCmd {
            role: String::new(),
            stage: "s1".into(),
            session: "alice-sess".into(),
            attempt: 1,
            pubkey: String::new(),
            sig: String::new(),
            workspace: None,
        });
        apply_command_signature(&seed, "t1", "900", &mut take_cmd);
        let took = engine
            .send(Job {
                command_id: "t1".into(),
                order: "900".into(),
                command: take_cmd,
            })
            .unwrap();
        assert!(took.is_none(), "signed take mints capability: {took:?}");
        let mut commit_cmd = Command::Commit(CommitCmd {
            stage: "s1".into(),
            session: "alice-sess".into(),
            attempt: 1,
            change: "change-1".into(),
            pubkey: String::new(),
            sig: String::new(),
        });
        apply_command_signature(&seed, "c1", "900", &mut commit_cmd);
        let first = engine
            .send(Job {
                command_id: "c1".into(),
                order: "900".into(),
                command: commit_cmd.clone(),
            })
            .unwrap();
        assert!(
            first.is_none(),
            "first commit consumes capability: {first:?}"
        );
        let mut replay_cmd = Command::Commit(CommitCmd {
            stage: "s1".into(),
            session: "alice-sess".into(),
            attempt: 1,
            change: "change-1".into(),
            pubkey: String::new(),
            sig: String::new(),
        });
        apply_command_signature(&seed, "c2", "900", &mut replay_cmd);
        let replay = engine
            .send(Job {
                command_id: "c2".into(),
                order: "900".into(),
                command: replay_cmd,
            })
            .unwrap();
        let refused = replay.expect("capability replay refused");
        assert!(
            refused.contains("已用過"),
            "consumed capability named: {refused}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

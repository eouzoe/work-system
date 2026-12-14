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
const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WireInput {
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub change: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub cause: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub run: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "orderTitle")]
    pub order_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "orderLine")]
    pub order_line: Option<String>,
    #[serde(default)]
    pub conditions: Vec<crate::orderdef::ConditionDef>,
    #[serde(default)]
    pub deliverables: Vec<crate::orderdef::Deliverable>,
    #[serde(default, rename = "changeDefs")]
    pub change_defs: Vec<crate::orderdef::ChangeDef>,
    #[serde(default)]
    pub said: Vec<String>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default, rename = "intentEvent", skip_serializing_if = "Option::is_none")]
    pub intent_event: Option<crate::intent::Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pubkey: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sealed_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commitment: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CapabilityPayload {
    pub attempt: u32,
    #[serde(default)]
    pub epoch: u64,
    #[serde(rename = "expiresAt")]
    pub expires_at: u64,
    pub nonce: String,
    pub order: String,
    #[serde(default)]
    pub pubkey_fp: String,
    pub session: String,
    pub stage: String,
    #[serde(default)]
    pub v: u32,
}

#[derive(Clone, Debug)]
pub struct Capability {
    pub consumed: HashSet<String>,
    pub digest: String,
    pub payload: CapabilityPayload,
    pub deadline: Option<std::time::Instant>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedCap {
    consumed: Vec<String>,
    digest: String,
    payload: CapabilityPayload,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedOrder {
    dedup: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dedup_refused: Vec<(String, String, String)>,
    stages: BTreeMap<String, Task>,
    version: u64,
}

#[derive(Clone, Deserialize)]
struct V1Checkpoint {
    capabilities: Vec<SavedCap>,
    orders: BTreeMap<String, SavedOrder>,
    seq: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct CheckpointFile {
    capabilities: Vec<SavedCap>,
    hash: String,
    orders: BTreeMap<String, SavedOrder>,
    seq: u64,
    v: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    epoch: u32,
    #[serde(default)]
    intent: crate::intent::State,
    #[serde(default)]
    digest: String,
    #[serde(default)]
    sessions: BTreeMap<String, String>,
    #[serde(default)]
    credential_epoch: u64,
    #[serde(default)]
    sealed: Vec<SavedSealed>,
    #[serde(default)]
    baselines: Vec<SavedBaseline>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedBaseline {
    order: String,
    stage: String,
    manifest: BTreeMap<String, crate::snapshot::ManifestEntry>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedSealed {
    order: String,
    stage: String,
    commit: crate::orderdef::SealedCommit,
}

#[derive(Clone, Serialize, Deserialize)]
struct JournalLine {
    v: u32,
    seq: u64,
    prev: String,
    hash: String,
    #[serde(rename = "type")]
    typ: String,
    #[serde(default)]
    order: String,
    #[serde(default)]
    kind: String,
    #[serde(default, rename = "commandId")]
    command_id: String,
    #[serde(default)]
    at: String,
    #[serde(default)]
    input: Option<WireInput>,
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    stage: String,
    #[serde(default)]
    digest: String,
    #[serde(default)]
    payload: Option<CapabilityPayload>,
    #[serde(default, rename = "intentEvent", skip_serializing_if = "Option::is_none")]
    intent_event: Option<crate::intent::Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    epoch: u32,
}

#[derive(Clone, Debug)]
struct DedupEntry {
    outcome: Option<String>,
    stage: Option<String>,
}

struct OrderState {
    dedup: HashMap<String, DedupEntry>,
    dependents: HashMap<String, HashSet<String>>,
    settled_ids: HashSet<String>,
    stamp_line: Option<String>,
    stamp_title: Option<String>,
    stages: BTreeMap<String, Task>,
    version: u64,
    snapshot: Option<std::sync::Arc<BTreeMap<String, Task>>>,
    snapshot_version: u64,
}

impl OrderState {
    fn new() -> Self {
        OrderState {
            dedup: HashMap::new(),
            dependents: HashMap::new(),
            settled_ids: HashSet::new(),
            stamp_line: None,
            stamp_title: None,
            stages: BTreeMap::new(),
            version: 0,
            snapshot: None,
            snapshot_version: 0,
        }
    }
    fn rebuild_indexes(&mut self) {
        self.stamp_title = self.stages.values().find_map(|t| t.order_title.clone());
        self.stamp_line = self.stages.values().find_map(|t| t.order_line.clone());
        self.settled_ids = self
            .stages
            .values()
            .filter(|t| t.state.is_settled())
            .map(|t| t.id.clone())
            .collect();
        self.dependents = HashMap::new();
        for task in self.stages.values() {
            for need in &task.needs {
                self.dependents.entry(need.clone()).or_default().insert(task.id.clone());
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlanCmd {
    pub stage: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub line: String,
    pub run: String,
    pub outcome: String,
    pub needs: Vec<String>,
    pub order_title: Option<String>,
    pub order_line: Option<String>,
    pub conditions: Vec<crate::orderdef::ConditionDef>,
    pub deliverables: Vec<crate::orderdef::Deliverable>,
    pub change_defs: Vec<crate::orderdef::ChangeDef>,
    pub said: Vec<String>,
    pub touches: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct IntentCmd {
    pub event: Box<crate::intent::Event>,
}

#[derive(Clone, Debug, Default)]
pub struct OfferCmd {
    pub stage: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub intent: Option<crate::router::AnomalyInput>,
}

#[derive(Clone, Debug, Default)]
pub struct TakeCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct CommitCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub change: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct RefreshCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct SealCommitCmd {
    pub stage: String,
    pub id: String,
    pub commitment: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug)]
pub struct Proven<T>(T);

impl<T> Proven<T> {
    pub(crate) fn from_proof(value: T) -> Self {
        Self(value)
    }

    pub fn value(&self) -> &T {
        &self.0
    }
}

impl<T: Serialize> Serialize for Proven<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.0.serialize(serializer)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Prove,
    Settle,
    Idle,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Prove => "prove",
            Step::Settle => "settle",
            Step::Idle => "idle",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HandInCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub changes: Vec<Proven<String>>,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct AcceptCmd {
    pub stage: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub sealed: Vec<crate::orderdef::SealedReveal>,
}

#[derive(Clone, Debug, Default)]
pub struct MergeCmd {
    pub stage: String,
    pub commit: String,
}

#[derive(Clone, Debug, Default)]
pub struct ArchiveCmd {
    pub stage: String,
}

#[derive(Clone, Debug, Default)]
pub struct RejectCmd {
    pub stage: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct RepairCmd {
    pub stage: String,
    pub cause: String,
}

#[derive(Clone, Debug, Default)]
pub struct ReleaseCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub reason: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct ExpireCmd {
    pub stage: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct FailMergeCmd {
    pub stage: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct RetractCmd {
    pub stage: String,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Command {
    Plan(PlanCmd),
    Offer(OfferCmd),
    Take(TakeCmd),
    Commit(CommitCmd),
    HandIn(HandInCmd),
    Accept(AcceptCmd),
    Merge(MergeCmd),
    Archive(ArchiveCmd),
    Reject(RejectCmd),
    Repair(RepairCmd),
    Release(ReleaseCmd),
    Refresh(RefreshCmd),
    SealCommit(SealCommitCmd),
    Expire(ExpireCmd),
    FailMerge(FailMergeCmd),
    Retract(RetractCmd),
    Intent(IntentCmd),
}

impl Command {
    pub fn kind(&self) -> &'static str {
        match self {
            Command::Plan(_) => "PlanStage",
            Command::Offer(_) => "OfferStage",
            Command::Take(_) => "TakeStage",
            Command::Commit(_) => "CommitChange",
            Command::HandIn(_) => "HandIn",
            Command::Accept(_) => "AcceptStage",
            Command::Merge(_) => "MergeStage",
            Command::Archive(_) => "ArchiveStage",
            Command::Reject(_) => "RejectStage",
            Command::Repair(_) => "RepairStage",
            Command::Release(_) => "ReleaseStage",
            Command::Refresh(_) => "RefreshCredential",
            Command::SealCommit(_) => "SealCondition",
            Command::Expire(_) => "ExpireStage",
            Command::FailMerge(_) => "FailMerge",
            Command::Retract(_) => "RetractStage",
            Command::Intent(_) => "IntentEvent",
        }
    }
    pub fn stage(&self) -> &str {
        match self {
            Command::Plan(c) => &c.stage,
            Command::Offer(c) => &c.stage,
            Command::Take(c) => &c.stage,
            Command::Commit(c) => &c.stage,
            Command::HandIn(c) => &c.stage,
            Command::Accept(c) => &c.stage,
            Command::Merge(c) => &c.stage,
            Command::Archive(c) => &c.stage,
            Command::Reject(c) => &c.stage,
            Command::Repair(c) => &c.stage,
            Command::Release(c) => &c.stage,
            Command::Refresh(c) => &c.stage,
            Command::SealCommit(c) => &c.stage,
            Command::Expire(c) => &c.stage,
            Command::FailMerge(c) => &c.stage,
            Command::Retract(c) => &c.stage,
            Command::Intent(_) => "",
        }
    }

    pub fn gated_fields(&self) -> Option<(&str, &str, u32, &str)> {
        match self {
            Command::Commit(c) => Some((&c.stage, &c.session, c.attempt, &c.change)),
            Command::HandIn(c) => Some((
                &c.stage,
                &c.session,
                c.attempt,
                c.changes.first().map(|p| p.value().as_str()).unwrap_or(""),
            )),
            Command::Release(c) => Some((&c.stage, &c.session, c.attempt, "")),
            Command::Refresh(c) => Some((&c.stage, &c.session, c.attempt, "")),
            _ => None,
        }
    }

    pub fn to_wire(&self) -> WireInput {
        let mut wire = WireInput {
            stage: self.stage().to_string(),
            ..Default::default()
        };
        match self {
            Command::Plan(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
                wire.line = c.line.clone();
                wire.run = c.run.clone();
                wire.outcome = c.outcome.clone();
                wire.needs = c.needs.clone();
                wire.order_title = c.order_title.clone();
                wire.order_line = c.order_line.clone();
                wire.conditions = c.conditions.clone();
                wire.deliverables = c.deliverables.clone();
                wire.change_defs = c.change_defs.clone();
                wire.said = c.said.clone();
                wire.touches = c.touches.clone();
            }
            Command::Intent(c) => wire.intent_event = Some((*c.event).clone()),
            Command::Accept(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::Offer(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::Take(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.pubkey = c.pubkey.clone();
            }
            Command::Refresh(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.pubkey = c.pubkey.clone();
            }
            Command::SealCommit(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
                wire.sealed_id = c.id.clone();
                wire.commitment = c.commitment.clone();
            }
            Command::Commit(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.change = c.change.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::HandIn(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.pubkey = c.pubkey.clone();
                wire.change = c
                    .changes
                    .iter()
                    .map(|p| p.value().clone())
                    .collect::<Vec<_>>()
                    .join(",");
            }
            Command::Merge(c) => wire.commit = c.commit.clone(),
            Command::Reject(c) => wire.reason = c.reason.clone(),
            Command::Repair(c) => wire.cause = c.cause.clone(),
            Command::Release(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.reason = c.reason.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::Expire(c) => wire.reason = c.reason.clone(),
            Command::FailMerge(c) => wire.reason = c.reason.clone(),
            _ => {}
        }
        wire
    }

    pub fn from_kind_str(kind: &str, wire: WireInput) -> Option<Command> {
        Some(match kind {
            "PlanStage" => Command::Plan(PlanCmd {
                stage: wire.stage,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
                line: wire.line,
                run: wire.run,
                outcome: wire.outcome,
                needs: wire.needs,
                order_title: wire.order_title,
                order_line: wire.order_line,
                conditions: wire.conditions,
                deliverables: wire.deliverables,
                change_defs: wire.change_defs,
                said: wire.said,
                touches: wire.touches,
            }),
            "IntentEvent" => Command::Intent(IntentCmd { event: Box::new(wire.intent_event?) }),
            "OfferStage" => Command::Offer(OfferCmd { stage: wire.stage, session: wire.session, pubkey: wire.pubkey, sig: String::new(), intent: None }),
            "TakeStage" => Command::Take(TakeCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt, pubkey: wire.pubkey, sig: String::new() }),
            "CommitChange" => Command::Commit(CommitCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt, change: wire.change, pubkey: wire.pubkey, sig: String::new() }),
            "RefreshCredential" => Command::Refresh(RefreshCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt, pubkey: wire.pubkey, sig: String::new() }),
            "HandIn" => Command::HandIn(HandInCmd {
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                pubkey: wire.pubkey,
                sig: String::new(),
                changes: if wire.change.is_empty() {
                    Vec::new()
                } else {
                    wire.change.split(',').map(|s| Proven::from_proof(s.to_string())).collect()
                },
            }),
            "AcceptStage" => Command::Accept(AcceptCmd { stage: wire.stage, session: wire.session, pubkey: wire.pubkey, sig: String::new(), sealed: Vec::new() }),
            "SealCondition" => Command::SealCommit(SealCommitCmd { stage: wire.stage, id: wire.sealed_id, commitment: wire.commitment, session: wire.session, pubkey: wire.pubkey, sig: String::new() }),
            "MergeStage" => Command::Merge(MergeCmd { stage: wire.stage, commit: wire.commit }),
            "ArchiveStage" => Command::Archive(ArchiveCmd { stage: wire.stage }),
            "RejectStage" => Command::Reject(RejectCmd { stage: wire.stage, reason: wire.reason }),
            "RepairStage" => Command::Repair(RepairCmd { stage: wire.stage, cause: wire.cause }),
            "ReleaseStage" => Command::Release(ReleaseCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt, reason: wire.reason, pubkey: wire.pubkey, sig: String::new() }),
            "ExpireStage" => Command::Expire(ExpireCmd { stage: wire.stage, reason: wire.reason }),
            "FailMerge" => Command::FailMerge(FailMergeCmd { stage: wire.stage, reason: wire.reason }),
            "RetractStage" => Command::Retract(RetractCmd { stage: wire.stage }),
            _ => return None,
        })
    }
}

pub struct Job {
    pub command_id: String,
    pub command: Command,
    pub order: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailKind {
    Exit,
    Timeout,
    Spawn,
    Condition,
}

impl FailKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FailKind::Exit => "exit",
            FailKind::Timeout => "timeout",
            FailKind::Spawn => "spawn",
            FailKind::Condition => "condition",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProveFailure {
    pub kind: FailKind,
    pub reason: String,
}

struct ProofOutcome {
    passed: bool,
    quality: Option<crate::orderdef::Quality>,
    failure: Option<FailKind>,
    failure_reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PurifyVerdict {
    Pass,
    Violated(Vec<String>),
    NoBaseline,
    ScanFailed(String),
}

impl PurifyVerdict {
    fn refusal(&self) -> Option<String> {
        match self {
            PurifyVerdict::Pass => None,
            PurifyVerdict::Violated(over) => Some(format!("淨化未過，越權變更：{}", over.join("、"))),
            PurifyVerdict::NoBaseline => Some("淨化未過：圍欄已宣告但基線缺席，拒絕證明（先重新接單建立基線）".into()),
            PurifyVerdict::ScanFailed(e) => Some(format!("淨化檢查失敗：無法掃描工作區（{e}）")),
        }
    }
}

pub struct Engine {
    baselines: HashMap<(String, String), BTreeMap<String, crate::snapshot::ManifestEntry>>,
    intent: crate::intent::State,
    broken: Option<KernelError>,
    capabilities: HashMap<String, Capability>,
    checkpoint_every: u64,
    credential_epoch: u64,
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
}

pub fn seq_next(current: u64) -> u64 {
    current + 1
}

pub fn seq_advance(current: u64, record_seq: u64, checkpoint_seq: u64) -> (bool, u64) {
    let skip = record_seq <= checkpoint_seq;
    (skip, if skip { current } else { current.max(record_seq) })
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex_encode(&h.finalize())
}

pub fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let t = text.trim();
    if !t.len().is_multiple_of(2) {
        return Err("hex odd length".to_string());
    }
    let mut out = Vec::with_capacity(t.len() / 2);
    let bytes = t.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = (bytes[i] as char).to_digit(16).ok_or("hex digit")?;
        let lo = (bytes[i + 1] as char).to_digit(16).ok_or("hex digit")?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key any size");
    mac.update(data);
    hex_encode(&mac.finalize().into_bytes())
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn sync_dir(dir: &Path) -> Result<(), KernelError> {
    let f = std::fs::File::open(dir)?;
    f.sync_all()?;
    Ok(())
}

fn read_secret_file(path: &Path) -> Result<Vec<u8>, KernelError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
    if mode != 0o600 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    let text = std::fs::read_to_string(path)?;
    if text.trim().is_empty() {
        return Err(KernelError::SecretCorrupt);
    }
    let bytes = hex_decode(&text).map_err(|_| KernelError::SecretCorrupt)?;
    if bytes.len() != 32 {
        return Err(KernelError::SecretCorrupt);
    }
    Ok(bytes)
}

fn load_or_create_secret(path: &Path) -> Result<Vec<u8>, KernelError> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let lock_path = path.with_extension("lock");
    let lock_file = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(&lock_path)?;
    let fd = lock_file.as_raw_fd();
    loop {
        if unsafe { libc::flock(fd, libc::LOCK_EX) } == 0 {
            break;
        }
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(KernelError::Io(err.into()));
        }
    }
    let result = (|| {
        if path.exists() {
            return read_secret_file(path);
        }
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| KernelError::Io(IoFailure::new(std::io::ErrorKind::Other, format!("getrandom failed: {e}"))))?;
        let encoded = hex_encode(&bytes);
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
            Ok(mut f) => {
                f.write_all(format!("{encoded}\n").as_bytes())?;
                f.sync_all()?;
                if let Some(parent) = path.parent() {
                    sync_dir(parent)?;
                }
                Ok(bytes.to_vec())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                for _ in 0..50 {
                    match read_secret_file(path) {
                        Ok(existing) => return Ok(existing),
                        Err(KernelError::SecretCorrupt) => std::thread::sleep(std::time::Duration::from_millis(10)),
                        Err(e) => return Err(e),
                    }
                }
                Err(KernelError::SecretCorrupt)
            }
            Err(e) => Err(KernelError::Io(e.into())),
        }
    })();
    unsafe {
        libc::flock(fd, libc::LOCK_UN);
    }
    result
}

pub fn ed25519_pubkey_hex_from_seed(seed: &[u8; 32]) -> String {
    hex_encode(&ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes())
}

pub fn ed25519_sign_hex(seed: &[u8; 32], message: &[u8]) -> String {
    use ed25519_dalek::Signer;
    hex_encode(&ed25519_dalek::SigningKey::from_bytes(seed).sign(message).to_bytes())
}

pub fn ed25519_verify_hex(pubkey_hex: &str, message: &[u8], sig_hex: &str) -> bool {
    let Ok(pubkey_bytes) = hex_decode(pubkey_hex) else {
        return false;
    };
    let Ok(pubkey_array) = <[u8; 32]>::try_from(pubkey_bytes.as_slice()) else {
        return false;
    };
    let Ok(verifying) = ed25519_dalek::VerifyingKey::from_bytes(&pubkey_array) else {
        return false;
    };
    let Ok(sig_bytes) = hex_decode(sig_hex) else {
        return false;
    };
    let Ok(sig_array) = <[u8; 64]>::try_from(sig_bytes.as_slice()) else {
        return false;
    };
    verifying.verify_strict(message, &ed25519_dalek::Signature::from_bytes(&sig_array)).is_ok()
}

fn engine_signing_key(secret: &[u8]) -> Option<ed25519_dalek::SigningKey> {
    let seed: [u8; 32] = secret.try_into().ok()?;
    Some(ed25519_dalek::SigningKey::from_bytes(&seed))
}

pub fn command_signing_bytes(command_id: &str, order: &str, command: &Command) -> Vec<u8> {
    let wire = serde_json::to_string(&command.to_wire()).unwrap_or_default();
    let mut signing = format!("ws-cmd-v1|{command_id}|{order}|{}|{wire}", command.kind());
    if let Command::Accept(c) = command
        && !c.sealed.is_empty()
    {
        signing.push_str(&format!("|sealed={}", serde_json::to_string(&c.sealed).unwrap_or_default()));
    }
    signing.into_bytes()
}

pub fn apply_command_signature(seed: &[u8; 32], command_id: &str, order: &str, command: &mut Command) {
    let pubkey = ed25519_pubkey_hex_from_seed(seed);
    match command {
        Command::Plan(c) => c.pubkey = pubkey,
        Command::Offer(c) => c.pubkey = pubkey,
        Command::Take(c) => c.pubkey = pubkey,
        Command::Refresh(c) => c.pubkey = pubkey,
        Command::Commit(c) => c.pubkey = pubkey,
        Command::HandIn(c) => c.pubkey = pubkey,
        Command::Accept(c) => c.pubkey = pubkey,
        Command::Release(c) => c.pubkey = pubkey,
        Command::SealCommit(c) => c.pubkey = pubkey,
        _ => {}
    }
    let sig = ed25519_sign_hex(seed, &command_signing_bytes(command_id, order, command));
    match command {
        Command::Plan(c) => c.sig = sig,
        Command::Offer(c) => c.sig = sig,
        Command::Take(c) => c.sig = sig,
        Command::Refresh(c) => c.sig = sig,
        Command::Commit(c) => c.sig = sig,
        Command::HandIn(c) => c.sig = sig,
        Command::Accept(c) => c.sig = sig,
        Command::Release(c) => c.sig = sig,
        Command::SealCommit(c) => c.sig = sig,
        _ => {}
    }
}

pub fn derive_session_seed(secret: &[u8], session: &str) -> Option<[u8; 32]> {
    if secret.len() != 32 {
        return None;
    }
    let message = format!("ws-session-seed-v1|{session}");
    let hex = hmac_sha256_hex(secret, message.as_bytes());
    let bytes = hex_decode(&hex).ok()?;
    <[u8; 32]>::try_from(bytes.as_slice()).ok()
}

pub fn sealed_commitment(salt: &str, run: &str, bound: i64, metric: &str, direction: &crate::orderdef::Direction) -> String {
    let dir = match direction {
        crate::orderdef::Direction::LowerBetter => "lower_better",
        crate::orderdef::Direction::HigherBetter => "higher_better",
    };
    sha256_hex(format!("ws-sealed-v1|{salt}|{run}|{bound}|{metric}|{dir}").as_bytes())
}

fn command_auth_fields(command: &Command) -> Option<(&str, &str, &str)> {
    match command {
        Command::Plan(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Offer(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Take(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Refresh(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Commit(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::HandIn(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Accept(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Release(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::SealCommit(c) => Some((&c.session, &c.pubkey, &c.sig)),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn journal_line_sparse(v: u32, seq: u64, prev: &str, typ: &str, order: &str, kind: &str, command_id: &str, at: &str, stage: &str, digest: &str) -> Result<JournalLine, KernelError> {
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

#[derive(serde::Serialize, serde::Deserialize)]
struct LegacyCheckpointProbe<'a> {
    capabilities: &'a serde_json::value::RawValue,
    hash: &'a str,
    orders: &'a serde_json::value::RawValue,
    seq: u64,
    v: u32,
    intent: &'a serde_json::value::RawValue,
    digest: &'a str,
}

fn legacy_checkpoint_digest_ok(raw: &str, stored_digest: &str) -> bool {
    let Ok(parsed) = serde_json::from_str::<LegacyCheckpointProbe>(raw) else {
        return false;
    };
    let probe = LegacyCheckpointProbe {
        capabilities: parsed.capabilities,
        hash: parsed.hash,
        orders: parsed.orders,
        seq: parsed.seq,
        v: parsed.v,
        intent: parsed.intent,
        digest: "",
    };
    let body = serde_json::to_string(&probe).unwrap_or_default();
    sha256_hex(body.as_bytes()) == stored_digest
}

fn record_hash(line: &JournalLine) -> String {
    let mut probe = line.clone();
    probe.hash = String::new();
    sha256_hex(serde_json::to_string(&probe).unwrap_or_default().as_bytes())
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn epoch_key(secret: &[u8], epoch: u32) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"work-system/journal-chain/v3");
    h.update(secret);
    h.update(epoch.to_le_bytes());
    h.finalize().into()
}

fn hash_v3(line: &JournalLine, key: &[u8; 32]) -> String {
    let mut probe = line.clone();
    probe.hash = String::new();
    let json = serde_json::to_string(&probe).unwrap_or_default();
    let mut material = Vec::with_capacity(32 + 8 + line.prev.len() + json.len());
    material.extend_from_slice(key);
    material.extend_from_slice(&line.seq.to_le_bytes());
    material.extend_from_slice(line.prev.as_bytes());
    material.extend_from_slice(json.as_bytes());
    sha256_hex(&material)
}

fn epoch_in_ring(current: u32, epoch: u32) -> bool {
    epoch == current || (current > 0 && epoch == current - 1)
}

pub fn parse_iso_ms(s: &str) -> u64 {
    use time::format_description::well_known::Rfc3339;
    use time::OffsetDateTime;
    OffsetDateTime::parse(s, &Rfc3339)
        .map(|d| (d.unix_timestamp_nanos() / 1_000_000).max(0) as u64)
        .unwrap_or(0)
}

fn now_iso() -> String {
    use time::format_description::well_known::Rfc3339;
    use time::OffsetDateTime;
    OffsetDateTime::now_utc().format(&Rfc3339).unwrap_or_default()
}

impl Engine {
    pub fn open(dir: &Path, checkpoint_every: u64) -> Result<Engine, KernelError> {
        Self::open_inner(dir, checkpoint_every, None)
    }

    pub fn open_with_workspace(dir: &Path, checkpoint_every: u64, workspace_root: PathBuf) -> Result<Engine, KernelError> {
        Self::open_inner(dir, checkpoint_every, Some(workspace_root))
    }

    fn absolutize_engine_dir_with(dir: &Path, cwd: Option<&Path>, exe_dir: Option<&Path>) -> PathBuf {
        if dir.is_absolute() {
            return dir.to_path_buf();
        }
        if let Some(cwd) = cwd {
            return cwd.join(dir);
        }
        if let Some(exe_dir) = exe_dir {
            return exe_dir.join(dir);
        }
        dir.to_path_buf()
    }

    fn absolutized_engine_dir(dir: &Path) -> PathBuf {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|x| x.to_path_buf()));
        Self::absolutize_engine_dir_with(dir, std::env::current_dir().ok().as_deref(), exe_dir.as_deref())
    }

    fn open_inner(dir: &Path, checkpoint_every: u64, workspace_root: Option<PathBuf>) -> Result<Engine, KernelError> {
        let dir_buf = Self::absolutized_engine_dir(dir);
        let dir: &Path = &dir_buf;
        std::fs::create_dir_all(dir)?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let secret_path = dir.join("secret");
        let secret_bytes = load_or_create_secret(&secret_path)?;
        let has_segments = std::fs::read_dir(dir)
            .map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("seg-")))
            .unwrap_or(false);
        let journal_path = dir.join("journal.log");
        let journal: Option<Box<dyn crate::journal::Journal>> = if has_segments {
            Some(Box::new(crate::journal::MmapJournal::open(dir)?))
        } else {
            Some(Box::new(crate::journal::FileJournal::open(&journal_path)?))
        };
        let mut engine = Engine {
            baselines: HashMap::new(),
            intent: crate::intent::State::default(),
            broken: None,
            capabilities: HashMap::new(),
            checkpoint_every,
            credential_epoch: 0,
            dir: dir.to_path_buf(),
            journal,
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
            sync_key_nodes: true,
            epoch: 0,
            prove_error: None,
            workspace: workspace_root.unwrap_or_else(|| {
                if dir.file_name().map(|n| n == ".work-system-rust").unwrap_or(false) {
                    dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.to_path_buf())
                } else {
                    dir.to_path_buf()
                }
            }),
            proving: HashSet::new(),
        };
        engine.recover()?;
        Ok(engine)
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
            intent: crate::intent::State::default(),
            broken: None,
            capabilities: HashMap::new(),
            checkpoint_every,
            credential_epoch: 0,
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
        };
        engine.recover()?;
        Ok(engine)
    }

    fn order_state(&mut self, order: &str) -> &mut OrderState {
        self.orders.entry(order.to_string()).or_insert_with(OrderState::new)
    }

    fn journal_text(&self) -> String {
        if let Some(journal) = &self.journal {
            journal.read_all()
        } else {
            std::fs::read_to_string(self.dir.join("journal.log")).unwrap_or_default()
        }
    }

    fn replay_journal(&mut self, text: &str, checkpoint_seq: u64) -> Result<(), KernelError> {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        for (i, raw) in lines.iter().enumerate() {
            let value: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(_) => {
                    if i + 1 == lines.len() {
                        break;
                    }
                    return Err(KernelError::JournalCorrupt { line: i + 1, detail: "unparseable record".to_string() });
                }
            };
            let version = value.get("v").and_then(|v| v.as_u64()).unwrap_or(1);
            if version == 1 {
                let seq = value.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
                let (skip, next) = seq_advance(self.seq, seq, checkpoint_seq);
                if skip {
                    continue;
                }
                self.seq = next;
                let typ = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
                let order = value.get("order").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if typ == "credential" {
                    let payload: CapabilityPayload = serde_json::from_value(value.get("payload").cloned().unwrap_or(serde_json::Value::Null))
                        .map_err(|e| KernelError::JournalCorrupt { line: i + 1, detail: format!("v1 credential corrupt: {e}") })?;
                    let stage = value.get("stage").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let digest = value.get("digest").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let key = format!("{}:{}", order, stage);
                    self.capabilities.insert(key, Capability { consumed: HashSet::new(), digest, payload, deadline: None });
                } else {
                    let kind = value.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let command_id = value.get("commandId").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let at = value.get("at").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let input: WireInput = value
                        .get("input")
                        .map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
                        .unwrap_or_default();
                    let command = Command::from_kind_str(&kind, input.clone())
                        .ok_or_else(|| KernelError::Refusal(Refusal::UnknownCommand { kind: kind.clone() }))?;
                    let state = self.order_state(&order);
                    Self::apply_fold(state, &command, &at).map_err(KernelError::Refusal)?;
                    state.version += 1;
                    state.dedup.insert(command_id, DedupEntry { outcome: None, stage: Some(command.stage().to_string()) });
                    if matches!(kind.as_str(), "CommitChange" | "HandIn" | "ReleaseStage") {
                        let key = format!("{}:{}", order, input.stage);
                        if let Some(cap) = self.capabilities.get_mut(&key) {
                            cap.consumed.insert(format!("{}:{}", kind, input.change));
                        }
                    }
                }
                continue;
            }
            if version != 2 && version != 3 {
                return Err(KernelError::UnsupportedVersion { version });
            }
            let record: JournalLine = serde_json::from_value(value).map_err(|e| KernelError::JournalCorrupt { line: i + 1, detail: e.to_string() })?;
            let (skip, next) = seq_advance(self.seq, record.seq, checkpoint_seq);
            if skip {
                continue;
            }
            if record.v >= 3 && !epoch_in_ring(self.epoch, record.epoch) {
                return Err(KernelError::UnverifiableEpoch { epoch: record.epoch });
            }
            if record.prev != self.last_hash || record.hash != self.hash_for(&record) {
                return Err(KernelError::HashChainBroken { seq: record.seq });
            }
            self.last_hash = record.hash.clone();
            self.seq = next;
            if record.typ == "sealed_commit" {
                self.sealed.insert(
                    (record.order.clone(), record.stage.clone(), record.kind.clone()),
                    crate::orderdef::SealedCommit { id: record.kind.clone(), commitment: record.digest.clone(), judge_fp: record.command_id.clone(), executed: false },
                );
            } else if record.typ == "session_registered" {
                if !record.order.is_empty() && !record.digest.is_empty() {
                    self.sessions.insert(record.order.clone(), record.digest.clone());
                }
            } else if record.typ == "intent" {
                let event = record.intent_event.clone().ok_or_else(|| {
                    KernelError::JournalCorrupt { line: i + 1, detail: "intent record without event".to_string() }
                })?;
                crate::intent::apply(&mut self.intent, &event).map_err(|r| KernelError::JournalCorrupt {
                    line: i + 1,
                    detail: format!("intent replay refused: {}", r.render()),
                })?;
            } else if record.typ == "quality" {
                let quality = record.quality.clone().ok_or_else(|| {
                    KernelError::JournalCorrupt { line: i + 1, detail: "quality record without quality".to_string() }
                })?;
                if !quality.sig.is_empty() && !self.quality_sig_valid(&record.order, &record.stage, record.seq, &quality) {
                    return Err(KernelError::JournalCorrupt { line: i + 1, detail: "quality signature mismatch".to_string() });
                }
                let sealed_done: Vec<String> = quality.evidence.iter().filter(|(_, stamp)| stamp.origin == "sealed").map(|(id, _)| id.clone()).collect();
                let state = self.order_state(&record.order);
                if let Some(task) = state.stages.get_mut(&record.stage) {
                    let mut registry = task.metric_dirs.clone();
                    registry.extend(quality.metric_dirs.iter().map(|(k, v)| (k.clone(), *v)));
                    let dirs = Self::ratchet_dirs(&task.conditions, &registry, None);
                    let mut joined = crate::orderdef::Quality::default();
                    for base in [&task.best_quality, &task.prev_quality, &task.quality].into_iter().flatten() {
                        joined = crate::orderdef::ratchet_join(&joined, base, &dirs);
                    }
                    joined = crate::orderdef::ratchet_join(&joined, &quality, &dirs);
                    task.best_quality = Some(joined);
                    task.metric_dirs = registry;
                    task.prev_quality = task.quality.take();
                    task.quality = Some(quality);
                }
                state.version += 1;
                for sealed_id in sealed_done {
                    if let Some(commit) = self.sealed.get_mut(&(record.order.clone(), record.stage.clone(), sealed_id)) {
                        commit.executed = true;
                    }
                }
            } else if record.typ == "credential" {
                let payload = record.payload.ok_or_else(|| KernelError::JournalCorrupt { line: i + 1, detail: "credential without payload".to_string() })?;
                if payload.v == 2 && !self.credential_sig_valid(&payload, &record.digest) {
                    return Err(KernelError::JournalCorrupt { line: i + 1, detail: "credential signature mismatch".to_string() });
                }
                let key = format!("{}:{}", record.order, record.stage);
                self.capabilities.insert(key, Capability { consumed: HashSet::new(), digest: record.digest.clone(), payload, deadline: None });
            } else {
                let input = record.input.clone().unwrap_or_default();
                let command = Command::from_kind_str(&record.kind, input.clone())
                    .ok_or_else(|| KernelError::Refusal(Refusal::UnknownCommand { kind: record.kind.clone() }))?;
                let state = self.order_state(&record.order);
                Self::apply_fold(state, &command, &record.at).map_err(KernelError::Refusal)?;
                state.version += 1;
                let replay_stage = command.stage().to_string();
                state.dedup.insert(record.command_id.clone(), DedupEntry { outcome: None, stage: Some(replay_stage) });
                if matches!(record.kind.as_str(), "CommitChange" | "HandIn" | "ReleaseStage") {
                    let key = format!("{}:{}", record.order, input.stage);
                    if let Some(cap) = self.capabilities.get_mut(&key) {
                        cap.consumed.insert(format!("{}:{}", record.kind, input.change));
                    }
                }
            }
        }
        Ok(())
    }

    fn recover(&mut self) -> Result<(), KernelError> {
        let text = self.journal_text();
        self.recover_from(&text)
    }

    fn journal_max_epoch(journal_text: &str) -> u64 {
        journal_text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v.get("payload")?.get("epoch")?.as_u64())
            .max()
            .unwrap_or(0)
    }

    fn recover_from(&mut self, journal_text: &str) -> Result<(), KernelError> {
        let journal_epoch_max = Self::journal_max_epoch(journal_text);
        let mut checkpoint_seq = 0u64;
        let cp_path = self.dir.join("checkpoint.json");
        if cp_path.exists() {
            let text = std::fs::read_to_string(&cp_path)?;
            let peek: serde_json::Value = serde_json::from_str(&text).map_err(|e| KernelError::Io(IoFailure::message(format!("checkpoint corrupt: {e}"))))?;
            if peek.get("v").is_none() {
                let v1: V1Checkpoint = serde_json::from_value(peek).map_err(|e| KernelError::Io(IoFailure::message(format!("checkpoint v1 corrupt: {e}"))))?;
                checkpoint_seq = v1.seq;
                self.seq = v1.seq;
                for (order, saved) in v1.orders {
                    let mut state = OrderState::new();
                    state.dedup = saved.dedup.into_iter().map(|k| (k, DedupEntry { outcome: None, stage: None })).collect();
                    for (id, reason, stage) in saved.dedup_refused {
                        state.dedup.insert(id, DedupEntry { outcome: Some(reason), stage: if stage.is_empty() { None } else { Some(stage) } });
                    }
                    state.stages = saved.stages;
                    state.version = saved.version;
                    state.rebuild_indexes();
                    self.orders.insert(order, state);
                }
                for saved in v1.capabilities {
                    let key = format!("{}:{}", saved.payload.order, saved.payload.stage);
                    self.capabilities.insert(key, Capability { consumed: saved.consumed.into_iter().collect(), digest: saved.digest, payload: saved.payload, deadline: None });
                }
                let cp_done = true;
                if cp_done {
                    self.replay_journal(journal_text, checkpoint_seq)?;
                    self.credential_epoch = self.credential_epoch.max(journal_epoch_max);
                    for state in self.orders.values_mut() {
                        state.rebuild_indexes();
                    }
                    return Ok(());
                }
            }
            let cp: CheckpointFile = serde_json::from_str(&text).map_err(|e| KernelError::Io(IoFailure::message(format!("checkpoint corrupt: {e}"))))?;
            if cp.v != 2 {
                return Err(KernelError::UnsupportedVersion { version: u64::from(cp.v) });
            }
            if cp.digest.is_empty() {
                return Err(KernelError::Checkpoint(IoFailure::message("checkpoint digest missing".to_string())));
            }
            {
                let mut probe = cp.clone();
                probe.digest = String::new();
                let expect = sha256_hex(
                    serde_json::to_string(&probe)
                        .map_err(|e| KernelError::Io(IoFailure::message(format!("checkpoint digest compute: {e}"))))?
                        .as_bytes(),
                );
                if expect != cp.digest {
                    let legacy_ok = cp.baselines.is_empty()
                        && cp.sessions.is_empty()
                        && cp.credential_epoch == 0
                        && cp.sealed.is_empty()
                        && legacy_checkpoint_digest_ok(&text, &cp.digest);
                    if !legacy_ok {
                        return Err(KernelError::Checkpoint(IoFailure::message("checkpoint digest mismatch".to_string())));
                    }
                }
            }
            if cp.credential_epoch < journal_epoch_max {
                return Err(KernelError::Checkpoint(IoFailure::message(format!(
                    "checkpoint epoch rollback refused: checkpoint epoch {} below journal epoch {}",
                    cp.credential_epoch, journal_epoch_max
                ))));
            }
            for (order_id, saved) in &cp.orders {
                for task in saved.stages.values() {
                    for quality in [&task.quality, &task.prev_quality, &task.best_quality].into_iter().flatten() {
                        if !quality.sig.is_empty() && !self.quality_sig_valid(order_id, &task.id, quality.seq, quality) {
                            return Err(KernelError::Checkpoint(IoFailure::message("checkpoint quality signature mismatch".to_string())));
                        }
                    }
                }
            }
            checkpoint_seq = cp.seq;
            self.seq = cp.seq;
            self.last_hash = cp.hash.clone();
            self.epoch = cp.epoch;
            self.intent = cp.intent.clone();
            self.sessions = cp.sessions.clone();
            self.credential_epoch = cp.credential_epoch;
            for saved in &cp.sealed {
                self.sealed.insert((saved.order.clone(), saved.stage.clone(), saved.commit.id.clone()), saved.commit.clone());
            }
            for saved in &cp.baselines {
                self.baselines.insert((saved.order.clone(), saved.stage.clone()), saved.manifest.clone());
            }
            for (order, saved) in cp.orders {
                let mut state = OrderState::new();
                let mut dedup = HashMap::new();
                for key in saved.dedup {
                    dedup.insert(key, DedupEntry { outcome: None, stage: None });
                }
                for (id, reason, stage) in saved.dedup_refused {
                    dedup.insert(id, DedupEntry { outcome: Some(reason), stage: if stage.is_empty() { None } else { Some(stage) } });
                }
                state.dedup = dedup;
                state.stages = saved.stages;
                state.version = saved.version;
                state.rebuild_indexes();
                self.orders.insert(order, state);
            }
            for saved in cp.capabilities {
                let key = format!("{}:{}", saved.payload.order, saved.payload.stage);
                self.capabilities.insert(
                    key,
                    Capability {
                        consumed: saved.consumed.into_iter().collect(),
                        digest: saved.digest,
                        payload: saved.payload,
                        deadline: None,
                    },
                );
            }
        }
        self.replay_journal(journal_text, checkpoint_seq)?;
        self.credential_epoch = self.credential_epoch.max(journal_epoch_max);
        for state in self.orders.values_mut() {
            state.rebuild_indexes();
        }
        Ok(())
    }

    fn blank(dir: &Path) -> Engine {
        Engine {
            baselines: HashMap::new(),
            intent: crate::intent::State::default(),
            broken: None,
            capabilities: HashMap::new(),
            checkpoint_every: 0,
            credential_epoch: 0,
            dir: dir.to_path_buf(),
            journal: None,
            jobs: VecDeque::new(),
            last_hash: ZERO_HASH.to_string(),
            orders: HashMap::new(),
            pending: Vec::new(),
            secret_bytes: Vec::new(),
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
        }
    }

    pub fn verify_replay(&self, order: &str) -> Result<Option<String>, KernelError> {
        let text = self.journal_text();
        let mut scratch = Self::blank(&self.dir);
        scratch.secret_bytes = self.secret_bytes.clone();
        scratch.credential_epoch = self.credential_epoch;
        scratch.recover_from(&text)?;
        match (self.orders.get(order), scratch.orders.get(order)) {
            (None, None) => Ok(None),
            (Some(cur), Some(rep)) => {
                if cur.stages.len() != rep.stages.len() {
                    return Ok(Some(format!("{order} 重放後的段數不一致")));
                }
                for (id, task) in &cur.stages {
                    let agrees = matches!(
                        rep.stages.get(id),
                        Some(rt) if rt.state == task.state
                            && rt.changes == task.changes
                            && rt.owner == task.owner
                            && rt.attempt == task.attempt
                    );
                    if !agrees {
                        return Ok(Some(format!("{order}:{id} 重放後的狀態不一致")));
                    }
                }
                Ok(None)
            }
            _ => Ok(Some(format!("{order} 重放後訂單消失"))),
        }
    }

    fn hash_for(&self, line: &JournalLine) -> String {
        if line.v >= 3 {
            hash_v3(line, &epoch_key(&self.secret_bytes, line.epoch))
        } else {
            record_hash(line)
        }
    }

    pub fn migrate_journal(dir: &Path) -> Result<usize, KernelError> {
        let engine = Engine::open(dir, u64::MAX)?;
        let text = engine.journal_text();
        let epoch = engine.epoch;
        let mut stamped: Vec<JournalLine> = Vec::new();
        let mut prev = ZERO_HASH.to_string();
        for raw in text.lines().filter(|l| !l.trim().is_empty()) {
            let value: serde_json::Value = serde_json::from_str(raw)
                .map_err(|e| KernelError::JournalCorrupt { line: 0, detail: format!("migrate parse: {e}") })?;
            let version = value.get("v").and_then(|v| v.as_u64()).unwrap_or(1);
            let mut line: JournalLine = if version == 1 {
                let input: WireInput = value
                    .get("input")
                    .map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
                    .unwrap_or_default();
                JournalLine {
                    v: 3,
                    seq: value.get("seq").and_then(|v| v.as_u64()).unwrap_or(0),
                    prev: prev.clone(),
                    hash: String::new(),
                    typ: value.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    order: value.get("order").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    kind: value.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    command_id: value.get("commandId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    at: value.get("at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    input: Some(input),
                    outcome: None,
                    stage: value.get("stage").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    digest: value.get("digest").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    payload: value.get("payload").and_then(|p| serde_json::from_value(p.clone()).ok()),
                    intent_event: None,
                    quality: None,
                    epoch,
                }
            } else {
                let mut l: JournalLine = serde_json::from_value(value)
                    .map_err(|e| KernelError::JournalCorrupt { line: 0, detail: format!("migrate record: {e}") })?;
                l.v = 3;
                l.epoch = epoch;
                l.prev = prev.clone();
                l.hash = String::new();
                l
            };
            line.hash = engine.hash_for(&line);
            prev = line.hash.clone();
            stamped.push(line);
        }
        let count = stamped.len();
        drop(engine);
        let archive = dir.join(".migrated-v2");
        if archive.exists() {
            return Err(KernelError::Io(IoFailure::message("migration archive already exists".to_string())));
        }
        let mut moved = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                if entry.file_name().to_string_lossy().starts_with("seg-") {
                    moved.push(entry.path());
                }
            }
        }
        if !moved.is_empty() {
            std::fs::create_dir_all(&archive)?;
            for p in &moved {
                let name = p.file_name().unwrap_or_default();
                std::fs::rename(p, archive.join(name))?;
            }
        }
        let body = stamped.iter().map(|l| serde_json::to_string(l).unwrap_or_default()).collect::<Vec<_>>().join("\n");
        let tmp = dir.join("journal.log.tmp");
        std::fs::write(&tmp, format!("{body}\n"))?;
        std::fs::rename(&tmp, dir.join("journal.log"))?;
        sync_dir(dir)?;
        let mut engine = Engine::open(dir, u64::MAX)?;
        engine.checkpoint()?;
        Ok(count)
    }

    pub fn engine_pubkey_hex(&self) -> String {
        match engine_signing_key(&self.secret_bytes) {
            Some(key) => hex_encode(&key.verifying_key().to_bytes()),
            None => String::new(),
        }
    }

    fn mint_capability(&self, order: &str, stage: &str, session: &str, attempt: u32, at: &str, pubkey_fp: &str) -> Capability {
        let nonce = {
            let mut nb = [0u8; 16];
            getrandom::fill(&mut nb).expect("getrandom nonce");
            hex_encode(&nb)
        };
        if pubkey_fp.is_empty() {
            let payload = CapabilityPayload {
                attempt,
                epoch: 0,
                expires_at: parse_iso_ms(at) + 7 * 24 * 60 * 60 * 1000,
                nonce,
                order: order.to_string(),
                pubkey_fp: String::new(),
                session: session.to_string(),
                stage: stage.to_string(),
                v: 0,
            };
            let digest = self.capability_digest(&payload);
            return Capability {
                consumed: HashSet::new(),
                digest,
                payload,
                deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(7 * 24 * 60 * 60)),
            };
        }
        let payload = CapabilityPayload {
            attempt,
            epoch: self.credential_epoch,
            expires_at: parse_iso_ms(at) + 4 * 60 * 60 * 1000,
            nonce,
            order: order.to_string(),
            pubkey_fp: pubkey_fp.to_string(),
            session: session.to_string(),
            stage: stage.to_string(),
            v: 2,
        };
        let digest = self.credential_signature(&payload).unwrap_or_default();
        Capability {
            consumed: HashSet::new(),
            digest,
            payload,
            deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(4 * 60 * 60)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mint_credential_for_test(&self, order: &str, stage: &str, session: &str, attempt: u32, pubkey_fp: &str, expires_at_ms: u64, mono_expired: bool) -> Capability {
        let mut cap = self.mint_capability(order, stage, session, attempt, "1970-01-01T00:00:00.000Z", pubkey_fp);
        cap.payload.expires_at = expires_at_ms;
        cap.digest = if cap.payload.v == 2 {
            self.credential_signature(&cap.payload).unwrap_or_default()
        } else {
            self.capability_digest(&cap.payload)
        };
        cap.deadline = if mono_expired {
            Some(std::time::Instant::now())
        } else {
            None
        };
        cap
    }

    pub fn install_credential_for_test(&mut self, cap: Capability) {
        let key = format!("{}:{}", cap.payload.order, cap.payload.stage);
        self.capabilities.insert(key, cap);
    }

    fn credential_signature(&self, payload: &CapabilityPayload) -> Option<String> {
        use ed25519_dalek::Signer;
        let key = engine_signing_key(&self.secret_bytes)?;
        let body = serde_json::to_string(payload).unwrap_or_default();
        let message = format!("ws-credential-v2|{body}");
        Some(hex_encode(&key.sign(message.as_bytes()).to_bytes()))
    }

    fn credential_sig_valid(&self, payload: &CapabilityPayload, digest: &str) -> bool {
        if payload.v == 2 {
            let Some(key) = engine_signing_key(&self.secret_bytes) else {
                return false;
            };
            let pubkey = hex_encode(&key.verifying_key().to_bytes());
            let body = serde_json::to_string(payload).unwrap_or_default();
            let message = format!("ws-credential-v2|{body}");
            return ed25519_verify_hex(&pubkey, message.as_bytes(), digest);
        }
        ct_eq(self.capability_digest(payload).as_bytes(), digest.as_bytes())
    }

    fn capability_digest(&self, payload: &CapabilityPayload) -> String {
        let body = serde_json::json!({
            "attempt": payload.attempt,
            "expiresAt": payload.expires_at,
            "nonce": payload.nonce,
            "order": payload.order,
            "session": payload.session,
            "stage": payload.stage,
        })
        .to_string();
        hmac_sha256_hex(&self.secret_bytes, body.as_bytes())
    }

    #[allow(clippy::too_many_arguments)]
    fn capability_refusal(&self, order: &str, stage: &str, session: &str, attempt: u32, kind: &str, change: &str, at: &str, caller_fp: &str) -> Option<String> {
        let key = format!("{}:{}", order, stage);
        let cap = match self.capabilities.get(&key) {
            Some(cap) => cap,
            None => return Some(format!("段 {order}/{stage} 沒有憑證：先 take 拿下這一段，憑證會在拿的時候簽發")),
        };
        let p = &cap.payload;
        if !self.credential_sig_valid(p, &cap.digest) {
            return Some(format!("段 {order}/{stage} 的憑證驗證失敗（簽名不符），重拿這一段"));
        }
        if p.v == 2 && p.epoch != self.credential_epoch {
            return Some(format!("段 {order}/{stage} 的憑證已失效（epoch 不符），重拿這一段"));
        }
        if p.order != order || p.stage != stage || p.attempt != attempt || p.session != session {
            return Some(format!(
                "段憑證不屬於此會話（憑證是 {} 第 {} 次拿 {}/{} 時簽發的）",
                p.session, p.attempt, p.order, p.stage
            ));
        }
        if p.v == 2 && (!caller_fp.is_empty() || !p.pubkey_fp.is_empty()) && p.pubkey_fp != caller_fp {
            return Some(format!(
                "段憑證不屬於此會話（憑證是 {} 第 {} 次拿 {}/{} 時簽發的）",
                p.session, p.attempt, p.order, p.stage
            ));
        }
        let wall_expired = p.expires_at <= parse_iso_ms(at);
        let mono_expired = cap.deadline.map(|d| std::time::Instant::now() >= d).unwrap_or(false);
        if wall_expired || mono_expired {
            return Some("段憑證已過期，重拿這一段".to_string());
        }
        if cap.consumed.contains(&format!("{}:{}", kind, change)) {
            return Some(format!("段憑證已用過（{kind}），不能重複送，重拿這一段"));
        }
        None
    }

    fn next_seq(&mut self) -> u64 {
        self.seq = seq_next(self.seq);
        self.seq
    }

    pub fn register_session_signer(&mut self, session: &str, seed: [u8; 32]) {
        self.session_signers.insert(session.to_string(), seed);
    }

    pub fn session_seed(&self, session: &str) -> Option<[u8; 32]> {
        self.session_signers.get(session).copied().or_else(|| derive_session_seed(&self.secret_bytes, session))
    }

    fn sign_with_session_seed(&self, session: &str, command_id: &str, order: &str, command: &mut Command) {
        if (self.sessions.contains_key(session) || self.session_signers.contains_key(session))
            && let Some(seed) = self.session_seed(session)
        {
            apply_command_signature(&seed, command_id, order, command);
        }
    }

    fn register_session(&mut self, session: &str, pubkey: &str) -> Result<(), KernelError> {
        if session.is_empty() || pubkey.is_empty() || self.sessions.get(session).map(|v| v.as_str()) == Some(pubkey) {
            return Ok(());
        }
        if self.sessions.contains_key(session) {
            return Err(KernelError::Io(IoFailure::message(format!("session {session} already registered with a different pubkey"))));
        }
        self.next_seq();
        let mut line = journal_line_sparse(2, self.seq, &self.last_hash.clone(), "session_registered", session, "", "", "", "", pubkey)?;
        line.hash = record_hash(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(serde_json::to_string(&line).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?);
        self.since_checkpoint += 1;
        self.sessions.insert(session.to_string(), pubkey.to_string());
        Ok(())
    }

    fn verify_command_signature(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        let Some((session, carried_pubkey, sig)) = command_auth_fields(&job.command) else {
            return Ok(None);
        };
        let stage = job.command.stage().to_string();
        let session = session.to_string();
        let carried_pubkey = carried_pubkey.to_string();
        let sig = sig.to_string();
        if matches!(job.command, Command::Accept(_) | Command::SealCommit(_)) && (sig.is_empty() || session.is_empty()) {
            let refusal = Refusal::MissingSignature { stage };
            let rendered = refusal.render();
            return Ok(Some(rendered));
        }
        if matches!(job.command, Command::Plan(_) | Command::Offer(_)) && sig.is_empty() && carried_pubkey.is_empty() {
            return Ok(None);
        }
        if session.is_empty() && carried_pubkey.is_empty() && sig.is_empty() {
            return Ok(None);
        }
        let registered = self.sessions.get(&session).cloned();
        if sig.is_empty() {
            if registered.is_some() || !carried_pubkey.is_empty() {
                let refusal = Refusal::MissingSignature { stage };
                let rendered = refusal.render();
                return Ok(Some(rendered));
            }
            return Ok(None);
        }
        let candidate = registered.clone().unwrap_or_else(|| carried_pubkey.clone());
        if candidate.is_empty() || !ed25519_verify_hex(&candidate, &command_signing_bytes(&job.command_id, &job.order, &job.command), &sig) {
            let refusal = Refusal::SignatureFailed { stage };
            let rendered = refusal.render();
            return Ok(Some(rendered));
        }
        if registered.is_none() {
            let capability_bound = matches!(job.command, Command::Commit(_) | Command::HandIn(_) | Command::Release(_) | Command::Refresh(_));
            let registrable = match &job.command {
                Command::Plan(_) | Command::Offer(_) => false,
                Command::Commit(_) | Command::HandIn(_) | Command::Release(_) | Command::Refresh(_) => {
                    let key = format!("{}:{}", job.order, stage);
                    matches!(self.capabilities.get(&key), Some(cap) if cap.payload.v == 2 && cap.payload.pubkey_fp == candidate)
                }
                _ => true,
            };
            if capability_bound && !registrable {
                let refusal = Refusal::SignatureFailed { stage };
                let rendered = refusal.render();
                return Ok(Some(rendered));
            }
            if registrable {
                self.register_session(&session, &candidate)?;
            }
        }
        Ok(None)
    }

    fn quality_signing_bytes(order: &str, stage: &str, seq: u64, quality: &crate::orderdef::Quality) -> Vec<u8> {
        let mut probe = quality.clone();
        probe.sig = String::new();
        let body = serde_json::to_string(&probe).unwrap_or_default();
        format!("ws-quality-v1|{order}|{stage}|{seq}|{body}").into_bytes()
    }

    fn quality_signature(&self, order: &str, stage: &str, seq: u64, quality: &crate::orderdef::Quality) -> Option<String> {
        use ed25519_dalek::Signer;
        let key = engine_signing_key(&self.secret_bytes)?;
        Some(hex_encode(&key.sign(&Self::quality_signing_bytes(order, stage, seq, quality)).to_bytes()))
    }

    fn quality_sig_valid(&self, order: &str, stage: &str, seq: u64, quality: &crate::orderdef::Quality) -> bool {
        if quality.sig.is_empty() {
            return true;
        }
        let Some(key) = engine_signing_key(&self.secret_bytes) else {
            return false;
        };
        let pubkey = hex_encode(&key.verifying_key().to_bytes());
        ed25519_verify_hex(&pubkey, &Self::quality_signing_bytes(order, stage, seq, quality), &quality.sig)
    }

    fn execute_sealed(&mut self, order: &str, stage: &str, accepter_fp: &str, reveals: &[crate::orderdef::SealedReveal]) -> Result<Option<String>, KernelError> {
        let pending: Vec<crate::orderdef::SealedCommit> = self
            .sealed
            .iter()
            .filter(|((o, s, _), commit)| o == order && s == stage && !commit.executed)
            .map(|(_, commit)| commit.clone())
            .collect();
        for commit in pending {
            let Some(reveal) = reveals.iter().find(|r| r.id == commit.id) else {
                return Ok(Some(format!("{stage} 缺少密封證據：{}", commit.id)));
            };
            if !accepter_fp.is_empty() && !commit.judge_fp.is_empty() && accepter_fp != commit.judge_fp {
                return Ok(Some(format!("{stage} 密封承諾不符：驗收者不是密封承諾者")));
            }
            let expect = sealed_commitment(&reveal.salt, &reveal.run, reveal.bound, &reveal.metric, &reveal.direction);
            if expect != commit.commitment {
                return Ok(Some(format!("{stage} 密封承諾不符：{}", commit.id)));
            }
            let cond = crate::orderdef::ConditionDef {
                id: commit.id.clone(),
                kind: crate::orderdef::ConditionKind::Measure {
                    metric: reveal.metric.clone(),
                    run: reveal.run.clone(),
                    direction: reveal.direction,
                    bound: reveal.bound,
                },
            };
            let format = crate::orderdef::StageFormat { conditions: vec![cond.clone()], ..Default::default() };
            let violations = crate::orderdef::decide_stage(stage, &format);
            if !violations.is_empty() {
                let refusal = Refusal::FormatInvalid {
                    stage: stage.to_string(),
                    reasons: violations.iter().map(|v| v.render()).collect::<Vec<_>>().join("；"),
                };
                return Ok(Some(refusal.render()));
            }
            let sealed_quality = match Self::execute_conditions(std::slice::from_ref(&cond), "") {
                Ok(q) => q,
                Err(failure) => return Ok(Some(format!("{stage} 密封條件未過：{}（{}）", commit.id, failure.reason))),
            };
            let current = self.board(order).get(stage).and_then(|t| t.quality.clone()).unwrap_or_default();
            let mut merged = current;
            merged.passed.extend(sealed_quality.passed);
            merged.proofs.extend(sealed_quality.proofs);
            merged.metrics.extend(sealed_quality.metrics);
            for (id, mut stamp) in sealed_quality.evidence {
                stamp.origin = "sealed".to_string();
                merged.evidence.insert(id, stamp);
            }
            merged.sig = String::new();
            merged.metric_dirs.insert(reveal.metric.clone(), reveal.direction);
            if let Some(reason) = self.record_quality(order, stage, merged)? {
                return Ok(Some(reason));
            }
            if let Some(stored) = self.sealed.get_mut(&(order.to_string(), stage.to_string(), commit.id.clone())) {
                stored.executed = true;
            }
        }
        Ok(None)
    }

    fn settle_inplace(state: &mut OrderState, id: &str) {
        let settled = state.stages[id].state.is_settled();
        if settled {
            state.settled_ids.insert(id.to_string());
        } else {
            state.settled_ids.remove(id);
        }
        let deps: Vec<String> = state.dependents.get(id).cloned().unwrap_or_default().into_iter().collect();
        for dep_id in deps {
            if dep_id == id {
                continue;
            }
            let settled_ref = &state.settled_ids;
            if let Some(dep) = state.stages.get_mut(&dep_id) {
                refresh(dep, settled_ref);
            }
        }
    }

    fn apply_fold(state: &mut OrderState, command: &Command, at: &str) -> Result<(), Refusal> {
        let stage = command.stage().to_string();
        macro_rules! move_task {
            ($f:expr) => {{
                {
                    let task = state
                        .stages
                        .get_mut(&stage)
                        .ok_or_else(|| Refusal::StageMissing { stage: stage.clone() })?;
                    $f(task)?;
                }
                Self::settle_inplace(state, &stage);
                Ok(())
            }};
        }
        match command {
            Command::Plan(p) => {
                if state.stages.contains_key(&stage) {
                    return Err(Refusal::DuplicateStage { stage: stage.clone() });
                }
                if let (Some(in_title), Some(st)) = (&p.order_title, &state.stamp_title)
                    && in_title != st
                {
                    return Err(Refusal::FingerprintMismatch {
                        incoming: in_title.clone(),
                        stamped: st.clone(),
                    });
                }
                if let (Some(in_line), Some(sl)) = (&p.order_line, &state.stamp_line)
                    && in_line != sl
                {
                    return Err(Refusal::FingerprintMismatch {
                        incoming: in_line.clone(),
                        stamped: sl.clone(),
                    });
                }
                let missing: Vec<String> = p
                    .needs
                    .iter()
                    .filter(|n| !state.stages.contains_key(*n))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    return Err(Refusal::NeedsMissing { missing: missing.join("、") });
                }
                let format = crate::orderdef::StageFormat {
                    conditions: p.conditions.clone(),
                    deliverables: p.deliverables.clone(),
                    change_defs: p.change_defs.clone(),
                };
                let violations = crate::orderdef::decide_stage(&stage, &format);
                if !violations.is_empty() {
                    return Err(Refusal::FormatInvalid {
                        stage: stage.clone(),
                        reasons: violations.iter().map(|v| v.render()).collect::<Vec<_>>().join("；"),
                    });
                }
                let mut task = Task::new(&stage);
                task.conditions = p.conditions.clone();
                task.deliverables = p.deliverables.clone();
                task.change_defs = p.change_defs.clone();
                task.said = p.said.clone();
                task.touches = p.touches.clone();
                task.line = p.line.clone();
                task.run = p.run.clone();
                task.outcome = p.outcome.clone();
                task.needs = p.needs.clone();
                task.order_title = p.order_title.clone().or_else(|| state.stamp_title.clone());
                task.order_line = p.order_line.clone().or_else(|| state.stamp_line.clone());
                refresh(&mut task, &state.settled_ids);
                if task.state.is_settled() {
                    state.settled_ids.insert(stage.clone());
                }
                if state.stamp_title.is_none() {
                    state.stamp_title = p.order_title.clone();
                }
                if state.stamp_line.is_none() {
                    state.stamp_line = p.order_line.clone();
                }
                for need in &p.needs {
                    state.dependents.entry(need.clone()).or_default().insert(stage.clone());
                }
                state.stages.insert(stage, task);
                Ok(())
            }
            Command::Offer(c) => {
                let fp = c.pubkey.clone();
                move_task!(|t: &mut Task| offer(t, &c.session, at))?;
                if !fp.is_empty()
                    && let Some(t) = state.stages.get_mut(&stage)
                {
                    t.owner_pubkey_fp = fp;
                }
                Ok(())
            }
            Command::Take(c) => {
                let fp = c.pubkey.clone();
                move_task!(|t: &mut Task| take(t, &c.session, c.attempt, at))?;
                if !fp.is_empty()
                    && let Some(t) = state.stages.get_mut(&stage)
                {
                    t.owner_pubkey_fp = fp;
                }
                Ok(())
            }
            Command::Refresh(_) => Ok(()),
            Command::SealCommit(_) => Ok(()),
            Command::Commit(c) => move_task!(|t: &mut Task| commit(t, &c.session, c.attempt, at, &c.change)),
            Command::HandIn(c) => {
                let proven: Vec<String> = c.changes.iter().map(|p| p.value().clone()).collect();
                move_task!(|t: &mut Task| hand_in(t, &c.session, c.attempt, at, &proven))
            }
            Command::Accept(_) => move_task!(|t: &mut Task| accept(t, at)),
            Command::Merge(c) => move_task!(|t: &mut Task| merge(t, at, &c.commit)),
            Command::Archive(_) => move_task!(|t: &mut Task| archive(t, at)),
            Command::Reject(c) => move_task!(|t: &mut Task| reject(t, at, &c.reason)),
            Command::Repair(c) => move_task!(|t: &mut Task| repair(t, at, &c.cause)),
            Command::Release(c) => move_task!(|t: &mut Task| release(t, &c.session, c.attempt, at, &c.reason)),
            Command::Expire(c) => move_task!(|t: &mut Task| expire(t, at, &c.reason)),
            Command::FailMerge(c) => move_task!(|t: &mut Task| merge_fail(t, at, &c.reason)),
            Command::Intent(_) => Err(Refusal::UnknownCommand { kind: "IntentEvent".to_string() }),
            Command::Retract(_) => {
                let task = state
                    .stages
                    .get(&stage)
                    .cloned()
                    .ok_or_else(|| Refusal::StageMissing { stage: stage.clone() })?;
                let dependents: Vec<String> = state
                    .stages
                    .values()
                    .filter(|t| t.id != stage && t.needs.contains(&stage))
                    .map(|t| t.id.clone())
                    .collect();
                if let Some(r) = retract_refusal(&task, &dependents) {
                    return Err(r);
                }
                state.settled_ids.remove(&stage);
                for need in &task.needs.clone() {
                    if let Some(set) = state.dependents.get_mut(need) {
                        set.remove(&stage);
                    }
                }
                let affected: Vec<String> = state.dependents.get(&stage).cloned().unwrap_or_default().into_iter().collect();
                state.dependents.remove(&stage);
                state.stages.remove(&stage);
                for dep_id in affected {
                    let settled_ref = &state.settled_ids;
                    if let Some(dep) = state.stages.get_mut(&dep_id) {
                        refresh(dep, settled_ref);
                    }
                }
                Ok(())
            }
        }
    }

    fn execute_job(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if let Some(e) = &self.broken {
            return Err(e.clone());
        }
        let at = now_iso();
        if let Command::Intent(c) = &job.command {
            let mut event = (*c.event).clone();
            match &mut event {
                crate::intent::Event::Advanced { at: t, .. }
                | crate::intent::Event::Classified { at: t, .. }
                | crate::intent::Event::Needs { at: t, .. } => {
                    if t.is_empty() {
                        *t = at.clone();
                    }
                }
            }
            if let Err(refusal) = crate::intent::decide(&self.intent, &event) {
                return Ok(Some(refusal.render()));
            }
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "intent".to_string(),
                order: String::new(),
                kind: "IntentEvent".to_string(),
                command_id: job.command_id.clone(),
                at: at.clone(),
                input: None,
                outcome: Some("ok".to_string()),
                stage: String::new(),
                digest: String::new(),
                payload: None,
                intent_event: Some(event.clone()),
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(serde_json::to_string(&line).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?);
            self.since_checkpoint += 1;
            crate::intent::evolve(&mut self.intent, &event);
            return Ok(None);
        }
        if let Some(reason) = self.verify_command_signature(job)? {
            return Ok(Some(reason));
        }
        let gated = matches!(job.command, Command::Commit(_) | Command::HandIn(_) | Command::Release(_) | Command::Refresh(_));
        {
            let state = self.order_state(&job.order);
            if let Some(prev) = state.dedup.get(&job.command_id) {
                return Ok(prev.outcome.clone());
            }
        }
        if let Command::SealCommit(c) = &job.command {
            let valid_commitment = c.commitment.len() == 64 && c.commitment.bytes().all(|b| b.is_ascii_hexdigit());
            if c.id.trim().is_empty() || !valid_commitment || c.session.is_empty() {
                let refusal = Refusal::FormatInvalid { stage: c.stage.clone(), reasons: "密封承諾格式不符".to_string() };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
                return Ok(Some(rendered));
            }
            let judge_fp = self.sessions.get(&c.session).cloned().unwrap_or_else(|| c.pubkey.clone());
            self.next_seq();
            let mut line = journal_line_sparse(2, self.seq, &self.last_hash.clone(), "sealed_commit", &job.order, &c.id, &judge_fp, "", &c.stage, &c.commitment)?;
            line.hash = record_hash(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(serde_json::to_string(&line).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?);
            self.since_checkpoint += 1;
            self.sealed.insert(
                (job.order.clone(), c.stage.clone(), c.id.clone()),
                crate::orderdef::SealedCommit { id: c.id.clone(), commitment: c.commitment.clone(), judge_fp, executed: false },
            );
            let state = self.order_state(&job.order);
            state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: None, stage: Some(c.stage.clone()) });
            return Ok(None);
        }
        if gated {
            let checks: Vec<(&str, &str, u32, &str)> = match &job.command {
                Command::Commit(c) => vec![(&c.stage, &c.session, c.attempt, &c.change)],
                Command::HandIn(c) => c
                    .changes
                    .iter()
                    .map(|p| (c.stage.as_str(), c.session.as_str(), c.attempt, p.value().as_str()))
                    .collect(),
                Command::Release(c) => vec![(&c.stage, &c.session, c.attempt, "")],
                Command::Refresh(c) => vec![(&c.stage, &c.session, c.attempt, job.command_id.as_str())],
                _ => Vec::new(),
            };
            for (gstage, gsession, gattempt, gchange) in checks {
                let caller_fp = self.sessions.get(gsession).cloned().unwrap_or_default();
                if let Some(reason) = self.capability_refusal(&job.order, gstage, gsession, gattempt, job.command.kind(), gchange, &at, &caller_fp) {
                    let state = self.order_state(&job.order);
                    state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(reason.clone()), stage: Some(job.command.stage().to_string()) });
                    return Ok(Some(reason));
                }
            }
        }
        if let Command::Offer(c) = &job.command
            && let Some(intent) = &c.intent
        {
            use crate::router::Route;
            let refused = match crate::router::route_anomaly(intent) {
                Route::Proceed | Route::ProceedAssumed => None,
                Route::Reject => Some(Refusal::IntentRejected { stage: c.stage.clone() }),
                Route::HoldAsk => Some(Refusal::IntentHeld { stage: c.stage.clone() }),
                Route::Undo => Some(Refusal::IntentUndo { stage: c.stage.clone() }),
            };
            if let Some(refusal) = refused {
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
                return Ok(Some(rendered));
            }
        }
        if let Command::Plan(p) = &job.command {
            for said in &p.said {
                if !self.intent.classified.contains_key(said) {
                    let refusal = Refusal::SaidUnclassified { stage: p.stage.clone(), said: said.clone() };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
                    return Ok(Some(rendered));
                }
            }
        }
        if let Command::Accept(c) = &job.command {
            let accepter_fp = self.sessions.get(&c.session).cloned().unwrap_or_else(|| c.pubkey.clone());
            let (owner, owner_fp) = self.board(&job.order).get(&c.stage).map(|t| (t.owner.clone(), t.owner_pubkey_fp.clone())).unwrap_or_default();
            let self_accept = (!owner_fp.is_empty() && !accepter_fp.is_empty() && owner_fp == accepter_fp)
                || (owner_fp.is_empty() && !c.session.is_empty() && owner == c.session);
            if self_accept {
                let refusal = Refusal::SelfAccept { stage: c.stage.clone(), session: c.session.clone() };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
                return Ok(Some(rendered));
            }
        }
        if let Command::Accept(c) = &job.command {
            let accepter_fp = self.sessions.get(&c.session).cloned().unwrap_or_else(|| c.pubkey.clone());
            if let Some(reason) = self.execute_sealed(&job.order, &c.stage, &accepter_fp, &c.sealed)? {
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(reason.clone()), stage: Some(job.command.stage().to_string()) });
                return Ok(Some(reason));
            }
        }
        if matches!(job.command, Command::Accept(_)) {
            let stage = job.command.stage().to_string();
            let (prev, current, best, conditions, registry) = {
                let board = self.board(&job.order);
                match board.get(&stage) {
                    Some(t) => (t.prev_quality.clone(), t.quality.clone(), t.best_quality.clone(), t.conditions.clone(), t.metric_dirs.clone()),
                    None => (None, None, None, Vec::new(), BTreeMap::new()),
                }
            };
            if let Some(cur_q) = &current
                && !cur_q.sig.is_empty()
                && !self.quality_sig_valid(&job.order, &stage, cur_q.seq, cur_q)
            {
                let refusal = Refusal::EvidenceSignature { stage: stage.clone() };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
                return Ok(Some(rendered));
            }
            if let Some(cur_q) = &current {
                let dirs = Self::ratchet_dirs(&conditions, &registry, None);
                let mut baseline = crate::orderdef::Quality::default();
                for base in [&best, &prev, &current].into_iter().flatten() {
                    baseline = crate::orderdef::ratchet_join(&baseline, base, &dirs);
                }
                let violations = crate::orderdef::ratchet_check(&baseline, cur_q, &dirs);
                if !violations.is_empty() {
                    let refusal = Refusal::RatchetRefused {
                        stage: stage.clone(),
                        reasons: violations.iter().map(|v| v.render()).collect::<Vec<_>>().join("；"),
                    };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
                    return Ok(Some(rendered));
                }
            }
        }
        if matches!(job.command, Command::Archive(_))
            && let Some(reason) = self.verify_replay(&job.order)?
        {
            let state = self.order_state(&job.order);
            state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(reason.clone()), stage: Some(job.command.stage().to_string()) });
            return Ok(Some(reason));
        }
        let mut take_baseline: Option<BTreeMap<String, crate::snapshot::ManifestEntry>> = None;
        if matches!(job.command, Command::Take(_)) {
            let take_stage_name = job.command.stage().to_string();
            let touches: Vec<String> = self.board(&job.order).get(&take_stage_name).map(|t| t.touches.clone()).unwrap_or_default();
            if !touches.is_empty() {
                let root = self.workspace_root();
                match crate::snapshot::scan_fenced(&root, &BTreeMap::new(), &self.dir.join("blobs")) {
                    Ok(outcome) => {
                        if let Some(existing) = self.baselines.get(&(job.order.clone(), take_stage_name.clone())) {
                            let diff = crate::snapshot::touched(existing, &outcome.manifest);
                            let allowed: std::collections::BTreeSet<String> = touches.iter().cloned().collect();
                            if let Err(over) = crate::orderdef::purify(&diff, &allowed) {
                                let reason = format!("段 {take_stage_name} 淨化基線覆寫拒絕：未處理的越權變更 {}（基線不覆寫）", over.join("、"));
                                let state = self.order_state(&job.order);
                                state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(reason.clone()), stage: Some(job.command.stage().to_string()) });
                                return Ok(Some(reason));
                            }
                        }
                        take_baseline = Some(outcome.manifest);
                    }
                    Err(e) => {
                        let reason = format!("段 {take_stage_name} 淨化基線掃描失敗：{e}，拒絕接單（圍欄基線缺席不繼續）");
                        let state = self.order_state(&job.order);
                        state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(reason.clone()), stage: Some(job.command.stage().to_string()) });
                        return Ok(Some(reason));
                    }
                }
            }
        }
        let fold_result = {
            let state = self.order_state(&job.order);
            Self::apply_fold(state, &job.command, &at)
        };
        if let Err(refusal) = fold_result {
            let rendered = refusal.render();
            let state = self.order_state(&job.order);
            state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: Some(rendered.clone()), stage: Some(job.command.stage().to_string()) });
            return Ok(Some(rendered));
        }
        if matches!(job.command, Command::Take(_) | Command::Refresh(_)) {
            let take_stage = job.command.stage().to_string();
            let (take_session, take_attempt, take_pubkey) = match &job.command {
                Command::Take(c) => (c.session.clone(), c.attempt, c.pubkey.clone()),
                Command::Refresh(c) => (c.session.clone(), c.attempt, c.pubkey.clone()),
                _ => unreachable!("mint block runs only for Take and Refresh"),
            };
            let take_fp = self.sessions.get(&take_session).cloned().unwrap_or(take_pubkey);
            let mut minted = self.mint_capability(&job.order, &take_stage, &take_session, take_attempt, &at, &take_fp);
            if matches!(job.command, Command::Refresh(_)) {
                minted.consumed.insert(format!("RefreshCredential:{}", job.command_id));
            }
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "credential".to_string(),
                order: job.order.clone(),
                kind: String::new(),
                command_id: String::new(),
                at: String::new(),
                input: None,
                outcome: None,
                stage: take_stage.clone(),
                digest: minted.digest.clone(),
                payload: Some(minted.payload.clone()),
                intent_event: None,
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(serde_json::to_string(&line).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?);
            self.since_checkpoint += 1;
            self.capabilities.insert(format!("{}:{}", job.order, take_stage.clone()), minted);
            if let Some(manifest) = take_baseline {
                self.baselines.insert((job.order.clone(), take_stage.clone()), manifest);
            }
        }
        self.next_seq();
        let mut line = JournalLine {
            v: 3,
            seq: self.seq,
            prev: self.last_hash.clone(),
            hash: String::new(),
            typ: "command".to_string(),
            order: job.order.clone(),
            kind: job.command.kind().to_string(),
            command_id: job.command_id.clone(),
            at: at.clone(),
            input: Some(job.command.to_wire()),
            outcome: Some("ok".to_string()),
            stage: String::new(),
            digest: String::new(),
            payload: None,
            intent_event: None,
            quality: None,
            epoch: self.epoch,
        };
        line.hash = self.hash_for(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(serde_json::to_string(&line).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?);
        self.since_checkpoint += 1;
        if gated {
            let (gstage, gchanges): (&str, Vec<String>) = match &job.command {
                Command::Commit(c) => (&c.stage, vec![c.change.clone()]),
                Command::HandIn(c) => (
                    &c.stage,
                    c.changes.iter().map(|p| p.value().clone()).collect(),
                ),
                Command::Release(_) => (job.command.stage(), vec![String::new()]),
                _ => (job.command.stage(), Vec::new()),
            };
            let key = format!("{}:{}", job.order, gstage);
            if let Some(cap) = self.capabilities.get_mut(&key) {
                for gc in gchanges {
                    cap.consumed.insert(format!("{}:{}", job.command.kind(), gc));
                }
            }
        }
        if matches!(job.command, Command::Archive(_)) {
            let archived_stage = job.command.stage().to_string();
            let state = self.order_state(&job.order);
            state.dedup.retain(|_, e| !(e.outcome.is_some() && e.stage.as_deref() == Some(archived_stage.as_str())));
        }
        let state = self.order_state(&job.order);
        state.version += 1;
        state.dedup.insert(job.command_id.clone(), DedupEntry { outcome: None, stage: Some(job.command.stage().to_string()) });
        Ok(None)
    }

    pub fn send_batch(&mut self, jobs: Vec<Job>) -> Vec<Result<Option<String>, KernelError>> {
        for job in jobs {
            self.jobs.push_back(job);
        }
        let mut results = Vec::new();
        while !self.jobs.is_empty() {
            let batch: Vec<Job> = self.jobs.drain(..MAX_DRAIN_JOBS.min(self.jobs.len())).collect();
            let mut batch_results: Vec<Result<Option<String>, KernelError>> = Vec::with_capacity(batch.len());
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
                            let key_node = self.sync_key_nodes && batch.iter().any(|j| matches!(j.command, Command::Take(_) | Command::HandIn(_) | Command::Accept(_) | Command::Merge(_) | Command::Archive(_)));
                            if key_node
                                && let Err(e) = journal.sync()
                            {
                                flush_error = Some(KernelError::FlushFailed(IoFailure::message(e.to_string())));
                                self.broken = flush_error.clone();
                            }
                        }
                        Err(e) => {
                            flush_error = Some(KernelError::FlushFailed(IoFailure::message(e.to_string())));
                            self.broken = flush_error.clone();
                        }
                    }
                    self.pending.clear();
            }
            let checkpoint_due = flush_error.is_none() && self.since_checkpoint >= self.checkpoint_every;
            if checkpoint_due
                && let Err(e) = self.checkpoint()
            {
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
        self.send_batch(vec![job]).into_iter().next().unwrap_or(Ok(None))
    }

    pub fn apply_intent(&mut self, event: crate::intent::Event) -> Result<Option<String>, KernelError> {
        self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::Intent(IntentCmd { event: Box::new(event) }),
            order: String::new(),
        })
    }

    pub fn intent_state(&self) -> crate::intent::State {
        self.intent.clone()
    }

    pub fn mint_proven(&self, change: String) -> Proven<String> {
        Proven::from_proof(change)
    }

    fn next_command_id() -> String {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).expect("getrandom");
        hex_encode(&b)
    }

    pub fn done_stage(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        let (session, attempt, change) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => {
                    let Some(change) = t.changes.last().cloned() else {
                        return Ok(Some(Refusal::NoChanges { id: stage.to_string() }.render()));
                    };
                    (t.owner.clone(), t.attempt, change)
                }
                None => return Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
            }
        };
        let command_id = Self::next_command_id();
        let mut command = Command::HandIn(HandInCmd {
            stage: stage.to_string(),
            session: session.clone(),
            attempt,
            changes: vec![Proven::from_proof(change)],
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(&session, &command_id, order, &mut command);
        self.send(Job {
            command_id,
            command,
            order: order.to_string(),
        })
    }

    pub fn settle(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.settle_as(order, stage, "")
    }

    pub fn settle_as(&mut self, order: &str, stage: &str, session: &str) -> Result<Option<String>, KernelError> {
        use crate::transitions::TaskState;
        if session.is_empty() {
            return Ok(Some(Refusal::MissingSignature { stage: stage.to_string() }.render()));
        }
        let Some(seed) = self.session_seed(session) else {
            return Ok(Some(Refusal::MissingSignature { stage: stage.to_string() }.render()));
        };
        let fp = ed25519_pubkey_hex_from_seed(&seed);
        match self.sessions.get(session) {
            Some(registered) if registered != &fp => {
                return Ok(Some(Refusal::SignatureFailed { stage: stage.to_string() }.render()));
            }
            Some(_) => {}
            None => self.register_session(session, &fp)?,
        }
        let steps: [(TaskState, Command); 3] = [
            (TaskState::HandedIn, Command::Accept(AcceptCmd { stage: stage.to_string(), session: session.to_string(), pubkey: String::new(), sig: String::new() , sealed: Vec::new()})),
            (
                TaskState::Merging,
                Command::Merge(MergeCmd {
                    stage: stage.to_string(),
                    commit: "engine-merge".to_string(),
                }),
            ),
            (TaskState::Done, Command::Archive(ArchiveCmd { stage: stage.to_string() })),
        ];
        for (needed, mut cmd) in steps {
            let current = self.board(order).get(stage).map(|t| t.state);
            if current == Some(needed) {
                let command_id = Self::next_command_id();
                if matches!(cmd, Command::Accept(_)) {
                    self.sign_with_session_seed(session, &command_id, order, &mut cmd);
                }
                let reply = self.send(Job {
                    command_id,
                    command: cmd,
                    order: order.to_string(),
                })?;
                if reply.is_some() {
                    return Ok(reply);
                }
            }
        }
        match self.board(order).get(stage).map(|t| t.state) {
            Some(TaskState::Archived) => Ok(None),
            Some(other) => Ok(Some(format!("{stage} 現在是 {}，還不能歸檔", other.as_str()))),
            None => Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
        }
    }

    pub fn settle_all(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        let done = self.done_stage(order, stage)?;
        if done.is_some() {
            return Ok(done);
        }
        self.settle(order, stage)
    }

    pub fn release_stage(&mut self, order: &str, stage: &str, session: &str, reason: &str) -> Result<Option<String>, KernelError> {
        let attempt = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => t.attempt,
                None => return Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
            }
        };
        let command_id = Self::next_command_id();
        let mut command = Command::Release(ReleaseCmd {
            stage: stage.to_string(),
            session: session.to_string(),
            attempt,
            reason: reason.to_string(),
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(session, &command_id, order, &mut command);
        self.send(Job {
            command_id,
            command,
            order: order.to_string(),
        })
    }

    fn landlock_create_probe() -> std::io::Result<i32> {
        #[repr(C)]
        struct RulesetAttr {
            handled_access_fs: u64,
            handled_access_net: u32,
        }
        let mut attr: RulesetAttr = unsafe { std::mem::zeroed() };
        attr.handled_access_fs = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 14);
        attr.handled_access_net = 0b11;
        let fd = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &attr as *const RulesetAttr, std::mem::size_of::<RulesetAttr>(), 0) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(fd as i32)
    }

    fn landlock_degraded_for(probe: std::io::Result<i32>) -> bool {
        match probe {
            Ok(fd) => {
                unsafe {
                    libc::close(fd);
                }
                false
            }
            Err(e) => match e.raw_os_error() {
                Some(libc::ENOSYS) | Some(libc::EOPNOTSUPP) | Some(libc::EINVAL) => {
                    LANDLOCK_DEGRADES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    true
                }
                _ => false,
            },
        }
    }

    fn landlock_degraded_mode() -> bool {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new("true");
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                let _ = Self::landlock_prove_sandbox();
                Ok(())
            });
        }
        match cmd.status() {
            Ok(s) if s.success() => false,
            Ok(_) => false,
            Err(e) => Self::landlock_degraded_for(Err(e)),
        }
    }

    pub fn landlock_degrade_count() -> u64 {
        LANDLOCK_DEGRADES.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn landlock_degrades(&self) -> u64 {
        Self::landlock_degrade_count()
    }

    fn landlock_prove_sandbox() -> std::io::Result<()> {
        #[repr(C)]
        struct PathBeneathAttr {
            allowed_access: u64,
            parent_fd: i32,
        }
        const FS_READ_FILE: u64 = 1 << 0;
        const FS_WRITE_FILE: u64 = 1 << 1;
        const FS_READ_DIR: u64 = 1 << 2;
        const FS_REMOVE_DIR: u64 = 1 << 3;
        const FS_REMOVE_FILE: u64 = 1 << 4;
        const FS_MAKE_DIR: u64 = 1 << 6;
        const FS_MAKE_REG: u64 = 1 << 7;
        const FS_MAKE_SOCK: u64 = 1 << 8;
        const FS_MAKE_FIFO: u64 = 1 << 9;
        const FS_MAKE_SYMLINK: u64 = 1 << 11;
        const FS_REFER: u64 = 1 << 12;
        const FS_TRUNCATE: u64 = 1 << 13;
        const FS_EXECUTE: u64 = 1 << 14;
        const FS_ALL: u64 = FS_READ_FILE | FS_WRITE_FILE | FS_READ_DIR | FS_REMOVE_DIR | FS_REMOVE_FILE | FS_MAKE_DIR | FS_MAKE_REG | FS_MAKE_SOCK | FS_MAKE_FIFO | FS_MAKE_SYMLINK | FS_REFER | FS_TRUNCATE | FS_EXECUTE;
        let fd = Self::landlock_create_probe()?;
        let add_rule = |path: &std::path::Path, access: u64| -> std::io::Result<()> {
            let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path"))?;
            let pfd = unsafe { libc::open(cpath.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
            if pfd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let rule = PathBeneathAttr { allowed_access: access, parent_fd: pfd };
            let rc = unsafe { libc::syscall(libc::SYS_landlock_add_rule, fd, 1, &rule as *const PathBeneathAttr, 0) };
            unsafe { libc::close(pfd) };
            if rc != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        };
        let read_exec = FS_READ_FILE | FS_READ_DIR | FS_EXECUTE;
        add_rule(std::path::Path::new("/"), read_exec)?;
        let cwd = std::env::current_dir()?;
        add_rule(&cwd, FS_ALL)?;
        add_rule(std::path::Path::new("/tmp"), FS_ALL)?;
        let rc = unsafe { libc::syscall(libc::SYS_landlock_restrict_self, fd, 0) };
        unsafe { libc::close(fd) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn prove_timeout() -> std::time::Duration {
        let secs = std::env::var("WS_PROVE_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(120)
            .max(1);
        std::time::Duration::from_secs(secs)
    }


    fn run_timed<M: FnMut() -> std::process::Command>(
        mut make: M,
        capture_stdout: bool,
    ) -> Result<(std::process::ExitStatus, Vec<u8>), ProveFailure> {
        fn read_capture(path: &Option<PathBuf>) -> Vec<u8> {
            match path {
                Some(p) => {
                    let bytes = std::fs::read(p).unwrap_or_default();
                    let _ = std::fs::remove_file(p);
                    bytes
                }
                None => Vec::new(),
            }
        }
        let mut degraded = Self::landlock_degraded_mode();
        for _attempt in 0..2 {
            let mut command = make();
            let mut capture_path: Option<PathBuf> = None;
            if capture_stdout {
                static CAPTURE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let seq = CAPTURE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
                let path = std::env::temp_dir().join(format!("ws-prove-{}-{seq}-{nanos}.out", std::process::id()));
                let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)
                    .map_err(|e| ProveFailure { kind: FailKind::Spawn, reason: format!("檢查無法執行：{e}") })?;
                command.stdout(std::process::Stdio::from(file));
                capture_path = Some(path);
            } else {
                command.stdout(std::process::Stdio::null());
            }
            command.stderr(std::process::Stdio::null());
            unsafe {
                <std::process::Command as std::os::unix::process::CommandExt>::pre_exec(&mut command, move || {
                    libc::setsid();
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                    if degraded {
                        Ok(())
                    } else {
                        Self::landlock_prove_sandbox()
                    }
                });
            }
            let mut child = match command.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let _ = read_capture(&capture_path);
                    let unsupported = matches!(e.raw_os_error(), Some(libc::ENOSYS) | Some(libc::EOPNOTSUPP) | Some(libc::EINVAL));
                    if !degraded && unsupported {
                        LANDLOCK_DEGRADES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        degraded = true;
                        continue;
                    }
                    return Err(ProveFailure { kind: FailKind::Spawn, reason: format!("檢查無法執行：{e}") });
                }
            };
            let pgid = child.id() as i32;
            let deadline = std::time::Instant::now() + Self::prove_timeout();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let out = read_capture(&capture_path);
                        return Ok((status, out));
                    }
                    Ok(None) => {
                        if std::time::Instant::now() >= deadline {
                            unsafe {
                                libc::kill(-pgid, libc::SIGKILL);
                            }
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = read_capture(&capture_path);
                            return Err(ProveFailure { kind: FailKind::Timeout, reason: format!("檢查逾時（{} 秒），不交件", Self::prove_timeout().as_secs()) });
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(e) => {
                        let _ = read_capture(&capture_path);
                        return Err(ProveFailure { kind: FailKind::Spawn, reason: format!("檢查無法執行：{e}") });
                    }
                }
            }
        }
        Err(ProveFailure { kind: FailKind::Spawn, reason: "檢查無法執行：spawn retry exhausted".into() })
    }

    fn spawn_timed(
        cmd: &str,
        envs: &[(&str, String)],
        capture_stdout: bool,
    ) -> Result<(std::process::ExitStatus, Vec<u8>), ProveFailure> {
        Self::run_timed(
            || {
                let mut command = std::process::Command::new("sh");
                command.arg("-c").arg(cmd).envs(envs.iter().cloned());
                command
            },
            capture_stdout,
        )
    }

    fn execute_conditions(
        conditions: &[crate::orderdef::ConditionDef],
        fallback_run: &str,
    ) -> Result<crate::orderdef::Quality, ProveFailure> {
        use crate::orderdef::{ConditionKind, Direction, Quality};



        fn stamp_for(run: &str, status: &std::process::ExitStatus, stdout: &[u8]) -> crate::orderdef::EvidenceStamp {
            crate::orderdef::EvidenceStamp {
                output_sha256: sha256_hex(stdout),
                run_sha256: sha256_hex(run.as_bytes()),
                exit_code: i64::from(status.code().unwrap_or(-1)),
                origin: "visible".to_string(),
                capture: true,
            }
        }
        let mut quality = Quality::default();
        if conditions.is_empty() {
            if fallback_run.trim().is_empty() {
                return Err(ProveFailure { kind: FailKind::Condition, reason: "未宣告條件且無 legacy run，不交件".into() });
            }
            return match Self::spawn_timed(fallback_run, &[], true) {
                Ok((s, stdout)) if s.success() => {
                    quality.passed.insert("run".to_string());
                    quality.evidence.insert("run".to_string(), stamp_for(fallback_run, &s, &stdout));
                    Ok(quality)
                }
                Ok((s, _)) => Err(ProveFailure { kind: FailKind::Exit, reason: format!("檢查失敗（exit {}），不交件", s.code().unwrap_or(-1)) }),
                Err(e) => Err(e),
            };
        }
        let mut failures: Vec<ProveFailure> = Vec::new();
        for cond in conditions {
            let id = cond.id.as_str();
            let mut stamp: Option<crate::orderdef::EvidenceStamp> = None;
            let result: Result<(), ProveFailure> = match &cond.kind {
                ConditionKind::Example { run } => match Self::spawn_timed(run, &[], true) {
                    Ok((status, stdout)) => {
                        stamp = Some(stamp_for(run, &status, &stdout));
                        if status.success() {
                            Ok(())
                        } else {
                            Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 失敗") })
                        }
                    }
                    Err(e) => Err(e),
                },
                ConditionKind::Property { test, runs, seed } => {
                    let mut ok = true;
                    for i in 0..*runs {
                        let envs = [("WS_SEED", (seed + u64::from(i)).to_string())];
                        match Self::spawn_timed(test, &envs, true) {
                            Ok((st, stdout)) => {
                                stamp = Some(stamp_for(test, &st, &stdout));
                                if !st.success() {
                                    ok = false;
                                    break;
                                }
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    if ok { Ok(()) } else { Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 失敗") }) }
                }
                ConditionKind::Invariant { spec } => match Self::spawn_timed(spec, &[], true) {
                    Ok((status, stdout)) => {
                        stamp = Some(stamp_for(spec, &status, &stdout));
                        if status.success() {
                            Ok(())
                        } else {
                            Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 失敗") })
                        }
                    }
                    Err(e) => Err(e),
                },
                ConditionKind::Trace { spec } => match Self::spawn_timed(spec, &[], true) {
                    Ok((status, stdout)) => {
                        stamp = Some(stamp_for(spec, &status, &stdout));
                        if status.success() {
                            Ok(())
                        } else {
                            Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 失敗") })
                        }
                    }
                    Err(e) => Err(e),
                },
                ConditionKind::Measure { metric, run, direction, bound } => {
                    match Self::spawn_timed(run, &[], true) {
                        Ok((status, stdout)) if status.success() => {
                            stamp = Some(stamp_for(run, &status, &stdout));
                            let text = String::from_utf8_lossy(&stdout);
                            let value = text
                                .split_whitespace()
                                .rev()
                                .find_map(|tok| tok.parse::<f64>().ok())
                                .map(|v| v.round() as i64);
                            match value {
                                Some(v) => {
                                    let within = match direction {
                                        Direction::LowerBetter => v <= *bound,
                                        Direction::HigherBetter => v >= *bound,
                                    };
                                    if within {
                                        quality.metrics.insert(metric.clone(), v);
                                        Ok(())
                                    } else {
                                        Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 量測 {metric}={v} 超出界 {bound}") })
                                    }
                                }
                                None => Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 量測輸出沒有數字") }),
                            }
                        }
                        Ok((status, _)) => Err(ProveFailure { kind: FailKind::Exit, reason: format!("條件 {id} 失敗（exit {}）", status.code().unwrap_or(-1)) }),
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Absence { pattern, paths } => {
                    match Self::run_timed(
                        || {
                            let mut rg_cmd = std::process::Command::new("rg");
                            rg_cmd.arg("-q").arg("--").arg(pattern).args(paths.iter());
                            rg_cmd
                        },
                        false,
                    ) {
                        Ok((s, _)) => {
                            let absence_run = format!("rg -q -- {pattern} {}", paths.join(" "));
                            stamp = Some(crate::orderdef::EvidenceStamp {
                                output_sha256: sha256_hex(b""),
                                run_sha256: sha256_hex(absence_run.as_bytes()),
                                exit_code: i64::from(s.code().unwrap_or(-1)),
                                origin: "visible".to_string(),
                                capture: false,
                            });
                            match s.code() {
                                Some(1) => Ok(()),
                                Some(0) => Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 發現禁止內容") }),
                                _ => Err(ProveFailure { kind: FailKind::Condition, reason: format!("條件 {id} 無法執行（exit {}）", s.code().unwrap_or(-1)) }),
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Manual { .. } => continue,
            };
            match result {
                Ok(()) => {
                    quality.passed.insert(id.to_string());
                    if let Some(stamp) = stamp {
                        quality.evidence.insert(id.to_string(), stamp);
                    }
                    match &cond.kind {
                        ConditionKind::Invariant { .. } => {
                            quality.proofs.insert(format!("invariant:{id}"));
                        }
                        ConditionKind::Trace { .. } => {
                            quality.proofs.insert(format!("trace:{id}"));
                        }
                        _ => {}
                    }
                }
                Err(reason) => failures.push(reason),
            }
        }
        if failures.is_empty() && quality.passed.is_empty() && quality.proofs.is_empty() {
            Err(ProveFailure { kind: FailKind::Condition, reason: "已宣告條件但沒有執行型證據通過，不交件".into() })
        } else if failures.is_empty() {
            Ok(quality)
        } else {
            let kind = failures[0].kind.clone();
            let reasons: Vec<String> = failures.iter().map(|f| f.reason.clone()).collect();
            Err(ProveFailure { kind, reason: reasons.join("；") })
        }
    }

    fn ratchet_dirs(
        conditions: &[crate::orderdef::ConditionDef],
        registry: &BTreeMap<String, crate::orderdef::Direction>,
        extra: Option<&BTreeMap<String, crate::orderdef::Direction>>,
    ) -> BTreeMap<String, crate::orderdef::Direction> {
        let mut dirs = registry.clone();
        for c in conditions {
            if let crate::orderdef::ConditionKind::Measure { metric, direction, .. } = &c.kind {
                dirs.insert(metric.clone(), *direction);
            }
        }
        if let Some(extra) = extra {
            dirs.extend(extra.iter().map(|(k, v)| (k.clone(), *v)));
        }
        dirs
    }

    fn record_quality(
        &mut self,
        order: &str,
        stage: &str,
        quality: crate::orderdef::Quality,
    ) -> Result<Option<String>, KernelError> {
        let (current, prev, best, conditions, registry) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => (t.quality.clone(), t.prev_quality.clone(), t.best_quality.clone(), t.conditions.clone(), t.metric_dirs.clone()),
                None => return Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
            }
        };
        let dirs = Self::ratchet_dirs(&conditions, &registry, Some(&quality.metric_dirs));
        let mut baseline = crate::orderdef::Quality::default();
        for base in [&best, &prev, &current].into_iter().flatten() {
            baseline = crate::orderdef::ratchet_join(&baseline, base, &dirs);
        }
        if !baseline.passed.is_empty() || !baseline.proofs.is_empty() || !baseline.metrics.is_empty() {
            let violations = crate::orderdef::ratchet_check(&baseline, &quality, &dirs);
            if !violations.is_empty() {
                let reasons = violations.iter().map(|v| v.render()).collect::<Vec<_>>().join("；");
                return Ok(Some(Refusal::RatchetRefused { stage: stage.to_string(), reasons }.render()));
            }
        }
        self.next_seq();
        let mut quality = quality;
        quality.seq = self.seq;
        quality.sig = self.quality_signature(order, stage, self.seq, &quality).unwrap_or_default();
        let mut line = JournalLine {
            v: 3,
            seq: self.seq,
            prev: self.last_hash.clone(),
            hash: String::new(),
            typ: "quality".to_string(),
            order: order.to_string(),
            kind: String::new(),
            command_id: String::new(),
            at: now_iso(),
            input: None,
            outcome: Some("ok".to_string()),
            stage: stage.to_string(),
            digest: String::new(),
            payload: None,
            intent_event: None,
            quality: Some(quality.clone()),
            epoch: self.epoch,
        };
        line.hash = self.hash_for(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(serde_json::to_string(&line).map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?);
        self.since_checkpoint += 1;
        let joined = crate::orderdef::ratchet_join(&baseline, &quality, &dirs);
        let mut new_registry = registry.clone();
        new_registry.extend(quality.metric_dirs.iter().map(|(k, v)| (k.clone(), *v)));
        let state = self.order_state(order);
        if let Some(task) = state.stages.get_mut(stage) {
            task.prev_quality = task.quality.take();
            task.quality = Some(quality);
            task.best_quality = Some(joined);
            task.metric_dirs = new_registry;
        }
        state.version += 1;
        state.snapshot = None;
        Ok(None)
    }

    fn workspace_root(&self) -> PathBuf {
        self.workspace.clone()
    }

    fn purify_check(&mut self, order: &str, stage: &str) -> PurifyVerdict {
        let touches: Vec<String> = {
            let board = self.board(order);
            board.get(stage).map(|t| t.touches.clone()).unwrap_or_default()
        };
        if touches.is_empty() {
            return PurifyVerdict::Pass;
        }
        let Some(baseline) = self.baselines.get(&(order.to_string(), stage.to_string())).cloned() else {
            return PurifyVerdict::NoBaseline;
        };
        let root = self.workspace_root();
        let outcome = match crate::snapshot::scan_fenced(&root, &baseline, &self.dir.join("blobs")) {
            Ok(o) => o,
            Err(e) => return PurifyVerdict::ScanFailed(e.to_string()),
        };
        let touched = crate::snapshot::touched(&baseline, &outcome.manifest);
        let allowed: std::collections::BTreeSet<String> = touches.into_iter().collect();
        match crate::orderdef::purify(&touched, &allowed) {
            Ok(_) => PurifyVerdict::Pass,
            Err(over) => PurifyVerdict::Violated(over),
        }
    }

    pub fn prove_and_done(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        let (session, attempt, run, conditions) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => (t.owner.clone(), t.attempt, t.run.clone(), t.conditions.clone()),
                None => return Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
            }
        };
        if self.proving.iter().any(|(o, s, _, _)| o == order && s == stage) {
            let reason = format!("{stage} 證明已在背景開始（在途），同步證明拒絕");
            self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
            return Ok(Some(reason));
        }
        let quality = match Self::execute_conditions(&conditions, &run) {
            Ok(q) => q,
            Err(failure) => {
                self.prove_error = Some(format!("prove failed: {order}:{stage}: kind={} reason={}", failure.kind.as_str(), failure.reason));
                return Ok(Some(failure.reason));
            }
        };
        if let Some(reason) = self.purify_check(order, stage).refusal() {
            self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
            return Ok(Some(reason));
        }
        match self.record_quality(order, stage, quality) {
            Ok(Some(reason)) => {
                self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
                return Ok(Some(reason));
            }
            Ok(None) => {
                self.prove_error = None;
            }
            Err(e) => {
                self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={e}"));
                return Err(e);
            }
        }
        let commit_id = Self::next_command_id();
        let mut commit_cmd = Command::Commit(CommitCmd {
            stage: stage.to_string(),
            session: session.clone(),
            attempt,
            change: "micro-done".to_string(),
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(&session, &commit_id, order, &mut commit_cmd);
        let committed = match self.send(Job {
            command_id: commit_id,
            command: commit_cmd,
            order: order.to_string(),
        }) {
            Ok(v) => v,
            Err(e) => {
                self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={e}"));
                return Err(e);
            }
        };
        if committed.is_some() {
            self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={}", committed.clone().unwrap_or_default()));
            return Ok(committed);
        }
        let handin_id = Self::next_command_id();
        let mut handin_cmd = Command::HandIn(HandInCmd {
            stage: stage.to_string(),
            session: session.clone(),
            attempt,
            changes: vec![Proven::from_proof("micro-done".to_string())],
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(&session, &handin_id, order, &mut handin_cmd);
        self.send(Job {
            command_id: handin_id,
            command: handin_cmd,
            order: order.to_string(),
        })
    }

    pub fn next_step(&mut self, order: &str, stage: &str) -> Option<Step> {
        use crate::transitions::TaskState;
        let board = self.board(order);
        let task = board.get(stage)?;
        Some(match task.state {
            TaskState::Taken => {
                if task.run.trim().is_empty() && task.line != "him" {
                    Step::Idle
                } else {
                    Step::Prove
                }
            }
            TaskState::HandedIn | TaskState::Merging | TaskState::Done => Step::Settle,
            _ => Step::Idle,
        })
    }

    pub(crate) fn begin_prove(
        &mut self,
        order: &str,
        stage: &str,
        feedback: std::sync::mpsc::SyncSender<Envelope>,
    ) -> Result<Option<String>, KernelError> {
        use crate::transitions::TaskState;
        let (session, attempt, run, conditions) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => {
                    if t.state != TaskState::Taken {
                        return Ok(Some(format!(
                            "{stage} 現在是 {}，還不能證明",
                            t.state.as_str()
                        )));
                    }
                    if t.run.trim().is_empty() && t.line != "him" {
                        return Ok(Some(
                            Refusal::RunMissing { id: stage.to_string() }.render(),
                        ));
                    }
                    (t.owner.clone(), t.attempt, t.run.clone(), t.conditions.clone())
                }
                None => {
                    return Ok(Some(
                        Refusal::StageMissing { stage: stage.to_string() }.render(),
                    ));
                }
            }
        };
        if self.proving.iter().any(|(o, s, _, _)| o == order && s == stage) {
            return Ok(Some(format!("{stage} 證明已在背景開始（在途），重複證明拒絕")));
        }
        let key = (order.to_string(), stage.to_string(), session.clone(), attempt);
        self.proving.insert(key.clone());
        let order_owned = order.to_string();
        let stage_owned = stage.to_string();
        let spawned = std::thread::Builder::new()
            .name("work-system-proof".to_string())
            .spawn(move || {
                let (passed, quality, failure, failure_reason) = match Self::execute_conditions(&conditions, &run) {
                    Ok(q) => (true, Some(q), None, String::new()),
                    Err(f) => (false, None, Some(f.kind), f.reason),
                };
                if feedback.send(Envelope::ProofDone {
                    order: order_owned,
                    stage: stage_owned,
                    session,
                    attempt,
                    passed,
                    quality,
                    failure,
                    failure_reason,
                }).is_err() {
                    PROOF_FEEDBACK_DROPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            });
        if let Err(e) = spawned {
            self.proving.remove(&key);
            return Err(KernelError::Io(IoFailure::from(e)));
        }
        Ok(Some(format!("證明已在背景開始：{stage}")))
    }

    fn on_proof_done(
        &mut self,
        order: &str,
        stage: &str,
        session: &str,
        attempt: u32,
        outcome: ProofOutcome,
    ) {
        self.proving.remove(&(order.to_string(), stage.to_string(), session.to_string(), attempt));
        let ProofOutcome { passed, quality, failure, failure_reason } = outcome;
        let failure_reason = failure_reason.as_str();
        use crate::transitions::TaskState;
        if !passed {
            let kind = failure.unwrap_or(FailKind::Exit).as_str();
            self.prove_error = Some(format!("prove failed: {order}:{stage}: kind={kind} reason={failure_reason}"));
            return;
        }
        if let Some(reason) = self.purify_check(order, stage).refusal() {
            self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
            return;
        }
        if let Some(quality) = quality {
            match self.record_quality(order, stage, quality) {
                Ok(None) => {
                    self.prove_error = None;
                }
                Ok(Some(reason)) => {
                    self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
                    return;
                }
                Err(e) => {
                    self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={e}"));
                    return;
                }
            }
        }
        self.prove_error = None;
        let committed: Vec<String> = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) if t.state == TaskState::Taken && t.owner == session && t.attempt == attempt => {
                    t.changes.clone()
                }
                _ => {
                    self.prove_error = Some(format!("prove stale dropped: {order}:{stage} owner/attempt mismatch"));
                    return;
                }
            }
        };
        let proven: Vec<Proven<String>> = if committed.is_empty() {
            let id = Self::next_command_id();
            let mut commit_cmd = Command::Commit(CommitCmd {
                stage: stage.to_string(),
                session: session.to_string(),
                attempt,
                change: "micro-done".to_string(),
                pubkey: String::new(),
                sig: String::new(),
            });
            self.sign_with_session_seed(session, &id, order, &mut commit_cmd);
            let reply = self.send(Job {
                command_id: id,
                command: commit_cmd,
                order: order.to_string(),
            });
            match reply {
                Ok(None) => vec![Proven::from_proof("micro-done".to_string())],
                Ok(Some(reason)) => {
                    self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
                    return;
                }
                Err(e) => {
                    self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={e}"));
                    return;
                }
            }
        } else {
            committed.into_iter().map(Proven::from_proof).collect()
        };
        let handin_id = Self::next_command_id();
        let mut handin_cmd = Command::HandIn(HandInCmd {
            stage: stage.to_string(),
            session: session.to_string(),
            attempt,
            changes: proven,
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(session, &handin_id, order, &mut handin_cmd);
        match self.send(Job {
            command_id: handin_id,
            command: handin_cmd,
            order: order.to_string(),
        }) {
            Ok(None) => {}
            Ok(Some(reason)) => {
                self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={reason}"));
            }
            Err(e) => {
                self.prove_error = Some(format!("prove failed: {order}:{stage}: kind=condition reason={e}"));
            }
        }
    }

    pub fn ready_lines(&mut self, line: &str) -> Vec<String> {
        let mut out = Vec::new();
        for order in self.order_ids() {
            let board = self.board(&order);
            for t in board.values() {
                if t.state.as_str() == "ready" && (line.is_empty() || t.line == line) {
                    out.push(format!("{order}:{} ready", t.id));
                }
            }
        }
        out
    }

    pub fn proof_feedback_drops(&self) -> u64 {
        PROOF_FEEDBACK_DROPS.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn stats(&self) -> (u64, usize, usize, String) {
        let stages = self.orders.values().map(|s| s.stages.len()).sum();
        let mut err = self.prove_error.clone().unwrap_or_default();
        let drops = self.proof_feedback_drops();
        if drops > 0 {
            err = if err.is_empty() { format!("proof-feedback-drops={drops}") } else { format!("{err} proof-feedback-drops={drops}") };
        }
        let degraded = self.landlock_degrades();
        if degraded > 0 {
            err = if err.is_empty() { format!("landlock-degraded={degraded}") } else { format!("{err} landlock-degraded={degraded}") };
        }
        (self.seq, self.orders.len(), stages, err)
    }

    pub fn order_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.orders.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn board(&mut self, order: &str) -> std::sync::Arc<BTreeMap<String, Task>> {
        let state = self.order_state(order);
        if state.snapshot_version == state.version
            && let Some(snap) = &state.snapshot
        {
            return snap.clone();
        }
        let snap = std::sync::Arc::new(state.stages.clone());
        state.snapshot = Some(snap.clone());
        state.snapshot_version = state.version;
        snap
    }

    pub fn checkpoint(&mut self) -> Result<(), KernelError> {
        let mut orders = BTreeMap::new();
        for (order, state) in &self.orders {
            orders.insert(
                order.clone(),
                SavedOrder {
                    dedup: state.dedup.iter().filter(|(_, v)| v.outcome.is_none()).map(|(k, _)| k.clone()).collect(),
                    dedup_refused: {
                        let mut refused: Vec<(String, String, String)> = state
                            .dedup
                            .iter()
                            .filter_map(|(k, e)| e.outcome.as_ref().map(|r| (k.clone(), r.clone(), e.stage.clone().unwrap_or_default())))
                            .collect();
                        refused.sort();
                        refused
                    },
                    stages: state.stages.clone(),
                    version: state.version,
                },
            );
        }
        let mut cp = CheckpointFile {
            capabilities: self
                .capabilities
                .values()
                .map(|c| SavedCap {
                    consumed: c.consumed.iter().cloned().collect(),
                    digest: c.digest.clone(),
                    payload: c.payload.clone(),
                })
                .collect(),
            hash: self.last_hash.clone(),
            orders,
            seq: self.seq,
            v: 2,
            epoch: self.epoch,
            intent: self.intent.clone(),
            digest: String::new(),
            sessions: self.sessions.clone(),
            credential_epoch: self.credential_epoch,
            sealed: self
                .sealed
                .iter()
                .map(|((order, stage, _), commit)| SavedSealed { order: order.clone(), stage: stage.clone(), commit: commit.clone() })
                .collect(),
            baselines: {
                let mut saved: Vec<SavedBaseline> = self
                    .baselines
                    .iter()
                    .map(|((order, stage), manifest)| SavedBaseline { order: order.clone(), stage: stage.clone(), manifest: manifest.clone() })
                    .collect();
                saved.sort_by_key(|a| (a.order.clone(), a.stage.clone()));
                saved.sort_by_key(|b| (b.order.clone(), b.stage.clone()));
                saved
            },
        };
        cp.digest = sha256_hex(
            serde_json::to_string(&cp)
                .map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?
                .as_bytes(),
        );
        let tmp = self.dir.join("checkpoint.json.tmp");
        {
            let mut f = OpenOptions::new().create(true).write(true).truncate(true).open(&tmp)?;
            f.write_all(serde_json::to_string(&cp).map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?.as_bytes())?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, self.dir.join("checkpoint.json"))?;
        sync_dir(&self.dir)?;
        let legacy = self.journal.as_ref().map(|j| j.is_file_journal()).unwrap_or(false);
        if legacy {
            use crate::journal::Journal as _;
            let text = self.journal.as_ref().map(|j| j.read_all()).unwrap_or_default();
            let mut migrated = crate::journal::MmapJournal::open(&self.dir)?;
            if !text.trim().is_empty() {
                let payload = if text.ends_with('\n') { text } else { format!("{text}\n") };
                migrated.append(&payload)?;
                migrated.sync()?;
            }
            self.journal = Some(Box::new(migrated));
            let _ = std::fs::remove_file(self.dir.join("journal.log"));
            sync_dir(&self.dir)?;
        } else if let Some(journal) = self.journal.as_mut() {
            journal.gc_segments(self.seq)?;
        }
        let keep: std::collections::BTreeSet<String> = self.baselines.values().flat_map(|m| m.values()).filter_map(|e| e.hash.clone()).collect();
        crate::snapshot::collect_garbage(&self.dir.join("blobs"), &keep)
            .map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?;
        self.since_checkpoint = 0;
        self.last_hash = cp.hash;
        Ok(())
    }

    pub fn close(&mut self) -> Result<(), KernelError> {
        let _ = self.send_batch(Vec::new());
        self.checkpoint()
    }
}

pub struct EngineHandle {
    sender: std::sync::mpsc::SyncSender<Envelope>,
    join: Option<std::thread::JoinHandle<()>>,
}

#[allow(clippy::large_enum_variant)]
pub(crate) enum Envelope {
    Job(Job, std::sync::mpsc::Sender<Result<Option<String>, KernelError>>),
    Batch(Vec<Job>, std::sync::mpsc::Sender<Vec<Result<Option<String>, KernelError>>>),
    Board(String, std::sync::mpsc::Sender<std::sync::Arc<BTreeMap<String, Task>>>),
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
    RegisterSigner {
        session: String,
        seed: [u8; 32],
        reply: std::sync::mpsc::Sender<()>,
    },
    SessionSeed {
        session: String,
        reply: std::sync::mpsc::Sender<Option<[u8; 32]>>,
    },
}

const QUEUE_CAPACITY: usize = 1024;

#[allow(clippy::large_enum_variant)]
pub(crate) enum SendOutcome {
    Sent,
    Full(Envelope),
    Disconnected,
}

pub(crate) fn classify_send(result: Result<(), std::sync::mpsc::TrySendError<Envelope>>) -> SendOutcome {
    match result {
        Ok(()) => SendOutcome::Sent,
        Err(std::sync::mpsc::TrySendError::Full(envelope)) => SendOutcome::Full(envelope),
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => SendOutcome::Disconnected,
    }
}

impl EngineHandle {
    pub fn open(dir: &Path, checkpoint_every: u64) -> Result<Self, KernelError> {
        Self::spawn(Engine::open(dir, checkpoint_every)?)
    }

    pub fn open_no_sync(dir: &Path, checkpoint_every: u64) -> Result<Self, KernelError> {
        Self::spawn(Engine::open_no_sync(dir, checkpoint_every)?)
    }

    fn spawn(mut core: Engine) -> Result<Self, KernelError> {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<Envelope>(QUEUE_CAPACITY);
        let feedback = sender.clone();
        let join = std::thread::Builder::new()
            .name("work-system-engine".to_string())
            .spawn(move || {
                while let Ok(env) = receiver.recv() {
                    match env {
                        Envelope::Job(job, reply) => {
                            let _ = reply.send(core.send(job));
                        }
                        Envelope::Batch(jobs, reply) => {
                            let _ = reply.send(core.send_batch(jobs));
                        }
                        Envelope::Board(order, reply) => {
                            let _ = reply.send(core.board(&order));
                        }
                        Envelope::Stats(reply) => {
                            let _ = reply.send(core.stats());
                        }
                        Envelope::OrderIds(reply) => {
                            let _ = reply.send(core.order_ids());
                        }
                        Envelope::Checkpoint(reply) => {
                            let _ = reply.send(core.checkpoint());
                        }
                        Envelope::Close(reply) => {
                            let _ = reply.send(core.close());
                            break;
                        }
                        Envelope::DoneStage { order, stage, reply } => {
                            let _ = reply.send(core.done_stage(&order, &stage));
                        }
                        Envelope::Settle { order, stage, session, reply } => {
                            let _ = reply.send(core.settle_as(&order, &stage, &session));
                        }
                        Envelope::SettleAll { order, stage, reply } => {
                            let _ = reply.send(core.settle_all(&order, &stage));
                        }
                        Envelope::ReleaseStage {
                            order,
                            stage,
                            session,
                            reason,
                            reply,
                        } => {
                            let _ = reply.send(core.release_stage(&order, &stage, &session, &reason));
                        }
                        Envelope::ProveAndDone { order, stage, reply } => {
                            let _ = reply.send(core.prove_and_done(&order, &stage));
                        }
                        Envelope::ReadyLines { line, reply } => {
                            let _ = reply.send(core.ready_lines(&line));
                        }
                        Envelope::ProveStep { order, stage, reply } => {
                            let _ = reply.send(core.begin_prove(&order, &stage, feedback.clone()));
                        }
                        Envelope::ProofDone {
                            order,
                            stage,
                            session,
                            attempt,
                            passed,
                            quality,
                            failure,
                            failure_reason,
                        } => {
                            core.on_proof_done(&order, &stage, &session, attempt, ProofOutcome { passed, quality, failure, failure_reason });
                        }
                        Envelope::NextStep { order, stage, reply } => {
                            let _ = reply.send(core.next_step(&order, &stage));
                        }
                        Envelope::IntentState(reply) => {
                            let _ = reply.send(core.intent_state());
                        }
                        Envelope::RegisterSigner { session, seed, reply } => {
                            core.register_session_signer(&session, seed);
                            let _ = reply.send(());
                        }
                        Envelope::SessionSeed { session, reply } => {
                            let _ = reply.send(core.session_seed(&session));
                        }
                    }
                }
            })
            .map_err(|e| KernelError::Io(IoFailure::from(e)))?;
        Ok(Self {
            sender,
            join: Some(join),
        })
    }

    fn call<T>(&self, make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope) -> Result<T, KernelError> {
        let (tx, rx) = std::sync::mpsc::channel();
        match classify_send(self.sender.try_send(make(tx))) {
            SendOutcome::Sent => {}
            SendOutcome::Full(_) => return Err(KernelError::QueueFull(IoFailure::message("engine mailbox is full".to_string()))),
            SendOutcome::Disconnected => {
                return Err(KernelError::Broken(IoFailure::message("engine actor stopped".to_string())));
            }
        }
        rx.recv()
            .map_err(|_| KernelError::Broken(IoFailure::message("engine actor stopped".to_string())))
    }

    fn call_blocking<T>(&self, make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope) -> Result<T, KernelError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut envelope = make(tx);
        loop {
            match classify_send(self.sender.try_send(envelope)) {
                SendOutcome::Sent => break,
                SendOutcome::Full(returned) => {
                    envelope = returned;
                    std::thread::yield_now();
                }
                SendOutcome::Disconnected => {
                    return Err(KernelError::Broken(IoFailure::message("engine actor stopped".to_string())));
                }
            }
        }
        rx.recv()
            .map_err(|_| KernelError::Broken(IoFailure::message("engine actor stopped".to_string())))
    }

    pub fn send(&self, job: Job) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::Job(job, tx))?
    }

    pub fn apply_intent(&self, event: crate::intent::Event) -> Result<Option<String>, KernelError> {
        self.send(Job {
            command_id: Engine::next_command_id(),
            command: Command::Intent(IntentCmd { event: Box::new(event) }),
            order: String::new(),
        })
    }

    pub fn intent_state(&self) -> crate::intent::State {
        self.call_blocking(Envelope::IntentState).expect("engine actor stopped")
    }

    pub fn register_session_signer(&self, session: &str, seed: [u8; 32]) -> Result<(), KernelError> {
        self.call(|tx| Envelope::RegisterSigner {
            session: session.to_string(),
            seed,
            reply: tx,
        })
    }

    pub fn session_seed(&self, session: &str) -> Result<Option<[u8; 32]>, KernelError> {
        self.call(|tx| Envelope::SessionSeed {
            session: session.to_string(),
            reply: tx,
        })
    }

    pub fn send_batch(&self, jobs: Vec<Job>) -> Vec<Result<Option<String>, KernelError>> {
        let count = jobs.len();
        match self.call(|tx| Envelope::Batch(jobs, tx)) {
            Ok(results) => results,
            Err(e) => (0..count).map(|_| Err(e.clone())).collect(),
        }
    }

    pub fn board(&self, order: &str) -> std::sync::Arc<BTreeMap<String, Task>> {
        self.call_blocking(|tx| Envelope::Board(order.to_string(), tx))
            .expect("engine actor stopped")
    }

    pub fn stats(&self) -> (u64, usize, usize, String) {
        self.call_blocking(Envelope::Stats).expect("engine actor stopped")
    }

    pub fn order_ids(&self) -> Vec<String> {
        self.call_blocking(Envelope::OrderIds).expect("engine actor stopped")
    }

    pub fn checkpoint(&self) -> Result<(), KernelError> {
        self.call(Envelope::Checkpoint)?
    }

    pub fn done_stage(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::DoneStage {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn settle(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.settle_as(order, stage, "")
    }

    pub fn settle_as(&self, order: &str, stage: &str, session: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::Settle {
            order: order.to_string(),
            stage: stage.to_string(),
            session: session.to_string(),
            reply: tx,
        })?
    }

    pub fn settle_all(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::SettleAll {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn release_stage(&self, order: &str, stage: &str, session: &str, reason: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ReleaseStage {
            order: order.to_string(),
            stage: stage.to_string(),
            session: session.to_string(),
            reason: reason.to_string(),
            reply: tx,
        })?
    }

    pub fn prove_and_done(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ProveAndDone {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn ready_lines(&self, line: &str) -> Vec<String> {
        self.call_blocking(|tx| Envelope::ReadyLines {
            line: line.to_string(),
            reply: tx,
        })
        .expect("engine actor stopped")
    }

    pub fn prove_step(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ProveStep {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn next_step(&self, order: &str, stage: &str) -> Option<Step> {
        self.call(|tx| Envelope::NextStep {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })
        .expect("engine actor stopped")
    }

    pub fn close(&mut self) -> Result<(), KernelError> {
        let result = self.call(Envelope::Close)?;
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        result
    }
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
        let mut queue = BoundedQueue { len: 0, cap, disconnected: false };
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
        let mut queue = BoundedQueue { len: 0, cap: 2, disconnected: false };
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
        let mut queue = BoundedQueue { len: 2, cap: 2, disconnected: false };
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

    use crate::transitions::{TaskState, TRANSITIONS};

    fn tmpdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wsrust-{}-{}-{:?}", name, std::process::id(), std::time::SystemTime::now()));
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
        assert_eq!(crate::transitions::legal_from("OfferStage"), &[TaskState::Ready]);
        assert_eq!(crate::transitions::legal_from("ExpireStage"), &[TaskState::Offered, TaskState::Taken]);
        assert_eq!(crate::transitions::legal_from("RetractStage"), &[TaskState::Blocked, TaskState::Ready]);
        assert!(crate::transitions::legal_from("Nope").is_empty());
        assert_eq!(crate::transitions::TASK_STATES.len(), 9);
    }

    #[test]
    fn engine_lifecycle_and_recovery() {
        let dir = tmpdir("lifecycle");
        let mut engine = Engine::open(&dir, 1000).unwrap();
        let jobs = vec![
            plan("s1", &[]),
            Job { command_id: "offer1".into(), command: Command::Offer(OfferCmd { stage: "s1".into(), session: "plan-opencode".into(), intent: None , pubkey: String::new(), sig: String::new()}), order: "900".into() },
            Job { command_id: "take1".into(), command: Command::Take(TakeCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1 , pubkey: String::new(), sig: String::new()}), order: "900".into() },
            Job { command_id: "commit1".into(), command: Command::Commit(CommitCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into() , pubkey: String::new(), sig: String::new()}), order: "900".into() },
            Job { command_id: "handin1".into(), command: Command::HandIn(HandInCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, changes: vec![Proven::from_proof("change-1".into())] , pubkey: String::new(), sig: String::new()}), order: "900".into() },
        ];
        let results = engine.send_batch(jobs);
        assert!(results.iter().all(|r| matches!(r, Ok(None))), "results: {results:?}");
        assert_eq!(engine.board("900")["s1"].state, TaskState::HandedIn);
        engine.close().unwrap();
        drop(engine);

        let mut reopened = Engine::open(&dir, 1000).unwrap();
        assert_eq!(reopened.board("900")["s1"].state, TaskState::HandedIn);
        let dup = reopened.send(Job { command_id: "commit1".into(), command: Command::Commit(CommitCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into() , pubkey: String::new(), sig: String::new()}), order: "900".into() });
        assert!(matches!(dup, Ok(None)), "dedup replay must return original outcome: {dup:?}");
        assert_eq!(reopened.board("900")["s1"].changes.len(), 1);
        reopened.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn dedup_offer_take(engine: &mut Engine, session: &str, attempt: u32, tag: &str) {
        let offer = Job { command_id: format!("o{tag}"), order: "900".into(), command: Command::Offer(OfferCmd { stage: "s1".into(), session: session.into(), intent: None, pubkey: String::new(), sig: String::new() }) };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job { command_id: format!("t{tag}"), order: "900".into(), command: Command::Take(TakeCmd { stage: "s1".into(), session: session.into(), attempt, pubkey: String::new(), sig: String::new() }) };
        assert!(engine.send(take).unwrap().is_none(), "take accepted");
    }

    fn dedup_rej_commit() -> Job {
        Job { command_id: "rej-commit".into(), order: "900".into(), command: Command::Commit(CommitCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, change: "change-1".into(), pubkey: String::new(), sig: String::new() }) }
    }

    #[test]
    fn dedup_refused_survives_checkpoint_reopen() {
        let dir = tmpdir("dedup-refused");
        let commit = dedup_rej_commit();
        let first = {
            let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
            assert!(engine.send(plan("s1", &[])).unwrap().is_none());
            let refused = engine.send(dedup_rej_commit()).unwrap().expect("commit before take must refuse");
            assert!(refused.contains("沒有憑證"), "capability refusal named: {refused}");
            engine.checkpoint().unwrap();
            refused
        };
        let mut reopened = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
        dedup_offer_take(&mut reopened, "sess-1", 1, "1");
        let resent = reopened.send(commit).unwrap();
        assert_eq!(resent.as_deref(), Some(first.as_str()), "cached refusal returned verbatim after reopen, not re-evaluated");
        assert!(reopened.board("900")["s1"].changes.is_empty(), "refused commit never applied");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dedup_archive_cleanup_drops_stage_refusals() {
        let dir = tmpdir("dedup-archive");
        let mut engine = Engine::open_no_sync(&dir, 95_000_000).unwrap();
        assert!(engine.send(plan("s1", &[])).unwrap().is_none());
        let first_refusal = engine.send(dedup_rej_commit()).unwrap().expect("early commit refuses");
        dedup_offer_take(&mut engine, "sess-1", 1, "1");
        let commit = Job { command_id: "commit1".into(), order: "900".into(), command: Command::Commit(CommitCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, change: "change-1".into(), pubkey: String::new(), sig: String::new() }) };
        assert!(engine.send(commit).unwrap().is_none(), "commit applies");
        let handin = Job { command_id: "handin1".into(), order: "900".into(), command: Command::HandIn(HandInCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, changes: vec![Proven::from_proof("change-1".into())], pubkey: String::new(), sig: String::new() }) };
        assert!(engine.send(handin).unwrap().is_none(), "handin applies");
        let seed = [11u8; 32];
        let judge_pubkey = hex_encode(&ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes());
        engine.register_session_signer("judge-1", seed);
        engine.sessions.insert("judge-1".into(), judge_pubkey.clone());
        let mut accept_cmd = Command::Accept(AcceptCmd { stage: "s1".into(), session: "judge-1".into(), pubkey: judge_pubkey, sig: String::new(), sealed: Vec::new() });
        engine.sign_with_session_seed("judge-1", "acc1", "900", &mut accept_cmd);
        assert!(engine.send(Job { command_id: "acc1".into(), order: "900".into(), command: accept_cmd }).unwrap().is_none(), "accept applies");
        assert!(engine.send(Job { command_id: "m1".into(), order: "900".into(), command: Command::Merge(MergeCmd { stage: "s1".into(), commit: "merge-1".into() }) }).unwrap().is_none(), "merge applies");
        assert!(engine.send(Job { command_id: "arc1".into(), order: "900".into(), command: Command::Archive(ArchiveCmd { stage: "s1".into() }) }).unwrap().is_none(), "archive applies");
        engine.checkpoint().unwrap();
        let cp_text = std::fs::read_to_string(dir.join("checkpoint.json")).unwrap();
        let cp_value: serde_json::Value = serde_json::from_str(&cp_text).unwrap();
        let refused = cp_value["orders"]["900"]["dedup_refused"].as_array().cloned().unwrap_or_default();
        assert!(refused.is_empty(), "archived stage refusals cleaned from checkpoint: {refused:?}");
        drop(engine);
        let mut reopened = Engine::open_no_sync(&dir, 95_000_000).unwrap();
        let resent = reopened.send(dedup_rej_commit()).unwrap();
        assert_ne!(resent.as_deref(), Some(first_refusal.as_str()), "cleaned refusal re-evaluates against archived state");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn landlock_degrade_classification_and_counter() {
        let before = Engine::landlock_degrade_count();
        assert!(Engine::landlock_degraded_for(Err(std::io::Error::from_raw_os_error(libc::ENOSYS))));
        assert!(Engine::landlock_degraded_for(Err(std::io::Error::from_raw_os_error(libc::EOPNOTSUPP))));
        assert!(Engine::landlock_degraded_for(Err(std::io::Error::from_raw_os_error(libc::EINVAL))));
        assert_eq!(Engine::landlock_degrade_count(), before + 3);
        assert!(!Engine::landlock_degraded_for(Err(std::io::Error::from_raw_os_error(libc::EPERM))));
        assert!(!Engine::landlock_degraded_for(Err(std::io::Error::from_raw_os_error(libc::EACCES))));
        assert_eq!(Engine::landlock_degrade_count(), before + 3, "policy errors stay fail-closed without degradation");
    }

    #[test]
    fn secret_file_is_0600_and_stable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir("secretmode");
        let engine = Engine::open(&dir, 1000).unwrap();
        let first = std::fs::read_to_string(dir.join("secret")).unwrap();
        assert_eq!(first.trim().len(), 64);
        let mode = std::fs::metadata(dir.join("secret")).unwrap().permissions().mode() & 0o777;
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
            let handles: Vec<_> = (0..8).map(|_| scope.spawn(|| load_or_create_secret(&path))).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let first = results[0].as_ref().unwrap().clone();
        assert_eq!(first.len(), 32);
        for result in &results {
            assert_eq!(result.as_ref().unwrap(), &first);
        }
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_empty_file_is_corrupt() {
        let dir = tmpdir("secretempty");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret");
        std::fs::write(&path, "").unwrap();
        assert!(matches!(load_or_create_secret(&path), Err(KernelError::SecretCorrupt)));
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
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_pubkey_derives_from_secret_seed() {
        let dir = tmpdir("enginepubkey");
        let engine = Engine::open(&dir, 1000).unwrap();
        let text = std::fs::read_to_string(dir.join("secret")).unwrap();
        let seed_bytes = hex_decode(&text).unwrap();
        let seed: [u8; 32] = seed_bytes.as_slice().try_into().unwrap();
        assert_eq!(engine.engine_pubkey_hex(), ed25519_pubkey_hex_from_seed(&seed));
        let sig = ed25519_sign_hex(&seed, b"ws-test");
        assert!(ed25519_verify_hex(&engine.engine_pubkey_hex(), b"ws-test", &sig));
        assert!(!ed25519_verify_hex(&engine.engine_pubkey_hex(), b"ws-other", &sig));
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
            let cap = engine.mint_capability("900", "s1", "sess", 1, "2026-12-12T00:00:00.000Z", "");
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
        let plan = PlanCmd { stage: "s1".into(), line: "feature".into(), run: "sleep 10".into(), outcome: "slow".into(), ..Default::default() };
        assert!(handle.send(Job { command_id: "p1".into(), command: Command::Plan(plan), order: "900".into() }).unwrap().is_none());
        let offer_reply = handle.send(Job {
            command_id: "o1".into(),
            command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w".into(), intent: None ,
            pubkey: String::new(),
            sig: String::new(),}),
            order: "900".into(),
        });
        assert!(offer_reply.unwrap().is_none());
        let take_reply = handle.send(Job {
            command_id: "t1".into(),
            command: Command::Take(TakeCmd { stage: "s1".into(), session: "w".into(), attempt: 1 ,
            pubkey: String::new(),
            sig: String::new(),}),
        
            order: "900".into(),});
        assert!(take_reply.unwrap().is_none());
        let (tx, rx) = std::sync::mpsc::channel();
        handle
            .sender
            .send(Envelope::ProveAndDone { order: "900".into(), stage: "s1".into(), reply: tx })
            .unwrap();
        for _ in 0..QUEUE_CAPACITY {
            let (btx, _brx) = std::sync::mpsc::channel();
            handle.sender.try_send(Envelope::Board("900".into(), btx)).expect("queue has room");
        }
        let err = handle
            .send(Job {
                command_id: "overflow".into(),
                command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w2".into(), intent: None ,
            pubkey: String::new(),
            sig: String::new(),}),
            
            order: "900".into(),})
            .unwrap_err();
        assert!(matches!(err, KernelError::QueueFull(_)), "full mailbox refuses typed: {err:?}");
        let proved = rx.recv_timeout(std::time::Duration::from_secs(30)).expect("actor finishes prove");
        assert!(proved.unwrap().is_none(), "queued prove still completes after drain");
        handle.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn background_prove_failure_surfaces_in_stats() {
        let dir = tmpdir("provefail");
        let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).unwrap();
        let plan = PlanCmd { stage: "s1".into(), line: "feature".into(), run: "false".into(), outcome: "x".into(), ..Default::default() };
        assert!(engine.send(Job { command_id: "p1".into(), command: Command::Plan(plan), order: "900".into() }).unwrap().is_none());
        assert!(engine.send(Job { command_id: "o1".into(), command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w".into(), intent: None ,
            pubkey: String::new(),
            sig: String::new(),}), order: "900".into() }).unwrap().is_none());
        assert!(engine.send(Job { command_id: "t1".into(), command: Command::Take(TakeCmd { stage: "s1".into(), session: "w".into(), attempt: 1 ,
            pubkey: String::new(),
            sig: String::new(),}), order: "900".into() }).unwrap().is_none());
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let ack = engine.begin_prove("900", "s1", tx).unwrap();
        assert!(ack.is_some());
        match rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(Envelope::ProofDone { order, stage, session, attempt, passed, quality, .. }) => {
                engine.on_proof_done(&order, &stage, &session, attempt, ProofOutcome { passed, quality, failure: None, failure_reason: String::new() });
            }
            Ok(_) => panic!("expected ProofDone variant"),
            Err(e) => panic!("expected ProofDone, got {e:?}"),
        }
        assert!(engine.stats().3.contains("s1"), "prove failure visible in stats");
    }

    fn landlock_usable() -> bool {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new("true");
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                Engine::landlock_prove_sandbox()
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
        let escape = "/home/eouzoe/landlock-escape-marker";
        let _ = std::fs::remove_file(escape);
        let plan = PlanCmd {
            stage: "s1".into(),
            line: "feature".into(),
            run: "true".into(),
            outcome: "x".into(),
            conditions: vec![crate::orderdef::ConditionDef {
                id: "c-escape".into(),
                kind: crate::orderdef::ConditionKind::Example { run: format!("touch {escape}") },
            }],
            ..Default::default()
        };
        assert!(engine.send(Job { command_id: "p1".into(), command: Command::Plan(plan), order: "900".into() }).unwrap().is_none());
        assert!(engine.send(Job { command_id: "o1".into(), command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w".into(), intent: None , pubkey: String::new(), sig: String::new()}), order: "900".into() }).unwrap().is_none());
        assert!(engine.send(Job { command_id: "t1".into(), command: Command::Take(TakeCmd { stage: "s1".into(), session: "w".into(), attempt: 1 , pubkey: String::new(), sig: String::new()}), order: "900".into() }).unwrap().is_none());
        let reply = engine.prove_and_done("900", "s1").unwrap();
        assert!(reply.is_some(), "escape write refused by sandbox");
        assert!(!std::path::Path::new(escape).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn queue_full_is_typed_refusal_not_block() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);
        let (reply_tx, _reply_rx) = std::sync::mpsc::channel();
        tx.try_send(Envelope::Stats(reply_tx)).unwrap();
        let handle = EngineHandle { sender: tx, join: None };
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
        assert!(src.send(Job { command_id: "p1".into(), command: Command::Plan(plan), order: "900".into() }).unwrap().is_none());
        assert!(src.send(Job { command_id: "o1".into(), command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w".into(), intent: None , pubkey: String::new(), sig: String::new()}), order: "900".into() }).unwrap().is_none());
        assert!(src.send(Job { command_id: "t1".into(), command: Command::Take(TakeCmd { stage: "s1".into(), session: "w".into(), attempt: 1 , pubkey: String::new(), sig: String::new()}), order: "900".into() }).unwrap().is_none());
        let text = src.journal.as_ref().unwrap().read_all();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(lines.len() >= 3, "need at least three chained records");
        let gapped = [lines[0], lines[2]].join("\n") + "\n";
        let gap_dir = tmpdir("seqgap-gap");
        let mut gap_engine = Engine::open_memory(&gap_dir, 1_000_000_000).unwrap();
        assert!(
            matches!(gap_engine.replay_journal(&gapped, 0), Err(KernelError::HashChainBroken { .. })),
            "middle record removal must break the chain closed"
        );
        let duplicated = [lines[0], lines[1], lines[1], lines[2]].join("\n") + "\n";
        let dup_dir = tmpdir("seqgap-dup");
        let mut dup_engine = Engine::open_memory(&dup_dir, 1_000_000_000).unwrap();
        assert!(
            matches!(dup_engine.replay_journal(&duplicated, 0), Err(KernelError::HashChainBroken { .. })),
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
        let quality = Engine::execute_conditions(&conditions, "").expect("measure executes");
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
            },
        );
        assert!(engine.record_quality("900", "s1", quality).unwrap().is_none());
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
            matches!(Engine::open_memory(&dir, 1_000_000_000), Err(KernelError::Checkpoint(_))),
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
        assert!(engine.record_quality("900", "s1", ratchet_quality(&["a"], 10)).unwrap().is_none(), "generation 1 records");
        assert!(engine.record_quality("900", "s1", ratchet_quality(&["a", "b"], 5)).unwrap().is_none(), "generation 2 adds a pass and improves");
        let refusal = engine
            .record_quality("900", "s1", ratchet_quality(&["a"], 7))
            .unwrap()
            .expect("generation 3 loses pass b and regresses n=5 to 7");
        assert!(refusal.contains("通過的條件 b 不見了"), "lost pass named: {refusal}");
        assert!(refusal.contains("指標 n 從 5 變成 7"), "metric regression against historical best named: {refusal}");
        assert!(engine.record_quality("900", "s1", ratchet_quality(&["a", "b"], 5)).unwrap().is_none(), "equal to historical best passes");
        assert!(engine.record_quality("900", "s1", ratchet_quality(&["a", "b", "c"], 3)).unwrap().is_none(), "new pass and improvement passes");
    }

    #[test]
    fn ratchet_accept_rechecks_cumulative_best() {
        let mut engine = ratchet_engine_memory("ratchet-accept");
        assert!(engine.record_quality("900", "s1", ratchet_quality(&["a"], 10)).unwrap().is_none());
        assert!(engine.record_quality("900", "s1", ratchet_quality(&["a", "b"], 5)).unwrap().is_none());
        {
            let state = engine.order_state("900");
            let task = state.stages.get_mut("s1").expect("stage exists");
            let mut forged = ratchet_quality(&["a"], 7);
            forged.sig = String::new();
            task.quality = Some(forged);
        }
        let seed = [7u8; 32];
        let pubkey = hex_encode(&ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes());
        engine.register_session_signer("accepter", seed);
        engine.sessions.insert("accepter".into(), pubkey.clone());
        let mut command = Command::Accept(AcceptCmd { stage: "s1".into(), session: "accepter".into(), pubkey, sig: String::new(), sealed: Vec::new() });
        engine.sign_with_session_seed("accepter", "acc1", "900", &mut command);
        let reply = engine.send(Job { command_id: "acc1".into(), order: "900".into(), command }).expect("accept job runs");
        let refusal = reply.expect("accept must refuse regressed current quality");
        assert!(refusal.contains("品質棘輪不通過"), "accept ratchet gate named: {refusal}");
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
            assert!(engine.record_quality("900", "s1", ratchet_quality(&["a"], 10)).unwrap().is_none());
            assert!(engine.record_quality("900", "s1", ratchet_quality(&["a", "b"], 5)).unwrap().is_none());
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
        assert!(refusal.contains("指標 n 從 5 變成 7"), "regression named after reopen: {refusal}");
        assert!(reopened.record_quality("900", "s1", ratchet_quality(&["a", "b"], 5)).unwrap().is_none(), "equal passes after reopen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn purify_setup(tag: &str, engine_name: &str) -> (Engine, PathBuf, PathBuf) {
        purify_setup_inner(tag, engine_name, false)
    }

    fn purify_setup_inner(tag: &str, engine_name: &str, explicit_root: bool) -> (Engine, PathBuf, PathBuf) {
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
            command: Command::Offer(OfferCmd { stage: "s1".into(), session: "sess-1".into(), pubkey: String::new(), sig: String::new(), intent: None }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job {
            command_id: format!("t{tag}"),
            order: "900".into(),
            command: Command::Take(TakeCmd { stage: "s1".into(), session: "sess-1".into(), attempt, pubkey: String::new(), sig: String::new() }),
        };
        assert!(engine.send(take).unwrap().is_none(), "take accepted");
    }

    #[test]
    fn purify_missing_baseline_refuses_when_fence_declared() {
        let (mut engine, ws, _) = purify_setup("purify-missing", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        engine.baselines.remove(&("900".into(), "s1".into()));
        let verdict = engine.purify_check("900", "s1");
        assert_eq!(verdict, PurifyVerdict::NoBaseline, "declared fence without baseline must refuse");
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
        assert_eq!(reopened.purify_check("900", "s1"), PurifyVerdict::Pass, "inside-fence change passes after reopen");
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        let verdict = reopened.purify_check("900", "s1");
        assert!(matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")), "overreach after reopen must refuse: {verdict:?}");
        std::fs::remove_file(ws.join("outside.txt")).unwrap();
        std::fs::write(ws.join("ignored.txt"), "changed\n").unwrap();
        let verdict = reopened.purify_check("900", "s1");
        assert!(matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "ignored.txt")), "gitignored-path change must refuse: {verdict:?}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_repeat_take_does_not_launder_overreach() {
        let (mut engine, ws, _) = purify_setup("purify-launder", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        let release = Job {
            command_id: "rel1".into(),
            order: "900".into(),
            command: Command::Release(ReleaseCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, reason: "先處理變更".into(), pubkey: String::new(), sig: String::new() }),
        };
        assert!(engine.send(release).unwrap().is_none(), "release accepted");
        let offer = Job {
            command_id: "o2".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd { stage: "s1".into(), session: "sess-1".into(), pubkey: String::new(), sig: String::new(), intent: None }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "second offer accepted");
        let take2 = Job {
            command_id: "t2".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 2, pubkey: String::new(), sig: String::new() }),
        };
        let reply = engine.send(take2).unwrap();
        let refusal = reply.expect("repeat take must refuse to absorb overreach into a fresh baseline");
        assert!(refusal.contains("淨化基線覆寫拒絕"), "overwrite refusal named: {refusal}");
        let verdict = engine.purify_check("900", "s1");
        assert!(matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")), "original baseline still flags the overreach: {verdict:?}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_explicit_workspace_root_is_honored() {
        let (mut engine, ws, _) = purify_setup_inner("purify-root", "inner/.work-system-rust", true);
        purify_offer_take(&mut engine, 1, "1");
        std::fs::write(ws.join("outside.txt"), "x").unwrap();
        let verdict = engine.purify_check("900", "s1");
        assert!(matches!(&verdict, PurifyVerdict::Violated(over) if over.iter().any(|p| p == "outside.txt")), "overreach in the explicit workspace root must refuse: {verdict:?}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn purify_take_scan_failure_refuses_take() {
        use std::os::unix::fs::PermissionsExt;
        let (mut engine, ws, _) = purify_setup("purify-scanfail", ".work-system-rust");
        std::fs::set_permissions(&ws, std::fs::Permissions::from_mode(0o000)).unwrap();
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd { stage: "s1".into(), session: "sess-1".into(), pubkey: String::new(), sig: String::new(), intent: None }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job {
            command_id: "t1".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, pubkey: String::new(), sig: String::new() }),
        };
        let reply = engine.send(take).unwrap();
        std::fs::set_permissions(&ws, std::fs::Permissions::from_mode(0o755)).unwrap();
        let refusal = reply.expect("take must refuse when baseline scan fails");
        assert!(refusal.contains("淨化基線掃描失敗"), "typed refusal named: {refusal}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn executor_duplicate_prove_refuses_while_in_flight() {
        let (mut engine, ws, _) = purify_setup("executor-dup", ".work-system-rust");
        purify_offer_take(&mut engine, 1, "1");
        let (tx, _rx) = std::sync::mpsc::sync_channel(8);
        let first = engine.begin_prove("900", "s1", tx.clone()).unwrap().expect("first begin_prove starts");
        assert!(first.contains("背景開始"), "first prove started: {first}");
        let second = engine.begin_prove("900", "s1", tx.clone()).unwrap().expect("second begin_prove replies");
        assert!(second.contains("在途"), "duplicate prove must refuse as in-flight: {second}");
        let sync_reply = engine.prove_and_done("900", "s1").unwrap().expect("sync prove replies");
        assert!(sync_reply.contains("在途"), "sync prove must refuse while background prove in flight: {sync_reply}");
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
            assert!(std::time::Instant::now() < deadline, "feedback drop never became visible in stats: {:?}", engine.stats().3);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn executor_big_output_completes_with_correct_stamp() {
        unsafe { std::env::set_var("WS_PROVE_TIMEOUT_SECS", "3") };
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "big".into(),
            kind: crate::orderdef::ConditionKind::Example { run: "head -c 200000 /dev/zero | tr '\\0' 'x'".into() },
        }];
        let result = Engine::execute_conditions(&conditions, "");
        unsafe { std::env::remove_var("WS_PROVE_TIMEOUT_SECS") };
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
        unsafe { std::env::set_var("WS_PROVE_TIMEOUT_SECS", "1") };
        let result = Engine::execute_conditions(&conditions, "");
        unsafe { std::env::remove_var("WS_PROVE_TIMEOUT_SECS") };
        let failure = result.expect_err("hanging check must time out");
        assert_eq!(failure.kind, FailKind::Timeout);
        let pid: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            if !alive {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "grandchild {pid} survived timeout kill");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn executor_absence_fifo_times_out() {
        let dir = tmpdir("executor-fifo");
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("events.fifo");
        let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(status.success());
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "no-events".into(),
            kind: crate::orderdef::ConditionKind::Absence { pattern: "x".into(), paths: vec![fifo.display().to_string()] },
        }];
        unsafe { std::env::set_var("WS_PROVE_TIMEOUT_SECS", "2") };
        let result = Engine::execute_conditions(&conditions, "");
        unsafe { std::env::remove_var("WS_PROVE_TIMEOUT_SECS") };
        let failure = result.expect_err("absence scan on a fifo must time out instead of hanging");
        assert_eq!(failure.kind, FailKind::Timeout);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decideprove_manual_only_execution_refuses() {
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "c-manual".into(),
            kind: crate::orderdef::ConditionKind::Manual { why: "需要人看".into() },
        }];
        let failure = Engine::execute_conditions(&conditions, "").expect_err("manual-only proof must refuse with zero executed evidence");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(failure.reason.contains("沒有執行型證據"), "reason named: {}", failure.reason);
    }

    #[test]
    fn decideprove_empty_conditions_without_run_refuses() {
        let failure = Engine::execute_conditions(&[], "").expect_err("undeclared conditions without a legacy run must refuse");
        assert_eq!(failure.kind, FailKind::Condition);
        assert!(failure.reason.contains("未宣告條件"), "reason named: {}", failure.reason);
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
        assert!(matches!(opened, Err(KernelError::Checkpoint(_))), "empty digest must refuse restore, got ok={}", opened.is_ok());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn storagefix_rolled_back_checkpoint_epoch_refuses_restore() {
        let (mut engine, ws, edir) = purify_setup("storagefix-epoch", ".work-system-rust");
        engine.credential_epoch = 5;
        let seed = [3u8; 32];
        let pubkey = hex_encode(&ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes());
        engine.register_session_signer("sess-1", seed);
        engine.sessions.insert("sess-1".into(), pubkey.clone());
        let mut offer_cmd = Command::Offer(OfferCmd { stage: "s1".into(), session: "sess-1".into(), pubkey: pubkey.clone(), sig: String::new(), intent: None });
        engine.sign_with_session_seed("sess-1", "o1", "900", &mut offer_cmd);
        assert!(engine.send(Job { command_id: "o1".into(), order: "900".into(), command: offer_cmd }).unwrap().is_none(), "signed offer accepted");
        let mut take_cmd = Command::Take(TakeCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, pubkey: pubkey.clone(), sig: String::new() });
        engine.sign_with_session_seed("sess-1", "t1", "900", &mut take_cmd);
        assert!(engine.send(Job { command_id: "t1".into(), order: "900".into(), command: take_cmd }).unwrap().is_none(), "signed take accepted");
        engine.checkpoint().unwrap();
        let mut refresh_cmd = Command::Refresh(RefreshCmd { stage: "s1".into(), session: "sess-1".into(), attempt: 1, pubkey: pubkey.clone(), sig: String::new() });
        engine.sign_with_session_seed("sess-1", "r1", "900", &mut refresh_cmd);
        assert!(engine.send(Job { command_id: "r1".into(), order: "900".into(), command: refresh_cmd }).unwrap().is_none(), "signed refresh accepted");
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
        assert!(before > 1, "changed scans accumulate blobs before GC: {before}");
        engine.checkpoint().unwrap();
        let after = blob_count(&blobs);
        assert_eq!(after, 1, "checkpoint GC keeps only baseline-referenced blobs");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn prove_child_no_new_privs() {
        let conditions = vec![crate::orderdef::ConditionDef {
            id: "nnp".into(),
            kind: crate::orderdef::ConditionKind::Example { run: "grep '^NoNewPrivs:' /proc/self/status".into() },
        }];
        let quality = Engine::execute_conditions(&conditions, "").expect("prove spawn works");
        assert_eq!(quality.evidence["nnp"].output_sha256, sha256_hex(b"NoNewPrivs:\t1\n"), "prove child must carry NO_NEW_PRIVS");
    }

    #[test]
    fn engine_dir_absolutize_rules() {
        let rel = Path::new(".work-system-rust");
        assert_eq!(
            Engine::absolutize_engine_dir_with(rel, Some(Path::new("/work/ws")), Some(Path::new("/opt/bin"))),
            PathBuf::from("/work/ws/.work-system-rust")
        );
        assert_eq!(
            Engine::absolutize_engine_dir_with(Path::new("/abs/engine"), Some(Path::new("/work/ws")), None),
            PathBuf::from("/abs/engine")
        );
        assert_eq!(
            Engine::absolutize_engine_dir_with(rel, None, Some(Path::new("/opt/bin"))),
            PathBuf::from("/opt/bin/.work-system-rust")
        );
        assert_eq!(Engine::absolutize_engine_dir_with(rel, None, None), PathBuf::from(".work-system-rust"));
    }
}

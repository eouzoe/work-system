use crate::errors::{IoFailure, KernelError};
use crate::model::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_DRAIN_JOBS: usize = 1024;
const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000000000000000";

/// Wire DTO for journal/MCP serialization only. Commands never carry
/// this bag; each variant below has its own input type so a typo'd
/// field is a compile error, not an empty string at runtime.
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CapabilityPayload {
    pub attempt: u32,
    #[serde(rename = "expiresAt")]
    pub expires_at: u64,
    pub nonce: String,
    pub order: String,
    pub session: String,
    pub stage: String,
}

#[derive(Clone, Debug)]
pub struct Capability {
    pub consumed: HashSet<String>,
    pub digest: String,
    pub payload: CapabilityPayload,
    /// Monotonic deadline (primary expiry clock). None after replay or
    /// checkpoint restore, where only the wall-clock payload expiry
    /// can be reconstructed.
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
    /// Intent projection checkpoint. Default keeps pre-intent
    /// v2 checkpoints readable (their intent side replays from
    /// journal intent events after the checkpoint seq).
    #[serde(default)]
    intent: crate::intent::State,
    /// SHA-256 of this checkpoint serialized with digest empty.
    /// Default keeps pre-digest v2 checkpoints readable (their
    /// integrity rests on the journal hash chain alone).
    #[serde(default)]
    digest: String,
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
}

struct OrderState {
    dedup: HashMap<String, Option<String>>,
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
    pub line: String,
    pub run: String,
    pub outcome: String,
    pub needs: Vec<String>,
    pub order_title: Option<String>,
    pub order_line: Option<String>,
    pub conditions: Vec<crate::orderdef::ConditionDef>,
    pub deliverables: Vec<crate::orderdef::Deliverable>,
    pub change_defs: Vec<crate::orderdef::ChangeDef>,
    /// Said ids this stage answers. Admission checks every id is
    /// already classified in the intent projection of the journal.
    pub said: Vec<String>,
    /// Purification fence: paths (or directory prefixes ending in
    /// '/') the sandbox diff may touch. Empty means no fence.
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
    /// Optional anomaly intent, routed before the offer applies
    /// (see router::route_anomaly). Admission-only: refused offers
    /// are never journaled, and replayed offers carry no intent.
    pub intent: Option<crate::router::AnomalyInput>,
}

#[derive(Clone, Debug, Default)]
pub struct TakeCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
}

#[derive(Clone, Debug, Default)]
pub struct CommitCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub change: String,
}

/// A change id carrying proof it passed verification. The value can
/// only be minted inside the engine (proof success or fold replay);
/// it serializes for the journal but deliberately does not
/// deserialize, so wire input can never forge one.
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

/// One interpreter step for a stage. Prove runs the recorded check
/// off the actor thread; Settle walks accept/merge/archive.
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
}

#[derive(Clone, Debug, Default)]
pub struct AcceptCmd {
    pub stage: String,
    /// Accepter session. Empty is the engine-internal settle
    /// path; a named session equal to the task owner is refused.
    pub session: String,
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
            Command::Expire(c) => &c.stage,
            Command::FailMerge(c) => &c.stage,
            Command::Retract(c) => &c.stage,
            Command::Intent(_) => "",
        }
    }

    /// (stage, session, attempt, change) for capability-gated commands.
    /// Release carries no change id; its slot stays empty exactly as the
    /// legacy bag-shaped input behaved.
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
            Command::Accept(c) => wire.session = c.session.clone(),
            Command::Offer(c) => wire.session = c.session.clone(),
            Command::Take(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
            }
            Command::Commit(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.change = c.change.clone();
            }
            Command::HandIn(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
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
            "OfferStage" => Command::Offer(OfferCmd { stage: wire.stage, session: wire.session, intent: None }),
            "TakeStage" => Command::Take(TakeCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt }),
            "CommitChange" => Command::Commit(CommitCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt, change: wire.change }),
            "HandIn" => Command::HandIn(HandInCmd {
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                changes: if wire.change.is_empty() {
                    Vec::new()
                } else {
                    wire.change.split(',').map(|s| Proven::from_proof(s.to_string())).collect()
                },
            }),
            "AcceptStage" => Command::Accept(AcceptCmd { stage: wire.stage, session: wire.session }),
            "MergeStage" => Command::Merge(MergeCmd { stage: wire.stage, commit: wire.commit }),
            "ArchiveStage" => Command::Archive(ArchiveCmd { stage: wire.stage }),
            "RejectStage" => Command::Reject(RejectCmd { stage: wire.stage, reason: wire.reason }),
            "RepairStage" => Command::Repair(RepairCmd { stage: wire.stage, cause: wire.cause }),
            "ReleaseStage" => Command::Release(ReleaseCmd { stage: wire.stage, session: wire.session, attempt: wire.attempt, reason: wire.reason }),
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

pub struct Engine {
    baselines: HashMap<(String, String), BTreeMap<String, crate::snapshot::ManifestEntry>>,
    intent: crate::intent::State,
    broken: Option<KernelError>,
    capabilities: HashMap<String, Capability>,
    checkpoint_every: u64,
    dir: PathBuf,
    journal: Option<Box<dyn crate::journal::Journal>>,
    jobs: VecDeque<Job>,
    last_hash: String,
    orders: HashMap<String, OrderState>,
    pending: Vec<String>,
    secret_bytes: Vec<u8>,
    seq: u64,
    since_checkpoint: u64,
    sync_key_nodes: bool,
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

fn load_or_create_secret(path: &Path) -> Result<Vec<u8>, KernelError> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    if path.exists() {
        let text = std::fs::read_to_string(path)?;
        let bytes = hex_decode(&text).map_err(|_| KernelError::SecretCorrupt)?;
        if bytes.len() != 32 {
            return Err(KernelError::SecretCorrupt);
        }
        return Ok(bytes);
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
            let text = std::fs::read_to_string(path)?;
            let existing = hex_decode(&text).map_err(|_| KernelError::SecretCorrupt)?;
            if existing.len() != 32 {
                return Err(KernelError::SecretCorrupt);
            }
            Ok(existing)
        }
        Err(e) => Err(KernelError::Io(e.into())),
    }
}

fn record_hash(line: &JournalLine) -> String {
    let mut probe = line.clone();
    probe.hash = String::new();
    sha256_hex(serde_json::to_string(&probe).unwrap_or_default().as_bytes())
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
        // Production default is FileJournal (storageroot decision:
        // append-only file journal + group fdatasync); dirs that
        // already carry mmap segments stay on MmapJournal.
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
            dir: dir.to_path_buf(),
            journal,
            jobs: VecDeque::new(),
            last_hash: ZERO_HASH.to_string(),
            orders: HashMap::new(),
            pending: Vec::new(),
            secret_bytes,
            seq: 0,
            since_checkpoint: 0,
            sync_key_nodes: true,
        };
        engine.recover()?;
        Ok(engine)
    }

    pub fn open_no_sync(dir: &Path, checkpoint_every: u64) -> Result<Engine, KernelError> {
        let mut engine = Engine::open(dir, checkpoint_every)?;
        engine.sync_key_nodes = false;
        Ok(engine)
    }

    /// Volatile-journal engine for tests and embedding: records live
    /// in a MemoryJournal; only checkpoint.json and the secret are
    /// persisted under dir. Reopening with open_memory recovers from
    /// the checkpoint alone.
    pub fn open_memory(dir: &Path, checkpoint_every: u64) -> Result<Engine, KernelError> {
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
            dir: dir.to_path_buf(),
            journal: Some(Box::new(crate::journal::MemoryJournal::new())),
            jobs: VecDeque::new(),
            last_hash: ZERO_HASH.to_string(),
            orders: HashMap::new(),
            pending: Vec::new(),
            secret_bytes,
            seq: 0,
            since_checkpoint: 0,
            sync_key_nodes: false,
        };
        engine.recover()?;
        Ok(engine)
    }

    fn order_state(&mut self, order: &str) -> &mut OrderState {
        self.orders.entry(order.to_string()).or_insert_with(OrderState::new)
    }

    fn journal_text(&self) -> String {
        // MmapJournal::read_all is the volatile page-cache scan: acked
        // records are recovered after process death, torn tails stop
        // the scan, and power-loss durability holds only past the
        // committed watermark that key-node syncs advance.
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
                if seq <= checkpoint_seq {
                    continue;
                }
                self.seq = self.seq.max(seq);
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
                    state.dedup.insert(command_id, None);
                    if matches!(kind.as_str(), "CommitChange" | "HandIn" | "ReleaseStage") {
                        let key = format!("{}:{}", order, input.stage);
                        if let Some(cap) = self.capabilities.get_mut(&key) {
                            cap.consumed.insert(format!("{}:{}", kind, input.change));
                        }
                    }
                }
                continue;
            }
            if version != 2 {
                return Err(KernelError::UnsupportedVersion { version });
            }
            let record: JournalLine = serde_json::from_value(value).map_err(|e| KernelError::JournalCorrupt { line: i + 1, detail: e.to_string() })?;
            if record.seq <= checkpoint_seq {
                continue;
            }
            if record.prev != self.last_hash || record.hash != record_hash(&record) {
                return Err(KernelError::HashChainBroken { seq: record.seq });
            }
            self.last_hash = record.hash.clone();
            self.seq = self.seq.max(record.seq);
            if record.typ == "intent" {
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
                let state = self.order_state(&record.order);
                if let Some(task) = state.stages.get_mut(&record.stage) {
                    task.prev_quality = task.quality.take();
                    task.quality = Some(quality);
                }
                state.version += 1;
            } else if record.typ == "credential" {
                let payload = record.payload.ok_or_else(|| KernelError::JournalCorrupt { line: i + 1, detail: "credential without payload".to_string() })?;
                let key = format!("{}:{}", record.order, record.stage);
                self.capabilities.insert(key, Capability { consumed: HashSet::new(), digest: record.digest.clone(), payload, deadline: None });
            } else {
                let input = record.input.clone().unwrap_or_default();
                let command = Command::from_kind_str(&record.kind, input.clone())
                    .ok_or_else(|| KernelError::Refusal(Refusal::UnknownCommand { kind: record.kind.clone() }))?;
                let state = self.order_state(&record.order);
                Self::apply_fold(state, &command, &record.at).map_err(KernelError::Refusal)?;
                state.version += 1;
                state.dedup.insert(record.command_id.clone(), None);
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

    fn recover_from(&mut self, journal_text: &str) -> Result<(), KernelError> {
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
                    state.dedup = saved.dedup.into_iter().map(|k| (k, None)).collect();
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
            if !cp.digest.is_empty() {
                let mut probe = cp.clone();
                probe.digest = String::new();
                let expect = sha256_hex(
                    serde_json::to_string(&probe)
                        .map_err(|e| KernelError::Io(IoFailure::message(format!("checkpoint digest compute: {e}"))))?
                        .as_bytes(),
                );
                if expect != cp.digest {
                    return Err(KernelError::Checkpoint(IoFailure::message(
                        "checkpoint digest mismatch".to_string(),
                    )));
                }
            }
            checkpoint_seq = cp.seq;
            self.seq = cp.seq;
            self.last_hash = cp.hash.clone();
            self.intent = cp.intent.clone();
            for (order, saved) in cp.orders {
                let mut state = OrderState::new();
                let mut dedup = HashMap::new();
                for key in saved.dedup {
                    dedup.insert(key, None);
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
            dir: dir.to_path_buf(),
            journal: None,
            jobs: VecDeque::new(),
            last_hash: ZERO_HASH.to_string(),
            orders: HashMap::new(),
            pending: Vec::new(),
            secret_bytes: Vec::new(),
            seq: 0,
            since_checkpoint: 0,
            sync_key_nodes: false,
        }
    }

    /// Replay checkpoint + journal into a scratch engine and compare
    /// one order's board (state, changes, owner, attempt per stage)
    /// against the live board. Returns Some(reason) on divergence.
    pub fn verify_replay(&self, order: &str) -> Result<Option<String>, KernelError> {
        let text = self.journal_text();
        let mut scratch = Self::blank(&self.dir);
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

    fn mint_capability(&self, order: &str, stage: &str, session: &str, attempt: u32, at: &str) -> Capability {
        let payload = CapabilityPayload {
            attempt,
            expires_at: parse_iso_ms(at) + 7 * 24 * 60 * 60 * 1000,
            nonce: {
                let mut nb = [0u8; 16];
                getrandom::fill(&mut nb).expect("getrandom nonce");
                hex_encode(&nb)
            },
            order: order.to_string(),
            session: session.to_string(),
            stage: stage.to_string(),
        };
        let digest = self.capability_digest(&payload);
        Capability {
            consumed: HashSet::new(),
            digest,
            payload,
            deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(7 * 24 * 60 * 60)),
        }
    }

    fn capability_digest(&self, payload: &CapabilityPayload) -> String {
        let body = serde_json::to_string(payload).unwrap_or_default();
        hmac_sha256_hex(&self.secret_bytes, body.as_bytes())
    }

    #[allow(clippy::too_many_arguments)]
    fn capability_refusal(&self, order: &str, stage: &str, session: &str, attempt: u32, kind: &str, change: &str, at: &str) -> Option<String> {
        let key = format!("{}:{}", order, stage);
        let cap = match self.capabilities.get(&key) {
            Some(cap) => cap,
            None => return Some(format!("段 {order}/{stage} 沒有憑證：先 take 拿下這一段，憑證會在拿的時候簽發")),
        };
        let p = &cap.payload;
        if !ct_eq(self.capability_digest(p).as_bytes(), cap.digest.as_bytes()) {
            return Some(format!("段 {order}/{stage} 的憑證驗證失敗（簽名不符），重拿這一段"));
        }
        if p.order != order || p.stage != stage || p.attempt != attempt || p.session != session {
            return Some(format!(
                "段憑證不屬於這次交件（憑證是 {} 第 {} 次拿 {}/{} 時簽發的）",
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
            Command::Offer(c) => move_task!(|t: &mut Task| offer(t, &c.session, at)),
            Command::Take(c) => move_task!(|t: &mut Task| take(t, &c.session, c.attempt, at)),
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
        if self.broken.is_some() {
            return Err(self.broken.clone().unwrap());
        }
        let at = now_iso();
        if let Command::Intent(c) = &job.command {
            // Intent events ride the same hash-chained journal as
            // dispatch commands, in seq order, so Plan admission
            // reads the intent projection of the same prefix.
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
            self.seq += 1;
            let mut line = JournalLine {
                v: 2,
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
            };
            line.hash = record_hash(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(serde_json::to_string(&line).unwrap());
            self.since_checkpoint += 1;
            crate::intent::evolve(&mut self.intent, &event);
            return Ok(None);
        }
        let gated = matches!(job.command, Command::Commit(_) | Command::HandIn(_) | Command::Release(_));
        {
            let state = self.order_state(&job.order);
            if let Some(prev) = state.dedup.get(&job.command_id) {
                return Ok(prev.clone());
            }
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
                _ => Vec::new(),
            };
            for (gstage, gsession, gattempt, gchange) in checks {
                if let Some(reason) = self.capability_refusal(&job.order, gstage, gsession, gattempt, job.command.kind(), gchange, &at) {
                    let state = self.order_state(&job.order);
                    state.dedup.insert(job.command_id.clone(), Some(reason.clone()));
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
                state.dedup.insert(job.command_id.clone(), Some(rendered.clone()));
                return Ok(Some(rendered));
            }
        }
        if let Command::Plan(p) = &job.command {
            for said in &p.said {
                if !self.intent.classified.contains_key(said) {
                    let refusal = Refusal::SaidUnclassified { stage: p.stage.clone(), said: said.clone() };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(job.command_id.clone(), Some(rendered.clone()));
                    return Ok(Some(rendered));
                }
            }
        }
        if let Command::Accept(c) = &job.command
            && !c.session.is_empty()
        {
            let owner = self.board(&job.order).get(&c.stage).map(|t| t.owner.clone());
            if owner.as_deref() == Some(c.session.as_str()) {
                let refusal = Refusal::SelfAccept { stage: c.stage.clone(), session: c.session.clone() };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), Some(rendered.clone()));
                return Ok(Some(rendered));
            }
        }
        if matches!(job.command, Command::Accept(_)) {
            let stage = job.command.stage().to_string();
            let (prev, current, conditions) = {
                let board = self.board(&job.order);
                match board.get(&stage) {
                    Some(t) => (t.prev_quality.clone(), t.quality.clone(), t.conditions.clone()),
                    None => (None, None, Vec::new()),
                }
            };
            if let (Some(prev_q), Some(cur_q)) = (&prev, &current) {
                let mut dirs = BTreeMap::new();
                for c in &conditions {
                    if let crate::orderdef::ConditionKind::Measure { metric, direction, .. } = &c.kind {
                        dirs.insert(metric.clone(), *direction);
                    }
                }
                let violations = crate::orderdef::ratchet_check(prev_q, cur_q, &dirs);
                if !violations.is_empty() {
                    let refusal = Refusal::RatchetRefused {
                        stage: stage.clone(),
                        reasons: violations.iter().map(|v| v.render()).collect::<Vec<_>>().join("；"),
                    };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(job.command_id.clone(), Some(rendered.clone()));
                    return Ok(Some(rendered));
                }
            }
        }
        if matches!(job.command, Command::Archive(_)) {
            // Archive is terminal: the journal plus checkpoint must
            // replay to exactly the live board before it seals.
            // verify_replay errors (corrupt journal) propagate as
            // KernelError; divergence refuses the archive.
            if let Some(reason) = self.verify_replay(&job.order)? {
                let state = self.order_state(&job.order);
                state.dedup.insert(job.command_id.clone(), Some(reason.clone()));
                return Ok(Some(reason));
            }
        }
        let fold_result = {
            let state = self.order_state(&job.order);
            Self::apply_fold(state, &job.command, &at)
        };
        if let Err(refusal) = fold_result {
            let rendered = refusal.render();
            let state = self.order_state(&job.order);
            state.dedup.insert(job.command_id.clone(), Some(rendered.clone()));
            return Ok(Some(rendered));
        }
        if matches!(job.command, Command::Take(_)) {
            let take_stage = job.command.stage().to_string();
            let (take_session, take_attempt) = match &job.command {
                Command::Take(c) => (c.session.clone(), c.attempt),
                _ => unreachable!("mint block runs only for Take"),
            };
            let minted = self.mint_capability(&job.order, &take_stage, &take_session, take_attempt, &at);
            self.seq += 1;
            let mut line = JournalLine {
                v: 2,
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
            };
            line.hash = record_hash(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(serde_json::to_string(&line).unwrap());
            self.since_checkpoint += 1;
            self.capabilities.insert(format!("{}:{}", job.order, take_stage), minted);
            let has_fence = self
                .board(&job.order)
                .get(&take_stage)
                .map(|t| !t.touches.is_empty())
                .unwrap_or(false);
            let root = self.workspace_root();
            if has_fence
                && let Ok(outcome) = crate::snapshot::scan(&root, &BTreeMap::new(), &self.dir.join("blobs"))
            {
                self.baselines
                    .insert((job.order.clone(), take_stage.clone()), outcome.manifest);
            }
        }
        self.seq += 1;
        let mut line = JournalLine {
            v: 2,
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
        };
        line.hash = record_hash(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(serde_json::to_string(&line).unwrap());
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
        let state = self.order_state(&job.order);
        state.version += 1;
        state.dedup.insert(job.command_id.clone(), None);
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
                    // One flush path for every backend. Ack levels:
                    // appends land in page cache (survive process
                    // death); only key-node batches sync so their
                    // acks also survive power loss.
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

    /// Mint a proven change id. Production minting happens only on
    /// proof success inside the engine; this entry exists for the
    /// in-repo bench/dev binaries that drive the engine directly.
    pub fn mint_proven(&self, change: String) -> Proven<String> {
        Proven::from_proof(change)
    }

    fn next_command_id() -> String {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).expect("getrandom");
        hex_encode(&b)
    }

    /// Hand in the stage's latest committed change. The owner, attempt
    /// and change are read from the board inside the engine; when the
    /// stage has committed nothing, the refusal is NoChanges rather
    /// than an invented change id.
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
        self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::HandIn(HandInCmd {
                stage: stage.to_string(),
                session,
                attempt,
                changes: vec![Proven::from_proof(change)],
            }),
            order: order.to_string(),
        })
    }

    /// Accept → Merge → Archive, each step only from its legal state.
    pub fn settle(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.settle_as(order, stage, "")
    }

    pub fn settle_as(&mut self, order: &str, stage: &str, session: &str) -> Result<Option<String>, KernelError> {
        use crate::transitions::TaskState;
        let steps: [(TaskState, Command); 3] = [
            (TaskState::HandedIn, Command::Accept(AcceptCmd { stage: stage.to_string(), session: session.to_string() })),
            (
                TaskState::Merging,
                Command::Merge(MergeCmd {
                    stage: stage.to_string(),
                    commit: "engine-merge".to_string(),
                }),
            ),
            (TaskState::Done, Command::Archive(ArchiveCmd { stage: stage.to_string() })),
        ];
        for (needed, cmd) in steps {
            let current = self.board(order).get(stage).map(|t| t.state);
            if current == Some(needed) {
                let reply = self.send(Job {
                    command_id: Self::next_command_id(),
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

    /// Hand in, then settle, in one engine call.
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
        self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::Release(ReleaseCmd {
                stage: stage.to_string(),
                session: session.to_string(),
                attempt,
                reason: reason.to_string(),
            }),
            order: order.to_string(),
        })
    }

    /// Execute a stage's declared conditions (or the legacy run
    /// string when none are declared) and collect the quality
    /// evidence: passed execution condition ids, proof ids for
    /// invariant/trace checks, and measured metric values.
    fn execute_conditions(
        conditions: &[crate::orderdef::ConditionDef],
        fallback_run: &str,
    ) -> Result<crate::orderdef::Quality, String> {
        use crate::orderdef::{ConditionKind, Direction, Quality};
        fn prove_timeout() -> std::time::Duration {
            let secs = std::env::var("WS_PROVE_TIMEOUT_SECS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(120)
                .max(1);
            std::time::Duration::from_secs(secs)
        }

        fn spawn_timed(
            cmd: &str,
            envs: &[(&str, String)],
            capture_stdout: bool,
        ) -> Result<(std::process::ExitStatus, Vec<u8>), String> {
            // Stdout/stderr must never inherit the server's stdio
            // transport: a proof command's output would corrupt
            // the JSON-RPC stream (found live against the cp-lab
            // production board switch).
            let mut child = std::process::Command::new("sh")
                .arg("-c")
                .arg(cmd)
                .stdout(if capture_stdout {
                    std::process::Stdio::piped()
                } else {
                    std::process::Stdio::null()
                })
                .stderr(std::process::Stdio::null())
                .envs(envs.iter().cloned())
                .spawn()
                .map_err(|e| format!("檢查無法執行：{e}"))?;
            let deadline = std::time::Instant::now() + prove_timeout();
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let out = if capture_stdout {
                            child.wait_with_output().map(|o| o.stdout).unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        return Ok((status, out));
                    }
                    Ok(None) => {
                        if std::time::Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Err(format!("檢查逾時（{} 秒），不交件", prove_timeout().as_secs()));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(e) => return Err(format!("檢查無法執行：{e}")),
                }
            }
        }

        fn sh_status(cmd: &str) -> Result<bool, String> {
            spawn_timed(cmd, &[], false).map(|(s, _)| s.success())
        }
        let mut quality = Quality::default();
        if conditions.is_empty() {
            if fallback_run.trim().is_empty() {
                return Ok(quality);
            }
            return match spawn_timed(fallback_run, &[], false) {
                Ok((s, _)) if s.success() => {
                    quality.passed.insert("run".to_string());
                    Ok(quality)
                }
                Ok((s, _)) => Err(format!("檢查失敗（exit {}），不交件", s.code().unwrap_or(-1))),
                Err(e) => Err(e),
            };
        }
        let mut failures: Vec<String> = Vec::new();
        for cond in conditions {
            let id = cond.id.as_str();
            let result: Result<(), String> = match &cond.kind {
                ConditionKind::Example { run } => match sh_status(run) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(format!("條件 {id} 失敗")),
                    Err(e) => Err(e),
                },
                ConditionKind::Property { test, runs, seed } => {
                    let mut ok = true;
                    for i in 0..*runs {
                        let envs = [("WS_SEED", (seed + u64::from(i)).to_string())];
                        match spawn_timed(test, &envs, false) {
                            Ok((st, _)) if st.success() => {}
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok { Ok(()) } else { Err(format!("條件 {id} 失敗")) }
                }
                ConditionKind::Invariant { spec } => match sh_status(spec) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(format!("條件 {id} 失敗")),
                    Err(e) => Err(e),
                },
                ConditionKind::Trace { spec } => match sh_status(spec) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(format!("條件 {id} 失敗")),
                    Err(e) => Err(e),
                },
                ConditionKind::Measure { metric, run, direction, bound } => {
                    match spawn_timed(run, &[], true) {
                        Ok((status, stdout)) if status.success() => {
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
                                        Err(format!("條件 {id} 量測 {metric}={v} 超出界 {bound}"))
                                    }
                                }
                                None => Err(format!("條件 {id} 量測輸出沒有數字")),
                            }
                        }
                        Ok((status, _)) => Err(format!("條件 {id} 失敗（exit {}）", status.code().unwrap_or(-1))),
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Absence { pattern, paths } => {
                    match std::process::Command::new("rg").arg("-q").arg("--").arg(pattern).args(paths.iter()).status() {
                        Ok(s) if s.code() == Some(1) => Ok(()),
                        Ok(s) if s.code() == Some(0) => Err(format!("條件 {id} 發現禁止內容")),
                        Ok(s) => Err(format!("條件 {id} 無法執行（exit {}）", s.code().unwrap_or(-1))),
                        Err(e) => Err(format!("檢查無法執行：{e}")),
                    }
                }
                ConditionKind::Manual { .. } => continue,
            };
            match result {
                Ok(()) => {
                    quality.passed.insert(id.to_string());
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
        if failures.is_empty() {
            Ok(quality)
        } else {
            Err(failures.join("；"))
        }
    }

    /// Ratchet gate at quality recording time: compare the new
    /// quality against the previous accepted baseline (prev, or
    /// the current quality on a repair loop). On pass, rotate
    /// prev <- current, current <- new, and journal the record.
    fn record_quality(
        &mut self,
        order: &str,
        stage: &str,
        quality: crate::orderdef::Quality,
    ) -> Result<Option<String>, KernelError> {
        let (current, prev, conditions) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => (t.quality.clone(), t.prev_quality.clone(), t.conditions.clone()),
                None => return Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
            }
        };
        let baseline = prev.clone().unwrap_or_else(|| current.clone().unwrap_or_default());
        if !baseline.passed.is_empty() || !baseline.proofs.is_empty() || !baseline.metrics.is_empty() {
            let mut dirs = BTreeMap::new();
            for c in &conditions {
                if let crate::orderdef::ConditionKind::Measure { metric, direction, .. } = &c.kind {
                    dirs.insert(metric.clone(), *direction);
                }
            }
            let violations = crate::orderdef::ratchet_check(&baseline, &quality, &dirs);
            if !violations.is_empty() {
                let reasons = violations.iter().map(|v| v.render()).collect::<Vec<_>>().join("；");
                return Ok(Some(Refusal::RatchetRefused { stage: stage.to_string(), reasons }.render()));
            }
        }
        self.seq += 1;
        let mut line = JournalLine {
            v: 2,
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
        };
        line.hash = record_hash(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(serde_json::to_string(&line).unwrap());
        self.since_checkpoint += 1;
        let state = self.order_state(order);
        if let Some(task) = state.stages.get_mut(stage) {
            task.prev_quality = task.quality.take();
            task.quality = Some(quality);
        }
        state.version += 1;
        state.snapshot = None;
        Ok(None)
    }

    /// Purification check against the take-time baseline. Skipped
    /// honestly when no fence was declared or no baseline was
    /// captured (restart before prove): no baseline, no claim.
    fn workspace_root(&self) -> PathBuf {
        let is_engine_dir = self
            .dir
            .file_name()
            .map(|n| n == ".work-system-rust")
            .unwrap_or(false);
        if is_engine_dir {
            self.dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.dir.clone())
        } else {
            self.dir.clone()
        }
    }

    fn purify_check(&mut self, order: &str, stage: &str) -> Option<String> {
        let touches: Vec<String> = {
            let board = self.board(order);
            board.get(stage).map(|t| t.touches.clone()).unwrap_or_default()
        };
        if touches.is_empty() {
            return None;
        }
        let baseline = self.baselines.get(&(order.to_string(), stage.to_string()))?.clone();
        let root = self.workspace_root();
        let outcome = match crate::snapshot::scan(&root, &baseline, &self.dir.join("blobs")) {
            Ok(o) => o,
            Err(e) => return Some(format!("淨化檢查失敗：無法掃描工作區（{e}）")),
        };
        let touched = crate::snapshot::touched(&baseline, &outcome.manifest);
        let allowed: std::collections::BTreeSet<String> = touches.into_iter().collect();
        match crate::orderdef::purify(&touched, &allowed) {
            Ok(_) => None,
            Err(over) => Some(format!("淨化未過，越權變更：{}", over.join("、"))),
        }
    }

    /// Run the stage's recorded check, then commit and hand in on
    /// success. Runs synchronously on the actor thread (mailbox waits);
    /// asynchronous proof execution is the Step interpreter's job.
    pub fn prove_and_done(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        let (session, attempt, run, conditions) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => (t.owner.clone(), t.attempt, t.run.clone(), t.conditions.clone()),
                None => return Ok(Some(Refusal::StageMissing { stage: stage.to_string() }.render())),
            }
        };
        let quality = match Self::execute_conditions(&conditions, &run) {
            Ok(q) => q,
            Err(reason) => return Ok(Some(reason)),
        };
        if let Some(reason) = self.purify_check(order, stage) {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.record_quality(order, stage, quality)? {
            return Ok(Some(reason));
        }
        let committed = self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::Commit(CommitCmd {
                stage: stage.to_string(),
                session: session.clone(),
                attempt,
                change: "micro-done".to_string(),
            }),
            order: order.to_string(),
        })?;
        if committed.is_some() {
            return Ok(committed);
        }
        self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::HandIn(HandInCmd {
                stage: stage.to_string(),
                session,
                attempt,
                changes: vec![Proven::from_proof("micro-done".to_string())],
            }),
            order: order.to_string(),
        })
    }

    /// The next interpreter step for a stage, decided from board
    /// state only. None means the stage does not exist.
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

    /// Start proving a taken stage on a side thread so the actor
    /// mailbox never blocks on the check. The result comes back as
    /// ProofDone; on pass the actor commits (when nothing is
    /// committed yet) and hands in every committed change as proven.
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
        let order_owned = order.to_string();
        let stage_owned = stage.to_string();
        std::thread::Builder::new()
            .name("work-system-proof".to_string())
            .spawn(move || {
                let result = Self::execute_conditions(&conditions, &run);
                let passed = result.is_ok();
                let _ = feedback.send(Envelope::ProofDone {
                    order: order_owned,
                    stage: stage_owned,
                    session,
                    attempt,
                    passed,
                    quality: result.ok(),
                });
            })
            .map_err(|e| KernelError::Io(IoFailure::from(e)))?;
        Ok(Some(format!("證明已在背景開始：{stage}")))
    }

    fn on_proof_done(
        &mut self,
        order: &str,
        stage: &str,
        session: &str,
        attempt: u32,
        passed: bool,
        quality: Option<crate::orderdef::Quality>,
    ) {
        use crate::transitions::TaskState;
        if !passed {
            return;
        }
        if self.purify_check(order, stage).is_some() {
            return;
        }
        if let Some(quality) = quality
            && !matches!(self.record_quality(order, stage, quality), Ok(None))
        {
            return;
        }
        let committed: Vec<String> = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) if t.state == TaskState::Taken && t.owner == session && t.attempt == attempt => {
                    t.changes.clone()
                }
                _ => return,
            }
        };
        let proven: Vec<Proven<String>> = if committed.is_empty() {
            let id = Self::next_command_id();
            let reply = self.send(Job {
                command_id: id,
                command: Command::Commit(CommitCmd {
                    stage: stage.to_string(),
                    session: session.to_string(),
                    attempt,
                    change: "micro-done".to_string(),
                }),
                order: order.to_string(),
            });
            match reply {
                Ok(None) => vec![Proven::from_proof("micro-done".to_string())],
                _ => return,
            }
        } else {
            committed.into_iter().map(Proven::from_proof).collect()
        };
        let _ = self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::HandIn(HandInCmd {
                stage: stage.to_string(),
                session: session.to_string(),
                attempt,
                changes: proven,
            }),
            order: order.to_string(),
        });
    }

    /// Ready stages across orders, optionally filtered by line,
    /// formatted for display at the edge.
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

    pub fn stats(&self) -> (u64, usize, usize) {
        let stages = self.orders.values().map(|s| s.stages.len()).sum();
        (self.seq, self.orders.len(), stages)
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
                    dedup: state.dedup.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k.clone()).collect(),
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
            intent: self.intent.clone(),
            digest: String::new(),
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
        // The rename must reach disk before segment rotation can
        // drop the old segment the previous checkpoint pointed at.
        sync_dir(&self.dir)?;
        if let Some(journal) = self.journal.as_mut() {
            journal.reset()?;
        }
        self.since_checkpoint = 0;
        self.last_hash = cp.hash;
        Ok(())
    }

    pub fn close(&mut self) -> Result<(), KernelError> {
        let _ = self.send_batch(Vec::new());
        self.checkpoint()
    }
}

/// Production entry point: a dedicated actor thread owns the core
/// Engine behind a bounded channel. Callers receive oneshot replies;
/// a full queue refuses new work with QueueFull instead of growing
/// without bound. The core Engine remains the synchronous path used
/// by benchmarks and unit tests.
pub struct EngineHandle {
    sender: std::sync::mpsc::SyncSender<Envelope>,
    join: Option<std::thread::JoinHandle<()>>,
}

#[allow(clippy::large_enum_variant)]
pub(crate) enum Envelope {
    Job(Job, std::sync::mpsc::Sender<Result<Option<String>, KernelError>>),
    Batch(Vec<Job>, std::sync::mpsc::Sender<Vec<Result<Option<String>, KernelError>>>),
    Board(String, std::sync::mpsc::Sender<std::sync::Arc<BTreeMap<String, Task>>>),
    Stats(std::sync::mpsc::Sender<(u64, usize, usize)>),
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
    },
    NextStep {
        order: String,
        stage: String,
        reply: std::sync::mpsc::Sender<Option<Step>>,
    },
    IntentState(std::sync::mpsc::Sender<crate::intent::State>),
}

const QUEUE_CAPACITY: usize = 1024;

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
                        } => {
                            core.on_proof_done(&order, &stage, &session, attempt, passed, quality);
                        }
                        Envelope::NextStep { order, stage, reply } => {
                            let _ = reply.send(core.next_step(&order, &stage));
                        }
                        Envelope::IntentState(reply) => {
                            let _ = reply.send(core.intent_state());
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
        // Bounded mailbox refuses new work when full instead of
        // blocking the caller: a stuck actor must not hang every
        // session behind it (backpressure test in engine tests).
        self.sender.try_send(make(tx)).map_err(|e| match e {
            std::sync::mpsc::TrySendError::Full(_) => {
                KernelError::QueueFull(IoFailure::message("engine mailbox is full".to_string()))
            }
            std::sync::mpsc::TrySendError::Disconnected(_) => {
                KernelError::Broken(IoFailure::message("engine actor stopped".to_string()))
            }
        })?;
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
        self.call(Envelope::IntentState).expect("engine actor stopped")
    }

    pub fn send_batch(&self, jobs: Vec<Job>) -> Vec<Result<Option<String>, KernelError>> {
        let count = jobs.len();
        match self.call(|tx| Envelope::Batch(jobs, tx)) {
            Ok(results) => results,
            Err(e) => (0..count).map(|_| Err(e.clone())).collect(),
        }
    }

    pub fn board(&self, order: &str) -> std::sync::Arc<BTreeMap<String, Task>> {
        self.call(|tx| Envelope::Board(order.to_string(), tx))
            .expect("engine actor stopped")
    }

    pub fn stats(&self) -> (u64, usize, usize) {
        self.call(Envelope::Stats).expect("engine actor stopped")
    }

    pub fn order_ids(&self) -> Vec<String> {
        self.call(Envelope::OrderIds).expect("engine actor stopped")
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
        self.call(|tx| Envelope::ReadyLines {
            line: line.to_string(),
            reply: tx,
        })
        .expect("engine actor stopped")
    }

    /// Start the asynchronous prove step; the ack returns at once
    /// and the hand-in lands on the board when the check completes.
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

#[cfg(test)]
mod tests {
    use super::*;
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
            Job { command_id: "offer1".into(), command: Command::Offer(OfferCmd { stage: "s1".into(), session: "plan-opencode".into(), intent: None }), order: "900".into() },
            Job { command_id: "take1".into(), command: Command::Take(TakeCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1 }), order: "900".into() },
            Job { command_id: "commit1".into(), command: Command::Commit(CommitCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into() }), order: "900".into() },
            Job { command_id: "handin1".into(), command: Command::HandIn(HandInCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, changes: vec![Proven::from_proof("change-1".into())] }), order: "900".into() },
        ];
        let results = engine.send_batch(jobs);
        assert!(results.iter().all(|r| matches!(r, Ok(None))), "results: {results:?}");
        assert_eq!(engine.board("900")["s1"].state, TaskState::HandedIn);
        engine.close().unwrap();
        drop(engine);

        let mut reopened = Engine::open(&dir, 1000).unwrap();
        assert_eq!(reopened.board("900")["s1"].state, TaskState::HandedIn);
        let dup = reopened.send(Job { command_id: "commit1".into(), command: Command::Commit(CommitCmd { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into() }), order: "900".into() });
        assert!(matches!(dup, Ok(None)), "dedup replay must return original outcome: {dup:?}");
        assert_eq!(reopened.board("900")["s1"].changes.len(), 1);
        reopened.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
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
            let cap = engine.mint_capability("900", "s1", "sess", 1, "2026-12-12T00:00:00.000Z");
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
            command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w".into(), intent: None }),
            order: "900".into(),
        });
        assert!(offer_reply.unwrap().is_none());
        let take_reply = handle.send(Job {
            command_id: "t1".into(),
            command: Command::Take(TakeCmd { stage: "s1".into(), session: "w".into(), attempt: 1 }),
            order: "900".into(),
        });
        assert!(take_reply.unwrap().is_none());
        // Occupy the actor with a 3-second sync prove.
        let (tx, rx) = std::sync::mpsc::channel();
        handle
            .sender
            .send(Envelope::ProveAndDone { order: "900".into(), stage: "s1".into(), reply: tx })
            .unwrap();
        // Fill the bounded mailbox while the actor is busy.
        for _ in 0..QUEUE_CAPACITY {
            let (btx, _brx) = std::sync::mpsc::channel();
            handle.sender.try_send(Envelope::Board("900".into(), btx)).expect("queue has room");
        }
        let err = handle
            .send(Job {
                command_id: "overflow".into(),
                command: Command::Offer(OfferCmd { stage: "s1".into(), session: "w2".into(), intent: None }),
                order: "900".into(),
            })
            .unwrap_err();
        assert!(matches!(err, KernelError::QueueFull(_)), "full mailbox refuses typed: {err:?}");
        let proved = rx.recv_timeout(std::time::Duration::from_secs(30)).expect("actor finishes prove");
        assert!(proved.unwrap().is_none(), "queued prove still completes after drain");
        handle.close().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

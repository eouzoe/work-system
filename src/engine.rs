use crate::model::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_DRAIN_JOBS: usize = 1024;
const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Input {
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
    input: Option<Input>,
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    stage: String,
    #[serde(default)]
    digest: String,
    #[serde(default)]
    payload: Option<CapabilityPayload>,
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

#[derive(Clone, Debug)]
pub enum Command {
    Plan(Input),
    Offer(Input),
    Take(Input),
    Commit(Input),
    HandIn(Input),
    Accept(Input),
    Merge(Input),
    Archive(Input),
    Reject(Input),
    Repair(Input),
    Release(Input),
    Expire(Input),
    FailMerge(Input),
    Retract(Input),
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
        }
    }
    pub fn input(&self) -> &Input {
        match self {
            Command::Plan(i)
            | Command::Offer(i)
            | Command::Take(i)
            | Command::Commit(i)
            | Command::HandIn(i)
            | Command::Accept(i)
            | Command::Merge(i)
            | Command::Archive(i)
            | Command::Reject(i)
            | Command::Repair(i)
            | Command::Release(i)
            | Command::Expire(i)
            | Command::FailMerge(i)
            | Command::Retract(i) => i,
        }
    }
    pub fn from_kind_str(kind: &str, input: Input) -> Option<Command> {
        Some(match kind {
            "PlanStage" => Command::Plan(input),
            "OfferStage" => Command::Offer(input),
            "TakeStage" => Command::Take(input),
            "CommitChange" => Command::Commit(input),
            "HandIn" => Command::HandIn(input),
            "AcceptStage" => Command::Accept(input),
            "MergeStage" => Command::Merge(input),
            "ArchiveStage" => Command::Archive(input),
            "RejectStage" => Command::Reject(input),
            "RepairStage" => Command::Repair(input),
            "ReleaseStage" => Command::Release(input),
            "ExpireStage" => Command::Expire(input),
            "FailMerge" => Command::FailMerge(input),
            "RetractStage" => Command::Retract(input),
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
    broken: Option<String>,
    capabilities: HashMap<String, Capability>,
    checkpoint_every: u64,
    dir: PathBuf,
    journal: Option<File>,
    mmaplog: Option<crate::mmaplog::MmapLog>,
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

fn load_or_create_secret(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    if path.exists() {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let bytes = hex_decode(&text)?;
        if bytes.len() != 32 {
            return Err("secret corrupt: expected 32 bytes".to_string());
        }
        return Ok(bytes);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("getrandom failed: {e}"))?;
    let encoded = hex_encode(&bytes);
    match OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
        Ok(mut f) => {
            f.write_all(format!("{encoded}\n").as_bytes()).map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
            Ok(bytes.to_vec())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let existing = hex_decode(&text)?;
            if existing.len() != 32 {
                return Err("secret corrupt: expected 32 bytes".to_string());
            }
            Ok(existing)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn record_hash(line: &JournalLine) -> String {
    let mut probe = line.clone();
    probe.hash = String::new();
    sha256_hex(serde_json::to_string(&probe).unwrap_or_default().as_bytes())
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn parse_iso_ms(s: &str) -> u64 {
    let b = s.as_bytes();
    if b.len() < 19 {
        return 0;
    }
    let num = |a: usize, n: usize| -> i64 { s[a..a + n].parse().unwrap_or(0) };
    let days = days_from_civil(num(0, 4), num(5, 2) as u32, num(8, 2) as u32);
    let ms = days * 86_400_000 + num(11, 2) * 3_600_000 + num(14, 2) * 60_000 + num(17, 2) * 1000 + if b.len() > 20 { num(20, 3) } else { 0 };
    ms.max(0) as u64
}

fn now_iso() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, mi, sec) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", year, m, d, h, mi, sec, ms % 1000)
}

impl Engine {
    pub fn open(dir: &Path, checkpoint_every: u64) -> Result<Engine, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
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
        let legacy_size = std::fs::metadata(&journal_path).map(|m| m.len()).unwrap_or(0);
        let legacy = !has_segments && legacy_size > 0;
        let (journal, mmaplog) = if legacy {
            (
                Some(OpenOptions::new().create(true).append(true).open(&journal_path).map_err(|e| e.to_string())?),
                None,
            )
        } else {
            (None, Some(crate::mmaplog::MmapLog::open(dir).map_err(|e| e.to_string())?))
        };
        let mut engine = Engine {
            broken: None,
            capabilities: HashMap::new(),
            checkpoint_every,
            dir: dir.to_path_buf(),
            journal,
            mmaplog,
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

    pub fn open_no_sync(dir: &Path, checkpoint_every: u64) -> Result<Engine, String> {
        let mut engine = Engine::open(dir, checkpoint_every)?;
        engine.sync_key_nodes = false;
        Ok(engine)
    }

    fn order_state(&mut self, order: &str) -> &mut OrderState {
        self.orders.entry(order.to_string()).or_insert_with(OrderState::new)
    }

    fn journal_text(&self) -> String {
        if let Some(log) = &self.mmaplog {
            // Volatile scan: page cache survives process death, so acked
            // records are recovered; torn tails stop the scan. Power-loss
            // durability is only promised past the committed watermark,
            // which key-node acks sync to (see send_batch).
            log.recover_volatile()
                .iter()
                .map(|(_, p)| String::from_utf8_lossy(p).to_string())
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            std::fs::read_to_string(self.dir.join("journal.log")).unwrap_or_default()
        }
    }

    fn replay_journal(&mut self, text: &str, checkpoint_seq: u64) -> Result<(), String> {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        for (i, raw) in lines.iter().enumerate() {
            let value: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(_) => {
                    if i + 1 == lines.len() {
                        break;
                    }
                    return Err(format!("journal corrupt at line {}", i + 1));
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
                        .map_err(|e| format!("v1 credential corrupt: {e}"))?;
                    let stage = value.get("stage").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let digest = value.get("digest").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let key = format!("{}:{}", order, stage);
                    self.capabilities.insert(key, Capability { consumed: HashSet::new(), digest, payload });
                } else {
                    let kind = value.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let command_id = value.get("commandId").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let at = value.get("at").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let input: Input = value
                        .get("input")
                        .map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
                        .unwrap_or_default();
                    let command = Command::from_kind_str(&kind, input.clone())
                        .ok_or_else(|| format!("journal replay diverged at seq {}: {}", seq, Refusal::UnknownCommand { kind: kind.clone() }.render()))?;
                    let state = self.order_state(&order);
                    Self::apply_fold(state, &command, &at)
                        .map_err(|r| format!("journal replay diverged at seq {}: {}", seq, r.render()))?;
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
                return Err(format!("journal version {} unsupported", version));
            }
            let record: JournalLine = serde_json::from_value(value).map_err(|e| format!("journal corrupt at line {}: {}", i + 1, e))?;
            if record.seq <= checkpoint_seq {
                continue;
            }
            if record.prev != self.last_hash || record.hash != record_hash(&record) {
                return Err(format!("journal hash chain broken at seq {}", record.seq));
            }
            self.last_hash = record.hash.clone();
            self.seq = self.seq.max(record.seq);
            if record.typ == "credential" {
                let payload = record.payload.ok_or("credential without payload")?;
                let key = format!("{}:{}", record.order, record.stage);
                self.capabilities.insert(key, Capability { consumed: HashSet::new(), digest: record.digest.clone(), payload });
            } else {
                let input = record.input.clone().unwrap_or_default();
                let command = Command::from_kind_str(&record.kind, input.clone())
                    .ok_or_else(|| format!("journal replay diverged at seq {}: {}", record.seq, Refusal::UnknownCommand { kind: record.kind.clone() }.render()))?;
                let state = self.order_state(&record.order);
                Self::apply_fold(state, &command, &record.at)
                    .map_err(|r| format!("journal replay diverged at seq {}: {}", record.seq, r.render()))?;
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

    fn recover(&mut self) -> Result<(), String> {
        let mut checkpoint_seq = 0u64;
        let cp_path = self.dir.join("checkpoint.json");
        if cp_path.exists() {
            let text = std::fs::read_to_string(&cp_path).map_err(|e| e.to_string())?;
            let peek: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("checkpoint corrupt: {e}"))?;
            if peek.get("v").is_none() {
                let v1: V1Checkpoint = serde_json::from_value(peek).map_err(|e| format!("checkpoint v1 corrupt: {e}"))?;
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
                    self.capabilities.insert(key, Capability { consumed: saved.consumed.into_iter().collect(), digest: saved.digest, payload: saved.payload });
                }
                let cp_done = true;
                if cp_done {
                    let text2 = self.journal_text();
                    self.replay_journal(&text2, checkpoint_seq)?;
                    for state in self.orders.values_mut() {
                        state.rebuild_indexes();
                    }
                    return Ok(());
                }
            }
            let cp: CheckpointFile = serde_json::from_str(&text).map_err(|e| format!("checkpoint corrupt: {e}"))?;
            if cp.v != 2 {
                return Err(format!("checkpoint version {} unsupported", cp.v));
            }
            checkpoint_seq = cp.seq;
            self.seq = cp.seq;
            self.last_hash = cp.hash.clone();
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
                    },
                );
            }
        }
        let text = self.journal_text();
        self.replay_journal(&text, checkpoint_seq)?;
        for state in self.orders.values_mut() {
            state.rebuild_indexes();
        }
        Ok(())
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
        if p.expires_at <= parse_iso_ms(at) {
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
        let inp = command.input();
        let stage = inp.stage.clone();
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
            Command::Plan(_) => {
                if state.stages.contains_key(&stage) {
                    return Err(Refusal::DuplicateStage { stage: stage.clone() });
                }
                if let (Some(in_title), Some(st)) = (&inp.order_title, &state.stamp_title) {
                    if in_title != st {
                        return Err(Refusal::FingerprintMismatch {
                            incoming: in_title.clone(),
                            stamped: st.clone(),
                        });
                    }
                }
                if let (Some(in_line), Some(sl)) = (&inp.order_line, &state.stamp_line) {
                    if in_line != sl {
                        return Err(Refusal::FingerprintMismatch {
                            incoming: in_line.clone(),
                            stamped: sl.clone(),
                        });
                    }
                }
                let missing: Vec<String> = inp
                    .needs
                    .iter()
                    .filter(|n| !state.stages.contains_key(*n))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    return Err(Refusal::NeedsMissing { missing: missing.join("、") });
                }
                let mut task = Task::new(&stage);
                task.line = inp.line.clone();
                task.run = inp.run.clone();
                task.outcome = inp.outcome.clone();
                task.needs = inp.needs.clone();
                task.order_title = inp.order_title.clone().or_else(|| state.stamp_title.clone());
                task.order_line = inp.order_line.clone().or_else(|| state.stamp_line.clone());
                refresh(&mut task, &state.settled_ids);
                if task.state.is_settled() {
                    state.settled_ids.insert(stage.clone());
                }
                if state.stamp_title.is_none() {
                    state.stamp_title = inp.order_title.clone();
                }
                if state.stamp_line.is_none() {
                    state.stamp_line = inp.order_line.clone();
                }
                for need in &inp.needs {
                    state.dependents.entry(need.clone()).or_default().insert(stage.clone());
                }
                state.stages.insert(stage, task);
                Ok(())
            }
            Command::Offer(_) => move_task!(|t: &mut Task| offer(t, &inp.session, at)),
            Command::Take(_) => move_task!(|t: &mut Task| take(t, &inp.session, inp.attempt, at)),
            Command::Commit(_) => move_task!(|t: &mut Task| commit(t, &inp.session, inp.attempt, at, &inp.change)),
            Command::HandIn(_) => move_task!(|t: &mut Task| hand_in(t, &inp.session, inp.attempt, at, &inp.change)),
            Command::Accept(_) => move_task!(|t: &mut Task| accept(t, at)),
            Command::Merge(_) => move_task!(|t: &mut Task| merge(t, at, &inp.commit)),
            Command::Archive(_) => move_task!(|t: &mut Task| archive(t, at)),
            Command::Reject(_) => move_task!(|t: &mut Task| reject(t, at, &inp.reason)),
            Command::Repair(_) => move_task!(|t: &mut Task| repair(t, at, &inp.cause)),
            Command::Release(_) => move_task!(|t: &mut Task| release(t, &inp.session, inp.attempt, at, &inp.reason)),
            Command::Expire(_) => move_task!(|t: &mut Task| expire(t, at, &inp.reason)),
            Command::FailMerge(_) => move_task!(|t: &mut Task| merge_fail(t, at, &inp.reason)),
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

    fn execute_job(&mut self, job: &Job) -> Result<Option<String>, String> {
        if self.broken.is_some() {
            return Err(self.broken.clone().unwrap());
        }
        let at = now_iso();
        let gated = matches!(job.command, Command::Commit(_) | Command::HandIn(_) | Command::Release(_));
        {
            let state = self.order_state(&job.order);
            if let Some(prev) = state.dedup.get(&job.command_id) {
                return Ok(prev.clone());
            }
        }
        if gated {
            if let Some(reason) = self.capability_refusal(&job.order, &job.command.input().stage, &job.command.input().session, job.command.input().attempt, job.command.kind(), &job.command.input().change, &at) {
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
            let minted = self.mint_capability(&job.order, &job.command.input().stage, &job.command.input().session, job.command.input().attempt, &at);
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
                stage: job.command.input().stage.clone(),
                digest: minted.digest.clone(),
                payload: Some(minted.payload.clone()),
            };
            line.hash = record_hash(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(serde_json::to_string(&line).unwrap());
            self.since_checkpoint += 1;
            self.capabilities.insert(format!("{}:{}", job.order, job.command.input().stage), minted);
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
            input: Some(job.command.input().clone()),
            outcome: Some("ok".to_string()),
            stage: String::new(),
            digest: String::new(),
            payload: None,
        };
        line.hash = record_hash(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(serde_json::to_string(&line).unwrap());
        self.since_checkpoint += 1;
        if gated {
            let key = format!("{}:{}", job.order, job.command.input().stage);
            if let Some(cap) = self.capabilities.get_mut(&key) {
                cap.consumed.insert(format!("{}:{}", job.command.kind(), job.command.input().change));
            }
        }
        let state = self.order_state(&job.order);
        state.version += 1;
        state.dedup.insert(job.command_id.clone(), None);
        Ok(None)
    }

    pub fn send_batch(&mut self, jobs: Vec<Job>) -> Vec<Result<Option<String>, String>> {
        for job in jobs {
            self.jobs.push_back(job);
        }
        let mut results = Vec::new();
        while !self.jobs.is_empty() {
            let batch: Vec<Job> = self.jobs.drain(..MAX_DRAIN_JOBS.min(self.jobs.len())).collect();
            let mut batch_results: Vec<Result<Option<String>, String>> = Vec::with_capacity(batch.len());
            for job in &batch {
                batch_results.push(self.execute_job(job));
            }
            let mut flush_error: Option<String> = None;
            if !self.pending.is_empty() {
                if let Some(log) = self.mmaplog.as_mut() {
                    let pending = std::mem::take(&mut self.pending);
                    let mut err: Option<String> = None;
                    for line in &pending {
                        if let Err(e) = log.append_with_rotate(line.as_bytes()) {
                            err = Some(format!("mmaplog-append-failed:{e}"));
                            break;
                        }
                    }
                    // Ack levels: appends land in page cache (survive
                    // process death). Only key-node batches sync_key so
                    // their acks also survive power loss.
                    let key_node = self.sync_key_nodes && batch.iter().any(|j| matches!(j.command, Command::Take(_) | Command::HandIn(_) | Command::Accept(_) | Command::Merge(_) | Command::Archive(_)));
                    if err.is_none() && key_node {
                        if let Err(e) = log.sync_key() {
                            err = Some(format!("mmaplog-sync-failed:{e}"));
                        }
                    }
                    if let Some(e) = err {
                        flush_error = Some(e.clone());
                        self.broken = Some(e);
                    }
                } else if let Some(journal) = self.journal.as_mut() {
                    let payload = format!("{}\n", self.pending.join("\n"));
                    match journal.write_all(payload.as_bytes()) {
                        Ok(()) => {}
                        Err(e) => {
                            flush_error = Some(format!("journal-write-failed:{e}"));
                            self.broken = flush_error.clone();
                        }
                    }
                    self.pending.clear();
                }
            }
            let checkpoint_due = flush_error.is_none() && self.since_checkpoint >= self.checkpoint_every;
            for r in batch_results {
                if let Some(e) = &flush_error {
                    results.push(Err(e.clone()));
                } else {
                    results.push(r);
                }
            }
            if checkpoint_due {
                let _ = self.checkpoint();
            }
        }
        results
    }

    pub fn send(&mut self, job: Job) -> Result<Option<String>, String> {
        self.send_batch(vec![job]).into_iter().next().unwrap_or(Ok(None))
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
        if state.snapshot_version == state.version {
            if let Some(snap) = &state.snapshot {
                return snap.clone();
            }
        }
        let snap = std::sync::Arc::new(state.stages.clone());
        state.snapshot = Some(snap.clone());
        state.snapshot_version = state.version;
        snap
    }

    pub fn checkpoint(&mut self) -> Result<(), String> {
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
        let cp = CheckpointFile {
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
        };
        let tmp = self.dir.join("checkpoint.json.tmp");
        {
            let mut f = OpenOptions::new().create(true).write(true).truncate(true).open(&tmp).map_err(|e| e.to_string())?;
            f.write_all(serde_json::to_string(&cp).map_err(|e| e.to_string())?.as_bytes()).map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, self.dir.join("checkpoint.json")).map_err(|e| e.to_string())?;
        if let Some(log) = self.mmaplog.as_mut() {
            log.rotate().map_err(|e| e.to_string())?;
        } else {
            let mut file = OpenOptions::new().write(true).truncate(true).open(self.dir.join("journal.log")).map_err(|e| e.to_string())?;
            file.write_all(&[]).map_err(|e| e.to_string())?;
            drop(file);
            self.journal = Some(OpenOptions::new().create(true).append(true).open(self.dir.join("journal.log")).map_err(|e| e.to_string())?);
        }
        self.since_checkpoint = 0;
        self.last_hash = cp.hash;
        Ok(())
    }

    pub fn close(&mut self) -> Result<(), String> {
        let _ = self.send_batch(Vec::new());
        self.checkpoint()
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
            command: Command::Plan(Input {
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
            Job { command_id: "offer1".into(), command: Command::Offer(Input { stage: "s1".into(), session: "plan-opencode".into(), ..Default::default() }), order: "900".into() },
            Job { command_id: "take1".into(), command: Command::Take(Input { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, ..Default::default() }), order: "900".into() },
            Job { command_id: "commit1".into(), command: Command::Commit(Input { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into(), ..Default::default() }), order: "900".into() },
            Job { command_id: "handin1".into(), command: Command::HandIn(Input { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into(), ..Default::default() }), order: "900".into() },
        ];
        let results = engine.send_batch(jobs);
        assert!(results.iter().all(|r| matches!(r, Ok(None))), "results: {results:?}");
        assert_eq!(engine.board("900")["s1"].state, TaskState::HandedIn);
        engine.close().unwrap();
        drop(engine);

        let mut reopened = Engine::open(&dir, 1000).unwrap();
        assert_eq!(reopened.board("900")["s1"].state, TaskState::HandedIn);
        let dup = reopened.send(Job { command_id: "commit1".into(), command: Command::Commit(Input { stage: "s1".into(), session: "plan-opencode".into(), attempt: 1, change: "change-1".into(), ..Default::default() }), order: "900".into() });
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
                command: Command::Plan(Input {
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
}

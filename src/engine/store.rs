use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedCap {
    pub(crate) consumed: Vec<String>,
    pub(crate) digest: String,
    pub(crate) payload: CapabilityPayload,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedOrder {
    pub(crate) dedup: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) dedup_refused: Vec<(String, String, String)>,
    pub(crate) stages: BTreeMap<String, Task>,
    pub(crate) version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) spec: Option<crate::orderdef::OrderSpec>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct V1Checkpoint {
    pub(crate) capabilities: Vec<SavedCap>,
    pub(crate) orders: BTreeMap<String, SavedOrder>,
    pub(crate) seq: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct CheckpointFile {
    pub(crate) capabilities: Vec<SavedCap>,
    pub(crate) hash: String,
    pub(crate) orders: BTreeMap<String, SavedOrder>,
    pub(crate) seq: u64,
    pub(crate) v: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub(crate) epoch: u32,
    #[serde(default)]
    pub(crate) intent: crate::intent::State,
    #[serde(default)]
    pub(crate) digest: String,
    #[serde(default)]
    pub(crate) sessions: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) credential_epoch: u64,
    #[serde(default)]
    pub(crate) sealed: Vec<SavedSealed>,
    #[serde(default)]
    pub(crate) baselines: Vec<SavedBaseline>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) gate_debts: Vec<crate::orderdef::GateDebt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) roster: Vec<crate::model::MemberRecord>,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub(crate) anon_plan_offer: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedBaseline {
    pub(crate) order: String,
    pub(crate) stage: String,
    pub(crate) manifest: BTreeMap<String, crate::snapshot::ManifestEntry>,
    // 建立該基線的 journal seq（0 = 舊檢查點無此欄，序列化跳過以維持舊檢查點摘要相容）。
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub(crate) seq: u64,
    // 該段工作根（缺省 = 舊檢查點相容欄位，序列化跳過）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) root: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedSealed {
    pub(crate) order: String,
    pub(crate) stage: String,
    pub(crate) commit: crate::orderdef::SealedCommit,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct JournalLine {
    pub(crate) v: u32,
    pub(crate) seq: u64,
    pub(crate) prev: String,
    pub(crate) hash: String,
    #[serde(rename = "type")]
    pub(crate) typ: String,
    #[serde(default)]
    pub(crate) order: String,
    #[serde(default)]
    pub(crate) kind: String,
    #[serde(default, rename = "commandId")]
    pub(crate) command_id: String,
    #[serde(default)]
    pub(crate) at: String,
    #[serde(default)]
    pub(crate) input: Option<WireInput>,
    #[serde(default)]
    pub(crate) outcome: Option<String>,
    #[serde(default)]
    pub(crate) stage: String,
    #[serde(default)]
    pub(crate) digest: String,
    #[serde(default)]
    pub(crate) payload: Option<CapabilityPayload>,
    #[serde(
        default,
        rename = "intentEvent",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) intent_event: Option<crate::intent::Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub(crate) epoch: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct LegacyCheckpointProbe<'a> {
    pub(crate) capabilities: &'a serde_json::value::RawValue,
    pub(crate) hash: &'a str,
    pub(crate) orders: &'a serde_json::value::RawValue,
    pub(crate) seq: u64,
    pub(crate) v: u32,
    pub(crate) intent: &'a serde_json::value::RawValue,
    pub(crate) digest: &'a str,
}

pub(crate) fn sync_dir(dir: &Path) -> Result<(), KernelError> {
    let f = std::fs::File::open(dir)?;
    f.sync_all()?;
    Ok(())
}

pub fn seq_next(current: u64) -> u64 {
    current + 1
}

pub fn seq_advance(current: u64, record_seq: u64, checkpoint_seq: u64) -> (bool, u64) {
    let skip = record_seq <= checkpoint_seq;
    (
        skip,
        if skip {
            current
        } else {
            current.max(record_seq)
        },
    )
}

pub(crate) fn record_hash(line: &JournalLine) -> String {
    let mut probe = line.clone();
    probe.hash = String::new();
    sha256_hex(serde_json::to_string(&probe).unwrap_or_default().as_bytes())
}

pub(crate) fn blank_hash_raw(raw: &str) -> Option<String> {
    let anchor = "\"hash\":\"";
    let start = raw.find(anchor)? + anchor.len();
    let rest = &raw[start..];
    let end = rest.find('"')?;
    if end == 0 {
        return None;
    }
    let mut out = String::with_capacity(raw.len() - end);
    out.push_str(&raw[..start]);
    out.push_str(&rest[end..]);
    Some(out)
}

pub(crate) fn record_hash_raw(raw: &str) -> Option<String> {
    let json = blank_hash_raw(raw)?;
    Some(sha256_hex(json.as_bytes()))
}

pub(crate) fn hash_v3_raw(raw: &str, key: &[u8; 32], seq: u64, prev: &str) -> Option<String> {
    let json = blank_hash_raw(raw)?;
    let mut material = Vec::with_capacity(32 + 8 + prev.len() + json.len());
    material.extend_from_slice(key);
    material.extend_from_slice(&seq.to_le_bytes());
    material.extend_from_slice(prev.as_bytes());
    material.extend_from_slice(json.as_bytes());
    Some(sha256_hex(&material))
}

pub(crate) fn verify_line_hash(secret: &[u8], raw: &str, record: &JournalLine) -> bool {
    if record.v >= 3 {
        let key = epoch_key(secret, record.epoch);
        hash_v3_raw(raw, &key, record.seq, &record.prev).as_deref() == Some(record.hash.as_str())
    } else {
        record_hash_raw(raw).as_deref() == Some(record.hash.as_str())
    }
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

pub(crate) fn epoch_key(secret: &[u8], epoch: u32) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"work-system/journal-chain/v3");
    h.update(secret);
    h.update(epoch.to_le_bytes());
    h.finalize().into()
}

pub(crate) fn hash_v3(line: &JournalLine, key: &[u8; 32]) -> String {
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

pub(crate) fn epoch_in_ring(current: u32, epoch: u32) -> bool {
    epoch == current || (current > 0 && epoch == current - 1)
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

impl Engine {
    pub(crate) fn absolutize_engine_dir_with(
        dir: &Path,
        cwd: Option<&Path>,
        exe_dir: Option<&Path>,
    ) -> PathBuf {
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

    pub(crate) fn absolutized_engine_dir(dir: &Path) -> PathBuf {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()));
        Self::absolutize_engine_dir_with(
            dir,
            std::env::current_dir().ok().as_deref(),
            exe_dir.as_deref(),
        )
    }

    pub(crate) fn open_inner(
        dir: &Path,
        checkpoint_every: u64,
        workspace_root: Option<PathBuf>,
    ) -> Result<Engine, KernelError> {
        let dir_buf = Self::absolutized_engine_dir(dir);
        std::fs::create_dir_all(&dir_buf)?;
        let has_segments = std::fs::read_dir(&dir_buf)
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.file_name().to_string_lossy().starts_with("seg-"))
            })
            .unwrap_or(false);
        let journal_path = dir_buf.join("journal.log");
        let journal: Option<Box<dyn crate::journal::Journal>> = if has_segments {
            Some(Box::new(crate::journal::MmapJournal::open(&dir_buf)?))
        } else {
            Some(Box::new(crate::journal::FileJournal::open(&journal_path)?))
        };
        Self::open_inner_with_journal(dir, checkpoint_every, workspace_root, journal)
    }

    /// 以注入的 journal 開引擎（DST 接縫，162 crash seam）：recovery 與寫入皆走該 journal。
    pub fn open_with_journal(
        dir: &Path,
        checkpoint_every: u64,
        journal: Box<dyn crate::journal::Journal>,
    ) -> Result<Engine, KernelError> {
        Self::open_inner_with_journal(dir, checkpoint_every, None, Some(journal))
    }

    pub(crate) fn open_inner_with_journal(
        dir: &Path,
        checkpoint_every: u64,
        workspace_root: Option<PathBuf>,
        journal: Option<Box<dyn crate::journal::Journal>>,
    ) -> Result<Engine, KernelError> {
        let dir_buf = Self::absolutized_engine_dir(dir);
        let dir: &Path = &dir_buf;
        std::fs::create_dir_all(dir)?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let secret_path = dir.join("secret");
        let secret_bytes = load_or_create_secret(&secret_path)?;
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
                if dir
                    .file_name()
                    .map(|n| n == ".work-system-rust")
                    .unwrap_or(false)
                {
                    dir.parent()
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| dir.to_path_buf())
                } else {
                    dir.to_path_buf()
                }
            }),
            proving: HashSet::new(),
            prove_timeout: Self::prove_timeout_from_env(),
        };
        engine.recover()?;
        Ok(engine)
    }

    /// 唯讀開啟：不建目錄、不建 secret、不取寫鎖、不 checkpoint（供 ready-lines CLI 活體聚合）。
    pub fn open_readonly(dir: &Path) -> Result<Engine, KernelError> {
        let dir_buf = Self::absolutized_engine_dir(dir);
        if !dir_buf.exists() {
            return Err(KernelError::Io(IoFailure::message(format!(
                "engine dir not found: {}",
                dir_buf.display()
            ))));
        }
        let secret_path = dir_buf.join("secret");
        let secret_bytes = if secret_path.exists() {
            read_secret_file(&secret_path)?
        } else {
            Vec::new()
        };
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
            checkpoint_every: 0,
            credential_epoch: 0,
            roster: BTreeMap::new(),
            anon_plan_offer: 0,
            dir: dir_buf.clone(),
            journal: None,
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
            workspace: if dir_buf
                .file_name()
                .map(|n| n == ".work-system-rust")
                .unwrap_or(false)
            {
                dir_buf
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| dir_buf.clone())
            } else {
                dir_buf.clone()
            },
            proving: HashSet::new(),
            prove_timeout: Self::prove_timeout_from_env(),
        };
        let text = Self::read_only_journal_text(&dir_buf)?;
        engine.recover_from(&text)?;
        Ok(engine)
    }

    pub(crate) fn read_only_journal_text(dir: &Path) -> Result<String, KernelError> {
        let log_path = dir.join("journal.log");
        if log_path.is_file() {
            return Ok(std::fs::read_to_string(&log_path)?);
        }
        let records = crate::mmaplog::MmapLog::read_only_records(dir)
            .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?;
        Ok(records
            .iter()
            .map(|(_, payload)| String::from_utf8_lossy(payload).to_string())
            .collect::<Vec<_>>()
            .join("\n"))
    }

    pub(crate) fn journal_text(&self) -> String {
        if let Some(journal) = &self.journal {
            journal.read_all()
        } else {
            std::fs::read_to_string(self.dir.join("journal.log")).unwrap_or_default()
        }
    }

    pub(crate) fn journal_max_epoch(journal_text: &str) -> u64 {
        journal_text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v.get("payload")?.get("epoch")?.as_u64())
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn replay_journal(
        &mut self,
        text: &str,
        checkpoint_seq: u64,
    ) -> Result<(), KernelError> {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        for (i, raw) in lines.iter().enumerate() {
            let value: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(_) => {
                    if i + 1 == lines.len() {
                        break;
                    }
                    return Err(KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: "unparseable record".to_string(),
                    });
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
                let order = value
                    .get("order")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if typ == "credential" {
                    let payload: CapabilityPayload = serde_json::from_value(
                        value
                            .get("payload")
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                    )
                    .map_err(|e| KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: format!("v1 credential corrupt: {e}"),
                    })?;
                    let stage = value
                        .get("stage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let digest = value
                        .get("digest")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let key = format!("{}:{}", order, stage);
                    self.capabilities.insert(
                        key,
                        Capability {
                            consumed: HashSet::new(),
                            digest,
                            payload,
                            deadline: None,
                        },
                    );
                } else if typ == "baseline_replaced" {
                    let stage = value
                        .get("stage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    self.baselines.remove(&(order.clone(), stage.clone()));
                    self.baseline_seqs.remove(&(order.clone(), stage.clone()));
                    self.baseline_roots.remove(&(order, stage));
                } else {
                    let kind = value
                        .get("kind")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let command_id = value
                        .get("commandId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let at = value
                        .get("at")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let input: WireInput = value
                        .get("input")
                        .map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
                        .unwrap_or_default();
                    let command =
                        Command::from_kind_str(&kind, input.clone()).ok_or_else(|| {
                            KernelError::Refusal(Refusal::UnknownCommand { kind: kind.clone() })
                        })?;
                    let plan_saids: Option<Vec<String>> = if let Command::Plan(pc) = &command {
                        Some(pc.said.clone())
                    } else {
                        None
                    };
                    let pre_ready = self
                        .orders
                        .get(&order)
                        .and_then(|s| s.stages.get(command.stage()))
                        .map(|t| t.state);
                    if matches!(
                        command,
                        Command::MemberRegistered(_)
                            | Command::MemberRevoked(_)
                            | Command::MemberRoleAssigned(_)
                    ) {
                        self.apply_roster(&command);
                    } else if let Command::OrderDeclared(c) = &command {
                        let state = self.order_state(&order);
                        state.spec = Some(c.spec.clone());
                        state.version += 1;
                    } else {
                        let state = self.order_state(&order);
                        Self::apply_fold(state, &command, &at, seq)
                            .map_err(KernelError::Refusal)?;
                        state.version += 1;
                        state.dedup.insert(
                            command_id,
                            DedupEntry {
                                outcome: None,
                                stage: Some(command.stage().to_string()),
                            },
                        );
                    }
                    if let Some(saids) = plan_saids {
                        self.mark_said_ordered(&saids);
                    }
                    if pre_ready != Some(crate::transitions::TaskState::Ready)
                        && let Some(s) = self.orders.get_mut(&order)
                        && let Some(t) = s.stages.get_mut(command.stage())
                        && t.state == crate::transitions::TaskState::Ready
                    {
                        t.ready_since_seq = seq;
                    }
                    if matches!(command, Command::PriorityBoost(_)) {
                        let boost_stage = command.stage().to_string();
                        self.apply_p0_quota(&order.clone(), &boost_stage);
                    }
                    if matches!(
                        kind.as_str(),
                        "ArchiveStage" | "ReleaseStage" | "ExpireStage"
                    ) {
                        self.promote_pending_p0();
                    }
                    if matches!(command, Command::Take(_)) {
                        let take_stage = command.stage().to_string();
                        self.register_lane_conflict(&order.clone(), &take_stage);
                    }
                    if matches!(kind.as_str(), "CommitChange" | "HandIn" | "ReleaseStage") {
                        let key = format!("{}:{}", order, input.stage);
                        if let Some(cap) = self.capabilities.get_mut(&key) {
                            cap.consumed.insert(format!("{}:{}", kind, input.change));
                        }
                    }
                    if kind == "ReleaseStage" {
                        self.baselines.remove(&(order.clone(), input.stage.clone()));
                        self.baseline_seqs
                            .remove(&(order.clone(), input.stage.clone()));
                        self.baseline_roots.remove(&(order, input.stage.clone()));
                    }
                }
                continue;
            }
            if version != 2 && version != 3 {
                return Err(KernelError::UnsupportedVersion { version });
            }
            let record: JournalLine =
                serde_json::from_value(value).map_err(|e| KernelError::JournalCorrupt {
                    line: i + 1,
                    detail: e.to_string(),
                })?;
            let (skip, next) = seq_advance(self.seq, record.seq, checkpoint_seq);
            if skip {
                continue;
            }
            if record.v >= 3 && !epoch_in_ring(self.epoch, record.epoch) {
                return Err(KernelError::UnverifiableEpoch {
                    epoch: record.epoch,
                });
            }
            if record.prev != self.last_hash || !verify_line_hash(&self.secret_bytes, raw, &record)
            {
                return Err(KernelError::HashChainBroken {
                    seq: record.seq,
                    version: u64::from(record.v),
                });
            }
            self.last_hash = record.hash.clone();
            self.seq = next;
            if record.typ == "sealed_commit" {
                self.sealed.insert(
                    (
                        record.order.clone(),
                        record.stage.clone(),
                        record.kind.clone(),
                    ),
                    crate::orderdef::SealedCommit {
                        id: record.kind.clone(),
                        commitment: record.digest.clone(),
                        judge_fp: record.command_id.clone(),
                        executed: false,
                    },
                );
            } else if record.typ == "session_registered" {
                if !record.order.is_empty() && !record.digest.is_empty() {
                    self.sessions
                        .insert(record.order.clone(), record.digest.clone());
                }
            } else if record.typ == "intent" {
                let event =
                    record
                        .intent_event
                        .clone()
                        .ok_or_else(|| KernelError::JournalCorrupt {
                            line: i + 1,
                            detail: "intent record without event".to_string(),
                        })?;
                crate::intent::apply(&mut self.intent, &event).map_err(|r| {
                    KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: format!("intent replay refused: {}", r.render()),
                    }
                })?;
            } else if record.typ == "roster" {
                let input = record.input.clone().unwrap_or_default();
                let command = Command::from_kind_str(&record.kind, input).ok_or_else(|| {
                    KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: format!("roster replay unknown kind: {}", record.kind),
                    }
                })?;
                self.apply_roster(&command);
            } else if record.typ == "order_declared" {
                let spec = record.input.clone().and_then(|w| w.spec).ok_or_else(|| {
                    KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: "order_declared record without spec".to_string(),
                    }
                })?;
                let state = self.order_state(&record.order);
                state.spec = Some(spec);
                state.version += 1;
            } else if record.typ == "quality" {
                let quality =
                    record
                        .quality
                        .clone()
                        .ok_or_else(|| KernelError::JournalCorrupt {
                            line: i + 1,
                            detail: "quality record without quality".to_string(),
                        })?;
                if !quality.sig.is_empty()
                    && !self.quality_sig_valid(&record.order, &record.stage, record.seq, &quality)
                {
                    return Err(KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: "quality signature mismatch".to_string(),
                    });
                }
                let sealed_done: Vec<String> = quality
                    .evidence
                    .iter()
                    .filter(|(_, stamp)| stamp.origin == "sealed")
                    .map(|(id, _)| id.clone())
                    .collect();
                let state = self.order_state(&record.order);
                if let Some(task) = state.stages.get_mut(&record.stage) {
                    let mut registry = task.metric_dirs.clone();
                    registry.extend(quality.metric_dirs.iter().map(|(k, v)| (k.clone(), *v)));
                    let dirs = Self::ratchet_dirs(&task.conditions, &registry, None);
                    let mut joined = crate::orderdef::Quality::default();
                    for base in [&task.best_quality, &task.prev_quality, &task.quality]
                        .into_iter()
                        .flatten()
                    {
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
                    if let Some(commit) = self.sealed.get_mut(&(
                        record.order.clone(),
                        record.stage.clone(),
                        sealed_id,
                    )) {
                        commit.executed = true;
                    }
                }
            } else if record.typ == "gate_debt" {
                if !self.gate_debts.iter().any(|d| d.id == record.digest) {
                    self.gate_debts.push(crate::orderdef::GateDebt {
                        id: record.digest.clone(),
                        order: record.order.clone(),
                        fingerprint: record.kind.clone(),
                        seq: record.seq,
                        reason: record.outcome.clone().unwrap_or_default(),
                        settled: false,
                    });
                }
            } else if record.typ == "gate_debt_settled" {
                if let Some(debt) = self.gate_debts.iter_mut().find(|d| d.id == record.digest) {
                    debt.settled = true;
                }
            } else if record.typ == "baseline_replaced" {
                self.baselines
                    .remove(&(record.order.clone(), record.stage.clone()));
                self.baseline_seqs
                    .remove(&(record.order.clone(), record.stage.clone()));
                self.baseline_roots
                    .remove(&(record.order.clone(), record.stage.clone()));
            } else if record.typ == "credential" {
                let payload = record.payload.ok_or_else(|| KernelError::JournalCorrupt {
                    line: i + 1,
                    detail: "credential without payload".to_string(),
                })?;
                if payload.v == 2 && !self.credential_sig_valid(&payload, &record.digest) {
                    return Err(KernelError::JournalCorrupt {
                        line: i + 1,
                        detail: "credential signature mismatch".to_string(),
                    });
                }
                let key = format!("{}:{}", record.order, record.stage);
                self.capabilities.insert(
                    key,
                    Capability {
                        consumed: HashSet::new(),
                        digest: record.digest.clone(),
                        payload,
                        deadline: None,
                    },
                );
            } else {
                let input = record.input.clone().unwrap_or_default();
                let command =
                    Command::from_kind_str(&record.kind, input.clone()).ok_or_else(|| {
                        KernelError::Refusal(Refusal::UnknownCommand {
                            kind: record.kind.clone(),
                        })
                    })?;
                let plan_saids: Option<Vec<String>> = if let Command::Plan(pc) = &command {
                    Some(pc.said.clone())
                } else {
                    None
                };
                let pre_ready = self
                    .orders
                    .get(&record.order)
                    .and_then(|s| s.stages.get(command.stage()))
                    .map(|t| t.state);
                let state = self.order_state(&record.order);
                Self::apply_fold(state, &command, &record.at, record.seq)
                    .map_err(KernelError::Refusal)?;
                state.version += 1;
                let replay_stage = command.stage().to_string();
                state.dedup.insert(
                    record.command_id.clone(),
                    DedupEntry {
                        outcome: None,
                        stage: Some(replay_stage),
                    },
                );
                if let Some(saids) = plan_saids {
                    self.mark_said_ordered(&saids);
                }
                if pre_ready != Some(crate::transitions::TaskState::Ready)
                    && let Some(s) = self.orders.get_mut(&record.order)
                    && let Some(t) = s.stages.get_mut(command.stage())
                    && t.state == crate::transitions::TaskState::Ready
                {
                    t.ready_since_seq = record.seq;
                }
                if matches!(command, Command::PriorityBoost(_)) {
                    let boost_stage = command.stage().to_string();
                    let boost_order = record.order.clone();
                    self.apply_p0_quota(&boost_order, &boost_stage);
                }
                if matches!(
                    record.kind.as_str(),
                    "ArchiveStage" | "ReleaseStage" | "ExpireStage"
                ) {
                    self.promote_pending_p0();
                }
                if matches!(command, Command::Take(_)) {
                    let take_stage = command.stage().to_string();
                    let take_order = record.order.clone();
                    self.register_lane_conflict(&take_order, &take_stage);
                }
                if matches!(
                    record.kind.as_str(),
                    "CommitChange" | "HandIn" | "ReleaseStage"
                ) {
                    let key = format!("{}:{}", record.order, input.stage);
                    if let Some(cap) = self.capabilities.get_mut(&key) {
                        cap.consumed
                            .insert(format!("{}:{}", record.kind, input.change));
                    }
                }
                if record.kind == "ReleaseStage" {
                    self.baselines
                        .remove(&(record.order.clone(), input.stage.clone()));
                    self.baseline_seqs
                        .remove(&(record.order.clone(), input.stage.clone()));
                    self.baseline_roots
                        .remove(&(record.order.clone(), input.stage.clone()));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn recover(&mut self) -> Result<(), KernelError> {
        let text = self.journal_text();
        self.recover_from(&text)
    }

    pub(crate) fn recover_from(&mut self, journal_text: &str) -> Result<(), KernelError> {
        let journal_epoch_max = Self::journal_max_epoch(journal_text);
        let mut checkpoint_seq = 0u64;
        let cp_path = self.dir.join("checkpoint.json");
        if cp_path.exists() {
            let text = std::fs::read_to_string(&cp_path)?;
            let peek: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
                KernelError::Io(IoFailure::message(format!("checkpoint corrupt: {e}")))
            })?;
            if peek.get("v").is_none() {
                let v1: V1Checkpoint = serde_json::from_value(peek).map_err(|e| {
                    KernelError::Io(IoFailure::message(format!("checkpoint v1 corrupt: {e}")))
                })?;
                checkpoint_seq = v1.seq;
                self.seq = v1.seq;
                for (order, saved) in v1.orders {
                    let mut state = OrderState::new();
                    state.dedup = saved
                        .dedup
                        .into_iter()
                        .map(|k| {
                            (
                                k,
                                DedupEntry {
                                    outcome: None,
                                    stage: None,
                                },
                            )
                        })
                        .collect();
                    for (id, reason, stage) in saved.dedup_refused {
                        state.dedup.insert(
                            id,
                            DedupEntry {
                                outcome: Some(reason),
                                stage: if stage.is_empty() { None } else { Some(stage) },
                            },
                        );
                    }
                    state.spec = saved.spec.clone();
                    state.stages = saved.stages;
                    state.version = saved.version;
                    state.rebuild_indexes();
                    self.orders.insert(order, state);
                }
                for saved in v1.capabilities {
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
            let cp: CheckpointFile = serde_json::from_str(&text).map_err(|e| {
                KernelError::Io(IoFailure::message(format!("checkpoint corrupt: {e}")))
            })?;
            if cp.v != 2 {
                return Err(KernelError::UnsupportedVersion {
                    version: u64::from(cp.v),
                });
            }
            if cp.digest.is_empty() {
                return Err(KernelError::Checkpoint(IoFailure::message(
                    "checkpoint digest missing".to_string(),
                )));
            }
            {
                let mut probe = cp.clone();
                probe.digest = String::new();
                let expect = sha256_hex(
                    serde_json::to_string(&probe)
                        .map_err(|e| {
                            KernelError::Io(IoFailure::message(format!(
                                "checkpoint digest compute: {e}"
                            )))
                        })?
                        .as_bytes(),
                );
                if expect != cp.digest {
                    let legacy_ok = cp.baselines.is_empty()
                        && cp.sessions.is_empty()
                        && cp.credential_epoch == 0
                        && cp.sealed.is_empty()
                        && legacy_checkpoint_digest_ok(&text, &cp.digest);
                    if !legacy_ok {
                        return Err(KernelError::Checkpoint(IoFailure::message(
                            "checkpoint digest mismatch".to_string(),
                        )));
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
                    for quality in [&task.quality, &task.prev_quality, &task.best_quality]
                        .into_iter()
                        .flatten()
                    {
                        if !quality.sig.is_empty()
                            && !self.quality_sig_valid(order_id, &task.id, quality.seq, quality)
                        {
                            return Err(KernelError::Checkpoint(IoFailure::message(
                                "checkpoint quality signature mismatch".to_string(),
                            )));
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
            self.roster = cp
                .roster
                .iter()
                .map(|m| (m.member.clone(), m.clone()))
                .collect();
            self.anon_plan_offer = cp.anon_plan_offer;
            for saved in &cp.sealed {
                self.sealed.insert(
                    (
                        saved.order.clone(),
                        saved.stage.clone(),
                        saved.commit.id.clone(),
                    ),
                    saved.commit.clone(),
                );
            }
            for saved in &cp.baselines {
                self.baselines.insert(
                    (saved.order.clone(), saved.stage.clone()),
                    saved.manifest.clone(),
                );
                self.baseline_seqs
                    .insert((saved.order.clone(), saved.stage.clone()), saved.seq);
                if let Some(root) = &saved.root
                    && !root.is_empty()
                {
                    self.baseline_roots.insert(
                        (saved.order.clone(), saved.stage.clone()),
                        PathBuf::from(root),
                    );
                }
            }
            self.gate_debts = cp.gate_debts.clone();
            for (order, saved) in cp.orders {
                let mut state = OrderState::new();
                let mut dedup = HashMap::new();
                for key in saved.dedup {
                    dedup.insert(
                        key,
                        DedupEntry {
                            outcome: None,
                            stage: None,
                        },
                    );
                }
                for (id, reason, stage) in saved.dedup_refused {
                    dedup.insert(
                        id,
                        DedupEntry {
                            outcome: Some(reason),
                            stage: if stage.is_empty() { None } else { Some(stage) },
                        },
                    );
                }
                state.dedup = dedup;
                state.spec = saved.spec.clone();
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
            checkpoint_every: 0,
            credential_epoch: 0,
            roster: BTreeMap::new(),
            anon_plan_offer: 0,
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
            prove_timeout: Self::prove_timeout_from_env(),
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

    // 一次性遷移救援：先驗證 prev 鏈連續與每行 raw 雜湊（不以現行 struct 重序列化比對舊雜湊），
    // 通過後整鏈重寫為 v3；prev 真斷裂或雜湊不符即 fail-closed 並明示斷點 seq。
    fn stamp_migration(
        text: &str,
        secret: &[u8],
        epoch: u32,
    ) -> Result<Vec<JournalLine>, KernelError> {
        let key = epoch_key(secret, epoch);
        let mut stamped: Vec<JournalLine> = Vec::new();
        let mut prev = ZERO_HASH.to_string();
        let mut expect_prev = ZERO_HASH.to_string();
        for raw in text.lines().filter(|l| !l.trim().is_empty()) {
            let value: serde_json::Value =
                serde_json::from_str(raw).map_err(|e| KernelError::JournalCorrupt {
                    line: 0,
                    detail: format!("migrate parse: {e}"),
                })?;
            let version = value.get("v").and_then(|v| v.as_u64()).unwrap_or(1);
            let seq = value.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
            if version >= 2 {
                let orig_prev = value.get("prev").and_then(|v| v.as_str()).unwrap_or("");
                let orig_hash = value.get("hash").and_then(|v| v.as_str()).unwrap_or("");
                let raw_ok = if version >= 3 {
                    let ep = value.get("epoch").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    hash_v3_raw(raw, &epoch_key(secret, ep), seq, orig_prev).as_deref()
                        == Some(orig_hash)
                } else {
                    record_hash_raw(raw).as_deref() == Some(orig_hash)
                };
                if orig_prev != expect_prev || !raw_ok {
                    return Err(KernelError::HashChainBroken { seq, version });
                }
                expect_prev = orig_hash.to_string();
            }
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
                    typ: value
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    order: value
                        .get("order")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    kind: value
                        .get("kind")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    command_id: value
                        .get("commandId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    at: value
                        .get("at")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    input: Some(input),
                    outcome: None,
                    stage: value
                        .get("stage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    digest: value
                        .get("digest")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    payload: value
                        .get("payload")
                        .and_then(|p| serde_json::from_value(p.clone()).ok()),
                    intent_event: None,
                    quality: None,
                    epoch,
                }
            } else {
                let mut l: JournalLine =
                    serde_json::from_value(value).map_err(|e| KernelError::JournalCorrupt {
                        line: 0,
                        detail: format!("migrate record: {e}"),
                    })?;
                l.v = 3;
                l.epoch = epoch;
                l.prev = prev.clone();
                l.hash = String::new();
                l
            };
            line.hash = hash_v3(&line, &key);
            prev = line.hash.clone();
            stamped.push(line);
        }
        Ok(stamped)
    }

    pub fn migrate_journal(dir: &Path) -> Result<usize, KernelError> {
        let has_segments = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.file_name().to_string_lossy().starts_with("seg-"))
            })
            .unwrap_or(false);
        let journal_log = dir.join("journal.log");
        // journal.log 型目錄走結構先驗路徑：不經 Engine::open 全量 replay，
        // 形狀漂移的舊 journal 也能救援；segment 型仍經 Engine 讀取原文。
        let (text, secret, epoch, engine_opt): (String, Vec<u8>, u32, Option<Engine>) =
            if !has_segments && journal_log.is_file() {
                let text = std::fs::read_to_string(&journal_log)?;
                let secret = load_or_create_secret(&dir.join("secret"))?;
                let epoch = std::fs::read_to_string(dir.join("checkpoint.json"))
                    .ok()
                    .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                    .and_then(|v| v.get("epoch").and_then(|e| e.as_u64()))
                    .unwrap_or(0) as u32;
                (text, secret, epoch, None)
            } else {
                let engine = Engine::open(dir, u64::MAX)?;
                let text = engine.journal_text();
                let epoch = engine.epoch;
                let secret = engine.secret_bytes.clone();
                (text, secret, epoch, Some(engine))
            };
        let stamped = Self::stamp_migration(&text, &secret, epoch)?;
        let count = stamped.len();
        drop(engine_opt);
        let archive = dir.join(".migrated-v2");
        if archive.exists() {
            return Err(KernelError::Io(IoFailure::message(
                "migration archive already exists".to_string(),
            )));
        }
        // 原 journal 逐字備份（fail-closed 驗證通過後才寫，備份已存在即拒絕覆寫）。
        let backup = dir.join("journal.log.v2.bak");
        if backup.exists() {
            return Err(KernelError::Io(IoFailure::message(
                "migration backup already exists".to_string(),
            )));
        }
        std::fs::write(&backup, &text)?;
        sync_dir(dir)?;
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
        let body = stamped
            .iter()
            .map(|l| serde_json::to_string(l).unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        let tmp = dir.join("journal.log.tmp");
        std::fs::write(&tmp, format!("{body}\n"))?;
        std::fs::rename(&tmp, dir.join("journal.log"))?;
        sync_dir(dir)?;
        let mut engine = Engine::open(dir, u64::MAX)?;
        engine.checkpoint()?;
        Ok(count)
    }

    pub fn checkpoint(&mut self) -> Result<(), KernelError> {
        let mut orders = BTreeMap::new();
        for (order, state) in &self.orders {
            orders.insert(
                order.clone(),
                SavedOrder {
                    dedup: state
                        .dedup
                        .iter()
                        .filter(|(_, v)| v.outcome.is_none())
                        .map(|(k, _)| k.clone())
                        .collect(),
                    dedup_refused: {
                        let mut refused: Vec<(String, String, String)> = state
                            .dedup
                            .iter()
                            .filter_map(|(k, e)| {
                                e.outcome.as_ref().map(|r| {
                                    (k.clone(), r.clone(), e.stage.clone().unwrap_or_default())
                                })
                            })
                            .collect();
                        refused.sort();
                        refused
                    },
                    stages: state.stages.clone(),
                    version: state.version,
                    spec: state.spec.clone(),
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
                .map(|((order, stage, _), commit)| SavedSealed {
                    order: order.clone(),
                    stage: stage.clone(),
                    commit: commit.clone(),
                })
                .collect(),
            baselines: {
                let mut saved: Vec<SavedBaseline> = self
                    .baselines
                    .iter()
                    .map(|((order, stage), manifest)| SavedBaseline {
                        order: order.clone(),
                        stage: stage.clone(),
                        manifest: manifest.clone(),
                        seq: self
                            .baseline_seqs
                            .get(&(order.clone(), stage.clone()))
                            .copied()
                            .unwrap_or(0),
                        root: self
                            .baseline_roots
                            .get(&(order.clone(), stage.clone()))
                            .map(|root| root.to_string_lossy().to_string()),
                    })
                    .collect();
                saved.sort_by_key(|a| (a.order.clone(), a.stage.clone()));
                saved.sort_by_key(|b| (b.order.clone(), b.stage.clone()));
                saved
            },
            gate_debts: self.gate_debts.clone(),
            roster: self.roster.values().cloned().collect(),
            anon_plan_offer: self.anon_plan_offer,
        };
        cp.digest = sha256_hex(
            serde_json::to_string(&cp)
                .map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?
                .as_bytes(),
        );
        let tmp = self.dir.join("checkpoint.json.tmp");
        {
            let mut f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp)?;
            f.write_all(
                serde_json::to_string(&cp)
                    .map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?
                    .as_bytes(),
            )?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, self.dir.join("checkpoint.json"))?;
        sync_dir(&self.dir)?;
        let legacy = self
            .journal
            .as_ref()
            .map(|j| j.is_file_journal())
            .unwrap_or(false);
        if legacy {
            use crate::journal::Journal as _;
            let text = self
                .journal
                .as_ref()
                .map(|j| j.read_all())
                .unwrap_or_default();
            let mut migrated = crate::journal::MmapJournal::open(&self.dir)?;
            if !text.trim().is_empty() {
                let payload = if text.ends_with('\n') {
                    text
                } else {
                    format!("{text}\n")
                };
                migrated.append(&payload)?;
                migrated.sync()?;
            }
            self.journal = Some(Box::new(migrated));
            let _ = std::fs::remove_file(self.dir.join("journal.log"));
            sync_dir(&self.dir)?;
        } else if let Some(journal) = self.journal.as_mut() {
            journal.gc_segments(self.seq)?;
        }
        let keep: std::collections::BTreeSet<String> = self
            .baselines
            .values()
            .flat_map(|m| m.values())
            .filter_map(|e| e.hash.clone())
            .collect();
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

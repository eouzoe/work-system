use crate::engine::{
    AcceptCmd, Command, EngineHandle, Job, OfferCmd, PlanCmd, RetractCmd, SealCommitCmd, TakeCmd,
    apply_command_signature,
};
use crate::model::Refusal;
use crate::orderdef::{Direction, SealedReveal};
use crate::router::{AnomalyInput, Clarity, EffectClass};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Deserialize, JsonSchema)]
struct OrderStage {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
}
#[derive(Deserialize, JsonSchema)]
struct OrderStageSession {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
    session: String,
    #[serde(default)]
    role: String,
    /// 該段工作根的絕對路徑；缺省沿用引擎預設 workspace 根（舊行為）。
    #[serde(default)]
    workspace: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct OfferParams {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
    session: String,
    clarity: Option<Clarity>,
    #[serde(rename = "comp", default)]
    compensation_known: Option<bool>,
    #[serde(rename = "cred", default)]
    credential_ok: Option<bool>,
    #[serde(rename = "cls", default)]
    effect_class: Option<EffectClass>,
    #[serde(default)]
    legal: Option<bool>,
    #[serde(rename = "occ", default)]
    occurred: Option<bool>,
    #[serde(rename = "rev", default)]
    reversible: Option<bool>,
}

impl OfferParams {
    fn intent(&self) -> Result<Option<AnomalyInput>, String> {
        let fields = [
            self.clarity.is_some(),
            self.compensation_known.is_some(),
            self.credential_ok.is_some(),
            self.effect_class.is_some(),
            self.legal.is_some(),
            self.occurred.is_some(),
            self.reversible.is_some(),
        ];
        if fields.iter().all(|f| !f) {
            return Ok(None);
        }
        if fields.iter().any(|f| !f) {
            return Err("派工意圖欄位不完整：七個欄位要嘛全給，要嘛都不給".to_string());
        }
        Ok(Some(AnomalyInput {
            clarity: self.clarity.unwrap(),
            compensation_known: self.compensation_known.unwrap(),
            credential_ok: self.credential_ok.unwrap(),
            effect_class: self.effect_class.unwrap(),
            legal: self.legal.unwrap(),
            occurred: self.occurred.unwrap(),
            reversible: self.reversible.unwrap(),
        }))
    }
}

#[derive(Deserialize, JsonSchema)]
struct ReleaseParams {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
    session: String,
    reason: String,
}
#[derive(Deserialize, JsonSchema)]
struct PriorityBoostParams {
    order: String,
    #[serde(default)]
    project: Option<String>,
    stage: String,
    #[serde(rename = "toClass")]
    to_class: String,
    said: Vec<String>,
    reason: String,
    #[serde(default, rename = "expirySeq")]
    expiry_seq: u64,
}
#[derive(Deserialize, JsonSchema)]
struct AcceptParams {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
    session: String,
    #[serde(default)]
    sealed_id: Option<String>,
    #[serde(default)]
    sealed_run: Option<String>,
    #[serde(default)]
    sealed_metric: Option<String>,
    #[serde(default)]
    sealed_bound: Option<i64>,
    #[serde(default)]
    sealed_direction: Option<String>,
    #[serde(default)]
    sealed_salt: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SealParams {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
    session: String,
    id: String,
    commitment: String,
}

#[derive(Deserialize, JsonSchema)]
struct StatusParams {
    #[serde(default)]
    project: Option<String>,
    order: String,
}
#[derive(Deserialize, JsonSchema)]
struct NextParams {
    line: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default, rename = "allProjects")]
    all_projects: bool,
}
#[derive(Deserialize, JsonSchema)]
struct RootParams {
    root: String,
}
#[derive(Deserialize, JsonSchema)]
struct InitParams {
    root: String,
    name: String,
    lines: Vec<String>,
    #[serde(rename = "microOrder", default)]
    micro_order: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct MicroCreateParams {
    slug: String,
    title: String,
    check: String,
    said: String,
    touches: Vec<String>,
    session: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct MicroDoneParams {
    slug: String,
}
#[derive(Deserialize, JsonSchema)]
struct ObserveParams {
    order: Option<String>,
    kind: Option<String>,
    tail: Option<u32>,
}
#[derive(Deserialize, JsonSchema)]
struct EmptyParams {}

#[derive(Deserialize, JsonSchema)]
struct IntentClassifyParams {
    said: String,
    reading: String,
    verdict: crate::intent::Verdict,
    #[serde(default)]
    session: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct IntentStatusParams {
    spoken: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct IntentImportParams {
    events: Vec<crate::intent::Event>,
}

#[derive(Deserialize, JsonSchema)]
struct MemberRegisterParams {
    #[serde(default)]
    project: Option<String>,
    member: String,
    #[serde(rename = "pubkeyFp")]
    pubkey_fp: String,
    roles: Vec<String>,
    session: String,
}

#[derive(Deserialize, JsonSchema)]
struct MemberRevokeParams {
    #[serde(default)]
    project: Option<String>,
    member: String,
    session: String,
}

#[derive(Deserialize, JsonSchema)]
struct MemberRoleParams {
    #[serde(default)]
    project: Option<String>,
    member: String,
    roles: Vec<String>,
    session: String,
}

#[derive(Deserialize, JsonSchema)]
struct ExpandParams {
    #[serde(default)]
    project: Option<String>,
    spec: crate::orderdef::OrderSpec,
    processes: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    item: Option<String>,
    #[serde(default, rename = "allowedTouches")]
    allowed_touches: Vec<String>,
    #[serde(default)]
    session: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct DispositionParams {
    node: String,
    disposition: String,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize, JsonSchema)]
struct PlanParams {
    #[serde(default)]
    project: Option<String>,
    order: String,
    stage: String,
    line: String,
    run: String,
    outcome: String,
    needs: Vec<String>,
    said: Vec<String>,
    #[serde(default)]
    touches: Vec<String>,
    conditions: Vec<crate::orderdef::ConditionDef>,
    deliverables: Vec<crate::orderdef::Deliverable>,
    #[serde(rename = "changeDefs", default)]
    change_defs: Vec<crate::orderdef::ChangeDef>,
    #[serde(default)]
    matrix: Vec<crate::orderdef::MatrixCell>,
    #[serde(default)]
    waivers: Vec<crate::orderdef::Waiver>,
    #[serde(default, rename = "stageKind")]
    stage_kind: Option<String>,
    #[serde(default, rename = "minExecution")]
    min_execution: Option<f64>,
    #[serde(default, rename = "verifyEnvs")]
    verify_envs: Vec<crate::orderdef::EnvDecl>,
    #[serde(default, rename = "feedbackRefs")]
    feedback_refs: Vec<String>,
    #[serde(default)]
    priority: Option<crate::orderdef::PriorityClass>,
    #[serde(default)]
    importance: u8,
    #[serde(default)]
    urgency: u8,
    #[serde(default)]
    cost: String,
    #[serde(default)]
    flaky: bool,
    #[serde(default)]
    expedite: bool,
    #[serde(default)]
    freeze: bool,
    #[serde(default)]
    propositions: Vec<crate::orderdef::PropositionDecl>,
    #[serde(default, rename = "orchestraRoles")]
    orchestra_roles: Vec<String>,
    #[serde(default, rename = "resourceNeeds")]
    resource_needs: Vec<String>,
    #[serde(default)]
    research_refs: Vec<String>,
    #[serde(default, rename = "mvpContract")]
    mvp_contract: Option<crate::contract::mvp::MvpContract>,
}

pub struct WorkServer {
    engine: Option<std::sync::Arc<EngineHandle>>,
    engines: Mutex<HashMap<String, std::sync::Arc<EngineHandle>>>,
    startup_error: Option<String>,
    keys: Mutex<HashMap<String, [u8; 32]>>,
    snapshot: Option<Mutex<SnapshotCore>>,
}

pub struct SnapshotCore {
    engine: crate::engine::Engine,
    dir: PathBuf,
    key: Vec<(String, u64, String)>,
}

pub const LOCKED_BOARD_MSG: &str = "另一伺服器持有此板面寫鎖（pid 檔案/鎖持有者可查），讀取走快照最新已同步狀態，寫入請至持有伺服器的工作區操作";

fn snapshot_key(dir: &Path) -> Vec<(String, u64, String)> {
    // 內容雜湊鍵：mmap 未 sync 前 mtime 不可靠（頁面髒頁未必更新），整檔雜湊才看得見未落盤 append。
    // 成本：每次快照讀取對相關檔案各做一次 SHA-256（segment 為 16MiB 預分配，約毫秒級）。
    fn stamp(path: &Path) -> Option<(String, u64, String)> {
        use sha2::Digest;
        let data = std::fs::read(path).ok()?;
        let digest = sha2::Sha256::digest(&data);
        let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        Some((
            path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            data.len() as u64,
            hash,
        ))
    }
    let mut out: Vec<(String, u64, String)> = Vec::new();
    for name in ["journal.log", "checkpoint.json"] {
        if let Some(entry) = stamp(&dir.join(name)) {
            out.push(entry);
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            if entry.file_name().to_string_lossy().starts_with("seg-")
                && let Some(stamped) = stamp(&entry.path())
            {
                out.push(stamped);
            }
        }
    }
    out.sort();
    out
}

fn format_board(
    board: &std::collections::BTreeMap<String, crate::model::Task>,
    order: &str,
) -> String {
    if board.is_empty() {
        format!("（單 {order} 尚無任何段）")
    } else {
        board
            .values()
            .map(|t| {
                format!(
                    "{} {} owner={} attempt={} outcome={}",
                    t.id,
                    t.state.as_str(),
                    t.owner,
                    t.attempt,
                    t.outcome
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn new_command_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("getrandom");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn binary_git_sha() -> String {
    option_env!("WS_GIT_SHA").unwrap_or_default().to_string()
}

pub fn binary_version() -> String {
    let sha = binary_git_sha();
    let short = if sha.len() >= 8 {
        &sha[..8]
    } else if sha.is_empty() {
        "unknown"
    } else {
        sha.as_str()
    };
    format!("{}+{}", env!("CARGO_PKG_VERSION"), short)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BinaryFreshness {
    Current,
    Behind {
        count: u64,
        embedded: String,
        head: String,
    },
    Unknown(String),
}

pub fn freshness_from(embedded: &str, head: Option<&str>, ahead: Option<u64>) -> BinaryFreshness {
    if embedded.is_empty() {
        return BinaryFreshness::Unknown("build sha 未注入".to_string());
    }
    let Some(head) = head else {
        return BinaryFreshness::Unknown("無法讀取倉庫 HEAD".to_string());
    };
    if head == embedded || head.starts_with(embedded) || embedded.starts_with(head) {
        return BinaryFreshness::Current;
    }
    match ahead {
        Some(0) => BinaryFreshness::Current,
        Some(count) => BinaryFreshness::Behind {
            count,
            embedded: embedded.to_string(),
            head: head.to_string(),
        },
        None => BinaryFreshness::Unknown("binary sha 非此倉庫祖先".to_string()),
    }
}

fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn binary_freshness(root: &Path) -> BinaryFreshness {
    let embedded = binary_git_sha();
    let head = git_output(root, &["rev-parse", "HEAD"]);
    let Some(head_text) = head.as_deref() else {
        return freshness_from(&embedded, None, None);
    };
    if head_text == embedded || head_text.starts_with(&embedded) || embedded.starts_with(head_text)
    {
        return freshness_from(&embedded, Some(head_text), Some(0));
    }
    let ancestor = git_output(root, &["merge-base", "--is-ancestor", &embedded, "HEAD"]).is_some();
    if ancestor {
        let range = format!("{embedded}..HEAD");
        let count = git_output(root, &["rev-list", "--count", &range])
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        freshness_from(&embedded, Some(head_text), Some(count))
    } else {
        freshness_from(&embedded, Some(head_text), None)
    }
}

fn short_sha(sha: &str) -> &str {
    if sha.len() >= 8 { &sha[..8] } else { sha }
}

fn doctor_report(root: &str) -> String {
    let base = std::path::Path::new(root);
    let mut missing: Vec<String> = Vec::new();
    if !base.is_dir() {
        missing.push(format!("{root} 不是目錄"));
    }
    if !base.join(".work-system/config.toml").exists() {
        missing.push(".work-system/config.toml".to_string());
    }
    if !base.join(".work-system-rust").is_dir() {
        missing.push(".work-system-rust".to_string());
    }
    let journal_path = base.join(".work-system-rust").join("journal.log");
    if journal_path.is_file()
        && let Ok(text) = std::fs::read_to_string(&journal_path)
    {
        let mut last = String::new();
        for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let ok = (|| {
                let v: serde_json::Value = serde_json::from_str(line).ok()?;
                let prev = v.get("prev")?.as_str()?;
                let hash = v.get("hash")?.as_str()?;
                if last.is_empty() {
                    last = prev.to_string();
                }
                if prev != last {
                    return None;
                }
                if crate::engine::record_hash_raw(line).as_deref() != Some(hash) {
                    return None;
                }
                last = hash.to_string();
                Some(())
            })()
            .is_some();
            if !ok {
                missing.push(format!("journal 斷鏈於第 {} 行", i + 1));
                break;
            }
        }
    }
    let replica_dir = base.join(".work-system-rust-replica");
    let mut replica_note: Option<String> = None;
    if replica_dir.is_dir() {
        match crate::mmaplog::MmapLog::compare_replicas(
            &base.join(".work-system-rust"),
            &replica_dir,
        ) {
            Ok(cmp) if cmp.diverged => {
                let (seq, hash_a, hash_b) =
                    cmp.divergence.expect("diverged comparison carries point");
                missing.push(format!(
                    "replica 分叉於 seq {seq}（hash {hash_a} vs {hash_b}），fail-closed 拒絕同步"
                ));
            }
            Ok(cmp) => {
                replica_note = Some(format!(
                    "replica ancestor_seq={} diverged=false",
                    cmp.ancestor_seq
                ));
            }
            Err(e) => missing.push(format!("replica 比對失敗：{e}")),
        }
    }
    let mut body = if missing.is_empty() {
        match replica_note {
            Some(note) => format!("doctor: clean ({root}) {note}"),
            None => format!("doctor: clean ({root})"),
        }
    } else {
        format!("doctor: 缺少 {}", missing.join("、"))
    };
    // seal v2：列出帶命題密封欄位的 stamp（scope＋證偽＋殘餘＋到期綁定），舊欄位維持。
    if let Ok(text) =
        std::fs::read_to_string(base.join(".work-system-rust").join("checkpoint.json"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
    {
        let mut seal_lines: Vec<String> = Vec::new();
        if let Some(orders) = v.get("orders").and_then(|o| o.as_object()) {
            for (oid, ov) in orders {
                let Some(stages) = ov.get("stages").and_then(|s| s.as_object()) else {
                    continue;
                };
                for (sid, tv) in stages {
                    let Some(evidence) = tv
                        .get("quality")
                        .and_then(|q| q.get("evidence"))
                        .and_then(|e| e.as_object())
                    else {
                        continue;
                    };
                    for (cid, stamp) in evidence {
                        let domain = stamp.get("domain_coverage");
                        let residual = stamp
                            .get("residual_risk")
                            .and_then(|x| x.as_str())
                            .unwrap_or_default();
                        let commit = stamp
                            .get("commit_sha")
                            .and_then(|x| x.as_str())
                            .unwrap_or_default();
                        if domain.is_some() || !residual.is_empty() || !commit.is_empty() {
                            let domain_s = domain
                                .and_then(|d| d.as_array())
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x.as_str())
                                        .collect::<Vec<_>>()
                                        .join(",")
                                })
                                .unwrap_or_default();
                            seal_lines.push(format!("seal {oid}:{sid}:{cid} domain=[{domain_s}] residual={residual} commit={commit}"));
                        }
                    }
                }
            }
        }
        if !seal_lines.is_empty() {
            body.push('\n');
            body.push_str(&seal_lines.join("\n"));
        }
    }
    match binary_freshness(base) {
        BinaryFreshness::Behind {
            count,
            embedded,
            head,
        } => {
            format!(
                "doctor: binary 落後 {count} 提交（binary {} vs HEAD {}），建議重建 binary\n{body}",
                short_sha(&embedded),
                short_sha(&head)
            )
        }
        BinaryFreshness::Current => {
            format!("{body}\nbinary: current ({})", short_sha(&binary_git_sha()))
        }
        BinaryFreshness::Unknown(reason) => format!("{body}\nbinary: 未知來源（{reason}）"),
    }
}

#[tool_router]
impl WorkServer {
    fn eng(&self) -> Result<std::sync::Arc<EngineHandle>, String> {
        self.resolve_engine(None).map(|(_, e)| e)
    }

    fn with_snapshot<R>(&self, f: impl FnOnce(&mut crate::engine::Engine) -> R) -> Option<R> {
        let snap = self.snapshot.as_ref()?;
        let mut guard = snap.lock().unwrap_or_else(|e| e.into_inner());
        let current = snapshot_key(&guard.dir);
        if current != guard.key
            && let Ok(fresh) = crate::engine::Engine::open_readonly(&guard.dir)
        {
            guard.engine = fresh;
            guard.key = current;
        }
        Some(f(&mut guard.engine))
    }

    fn resolve_engine(
        &self,
        project: Option<&str>,
    ) -> Result<(String, std::sync::Arc<EngineHandle>), String> {
        if project.is_none() && self.snapshot.is_some() {
            return Err(LOCKED_BOARD_MSG.to_string());
        }
        if let Some(token) = project {
            let path = crate::projects::projects_registry_path();
            let registry = crate::projects::ProjectRegistry::load(&path)?;
            let entry = registry.by_token(token).ok_or_else(|| {
                format!("project {token} 未登記於 projects.json（先以 work_init 登記該專案）")
            })?;
            return self.cached_open(&entry.board_dir);
        }
        if let Some(engine) = &self.engine {
            let key = self
                .engines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .find(|(_, v)| std::sync::Arc::ptr_eq(*v, engine))
                .map(|(k, _)| k.clone())
                .unwrap_or_else(|| "default".to_string());
            return Ok((key, engine.clone()));
        }
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let path = crate::projects::projects_registry_path();
        let registry = crate::projects::ProjectRegistry::load(&path)?;
        match registry.lookup_cwd(&cwd) {
            Some(entry) => self.cached_open(&entry.board_dir),
            None => Err(self.startup_error.clone().unwrap_or_else(|| {
                format!(
                    "cwd {} 未登記於 projects.json，板面未綁定：帶 project 參數、先 work_init 登記，或設定 WS_ENGINE_DIR",
                    cwd.display()
                )
            })),
        }
    }

    fn cached_open(
        &self,
        board_dir: &str,
    ) -> Result<(String, std::sync::Arc<EngineHandle>), String> {
        let key = std::path::Path::new(board_dir)
            .canonicalize()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| board_dir.to_string());
        if let Some(existing) = self
            .engines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok((key, existing.clone()));
        }
        let handle = EngineHandle::open(std::path::Path::new(board_dir), 1000)
            .map_err(|e| format!("開啟板面 {board_dir} 失敗：{e}"))?;
        let arc = std::sync::Arc::new(handle);
        self.engines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone(), arc.clone());
        Ok((key, arc))
    }

    fn send(&self, order: &str, command: Command) -> String {
        self.send_project(None, order, command)
    }

    fn send_project(&self, project: Option<&str>, order: &str, command: Command) -> String {
        let (_key, engine) = match self.resolve_engine(project) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let job = Job {
            command_id: new_command_id(),
            command,
            order: order.to_string(),
        };
        match engine.send(job) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    fn session_seed_for(
        &self,
        engine_key: &str,
        engine: &EngineHandle,
        session: &str,
    ) -> Result<[u8; 32], String> {
        let cache_key = format!("{engine_key}\0{session}");
        if let Some(seed) = self
            .keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&cache_key)
            .copied()
        {
            return Ok(seed);
        }
        let seed = match engine.session_seed(session) {
            Ok(Some(seed)) => seed,
            Ok(None) => {
                let mut seed = [0u8; 32];
                getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
                seed
            }
            Err(e) => return Err(e.to_string()),
        };
        self.keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cache_key, seed);
        Ok(seed)
    }

    fn register_signer_on(
        engine: &EngineHandle,
        session: &str,
        seed: [u8; 32],
    ) -> Result<(), String> {
        engine
            .register_session_signer(session, seed)
            .map_err(|e| e.to_string())
    }

    fn signed_send(
        &self,
        project: Option<&str>,
        order: &str,
        mut command: Command,
        session: &str,
    ) -> String {
        let (engine_key, engine) = match self.resolve_engine(project) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let seed = match self.session_seed_for(&engine_key, &engine, session) {
            Ok(seed) => seed,
            Err(e) => return e,
        };
        if let Err(e) = Self::register_signer_on(&engine, session, seed) {
            return e;
        }
        let command_id = new_command_id();
        apply_command_signature(&seed, &command_id, order, &mut command);
        match engine.send(Job {
            command_id,
            command,
            order: order.to_string(),
        }) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    fn board_text(&self, engine: &EngineHandle, order: &str) -> String {
        match engine.board(order) {
            Ok(board) => format_board(&board, order),
            Err(e) => format!("引擎讀取失敗：{e}"),
        }
    }

    #[tool(
        name = "work_status",
        description = "看一張單的派工板（每段狀態、持有者、結果）"
    )]
    fn work_status(&self, Parameters(p): Parameters<StatusParams>) -> String {
        if p.project.is_none()
            && let Some(text) =
                self.with_snapshot(|core| format_board(&core.board(&p.order), &p.order))
        {
            return text;
        }
        match self.resolve_engine(p.project.as_deref()) {
            Ok((_key, engine)) => self.board_text(&engine, &p.order),
            Err(m) => m,
        }
    }

    #[tool(
        name = "work_intent_classify",
        description = "把一句原話分類成意圖節點（開新節點、掛既有節點、或判無關）"
    )]
    fn work_intent_classify(&self, Parameters(p): Parameters<IntentClassifyParams>) -> String {
        let event = crate::intent::Event::Classified {
            at: String::new(),
            by: "mcp".to_string(),
            reading: p.reading,
            said: p.said,
            verdict: p.verdict,
            session: p.session.filter(|s| !s.trim().is_empty()),
        };
        let engine = match self.eng() {
            Ok(e) => e,
            Err(m) => return m,
        };
        match engine.apply_intent(event) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "work_intent_status",
        description = "看意圖帳：已分類幾則、開著幾個節點、還欠哪些分類與完成"
    )]
    fn work_intent_status(&self, Parameters(p): Parameters<IntentStatusParams>) -> String {
        let state = if self.snapshot.is_some() {
            match self.with_snapshot(|core| core.intent_state()) {
                Some(state) => state,
                None => {
                    return self
                        .startup_error
                        .clone()
                        .unwrap_or_else(|| "板面未開啟".to_string());
                }
            }
        } else {
            let engine = match self.eng() {
                Ok(e) => e,
                Err(m) => return m,
            };
            match engine.intent_state() {
                Ok(s) => s,
                Err(e) => return format!("引擎讀取失敗：{e}"),
            }
        };
        let missing = crate::intent::missing(&state, &p.spoken);
        let (sess_with, sess_total) = crate::intent::session_coverage(&state);
        let mut out = format!(
            "classified={} nodes={} open={} session_cov={sess_with}/{sess_total}",
            state.classified.len(),
            state.nodes.len(),
            crate::intent::open_nodes(&state).len()
        );
        for said in &missing.said {
            out.push_str(&format!("\n未分類 said:{said}"));
        }
        for loose in &missing.loose {
            out.push_str(&format!("\n未完成 node:{} 要{}", loose.node, loose.step));
        }
        out
    }

    #[tool(
        name = "work_plan",
        description = "開一個新階段（格式與原話引用先過進門檢查）"
    )]
    fn work_plan(&self, Parameters(p): Parameters<PlanParams>) -> String {
        self.signed_send(
            p.project.as_deref(),
            &p.order,
            Command::Plan(PlanCmd {
                stage: p.stage,
                session: "mcp-plan".to_string(),
                pubkey: String::new(),
                sig: String::new(),
                line: p.line,
                run: p.run,
                outcome: p.outcome,
                needs: p.needs,
                order_title: None,
                order_line: None,
                conditions: p.conditions,
                deliverables: p.deliverables,
                change_defs: p.change_defs,
                said: p.said,
                touches: p.touches,
                matrix: p.matrix,
                waivers: p.waivers,
                stage_kind: p.stage_kind,
                min_execution: p.min_execution,
                verify_envs: p.verify_envs,
                feedback_refs: p.feedback_refs,
                priority: p.priority,
                importance: p.importance,
                urgency: p.urgency,
                cost: p.cost,
                flaky: p.flaky,
                expedite: p.expedite,
                freeze: p.freeze,
                propositions: p.propositions,
                orchestra_roles: p.orchestra_roles,
                resource_needs: p.resource_needs,
                research_refs: p.research_refs,
                mvp_contract: p.mvp_contract,
                ..Default::default()
            }),
            "mcp-plan",
        )
    }

    #[tool(
        name = "work_intent_import",
        description = "把一批意圖事件匯入（遷移歷史用，逐筆過同一道判定）"
    )]
    fn work_intent_import(&self, Parameters(p): Parameters<IntentImportParams>) -> String {
        let engine = match self.eng() {
            Ok(e) => e,
            Err(m) => return m,
        };
        let total = p.events.len();
        for (i, event) in p.events.into_iter().enumerate() {
            match engine.apply_intent(event) {
                Ok(None) => {}
                Ok(Some(reason)) => return format!("匯入停在第 {i} 筆：{reason}"),
                Err(e) => return e.to_string(),
            }
        }
        format!("ok imported={total}")
    }

    #[tool(
        name = "work_member_register",
        description = "註冊授權名冊成員（genesis 由 genesis-admin 簽署首位，其後限 admin 簽署；roles 為 admin/planner/engineer/verifier 子集）"
    )]
    fn work_member_register(&self, Parameters(p): Parameters<MemberRegisterParams>) -> String {
        self.signed_send(
            p.project.as_deref(),
            "",
            Command::MemberRegistered(crate::engine::MemberRegisteredCmd {
                member: p.member,
                session: p.session.clone(),
                pubkey: String::new(),
                sig: String::new(),
                pubkey_fp: p.pubkey_fp,
                roles: p.roles,
            }),
            &p.session,
        )
    }

    #[tool(
        name = "work_member_revoke",
        description = "撤銷名冊成員（限 admin 簽署；撤銷推進 credential_epoch 使舊憑證全失效）"
    )]
    fn work_member_revoke(&self, Parameters(p): Parameters<MemberRevokeParams>) -> String {
        self.signed_send(
            p.project.as_deref(),
            "",
            Command::MemberRevoked(crate::engine::MemberRevokedCmd {
                member: p.member,
                session: p.session.clone(),
                pubkey: String::new(),
                sig: String::new(),
            }),
            &p.session,
        )
    }

    #[tool(
        name = "work_member_role",
        description = "指派名冊成員角色（限 admin 簽署；roles 為 admin/planner/engineer/verifier 子集）"
    )]
    fn work_member_role(&self, Parameters(p): Parameters<MemberRoleParams>) -> String {
        self.signed_send(
            p.project.as_deref(),
            "",
            Command::MemberRoleAssigned(crate::engine::MemberRoleAssignedCmd {
                member: p.member,
                session: p.session.clone(),
                pubkey: String::new(),
                sig: String::new(),
                roles: p.roles,
            }),
            &p.session,
        )
    }

    #[tool(
        name = "work_disposition",
        description = "寫入意圖節點處置（ordered/parked/archived；parked 必須附理由，沿用 intent decide 驗證）"
    )]
    fn work_disposition(&self, Parameters(p): Parameters<DispositionParams>) -> String {
        let disposition = match p.disposition.trim().to_lowercase().as_str() {
            "ordered" => crate::intent::Disposition::Ordered,
            "parked" => crate::intent::Disposition::Parked,
            "archived" => crate::intent::Disposition::Archived,
            other => return format!("處置不認識：{other}（只接受 ordered/parked/archived）"),
        };
        let engine = match self.eng() {
            Ok(e) => e,
            Err(m) => return m,
        };
        let event = crate::intent::Event::DispositionSet {
            at: String::new(),
            by: "mcp-disposition".to_string(),
            node: p.node,
            disposition,
            reason: p.reason,
        };
        match engine.apply_intent(event) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "work_expand",
        description = "工單展開（225）：OrderDeclared 持久 → unshaped 准入 → coverage → plan/spawn 純函式 → weaker 防弱化 → 拓撲序逐段 Plan fold"
    )]
    fn work_expand(&self, Parameters(p): Parameters<ExpandParams>) -> String {
        use crate::orderdef::{ExpansionInput, SystemLine};
        let oid = p.spec.id.clone();
        if oid.is_empty() {
            return "OrderSpec.id 為空，拒絕展開".to_string();
        }
        let session = p
            .session
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "mcp-plan".to_string());
        let (_key, engine) = match self.resolve_engine(p.project.as_deref()) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let intent_state = match engine.intent_state() {
            Ok(s) => s,
            Err(e) => return format!("引擎讀取意圖帳失敗：{e}"),
        };
        if let Some(bad) = crate::intent::unshaped_nodes(&intent_state, &oid, &p.spec.nodes) {
            return crate::model::Refusal::UnshapedNode {
                node: bad,
                order: oid.clone(),
            }
            .render();
        }
        let existing_spec = match engine.order_spec(&oid) {
            Ok(s) => s,
            Err(e) => return format!("引擎讀取工單規格失敗：{e}"),
        };
        match &existing_spec {
            Some(stamped) if *stamped != p.spec => {
                return crate::model::Refusal::FingerprintMismatch {
                    incoming: crate::orderdef::spec_fingerprint(&p.spec),
                    stamped: crate::orderdef::spec_fingerprint(stamped),
                }
                .render();
            }
            None => {
                let declared = self.signed_send(
                    p.project.as_deref(),
                    &oid,
                    Command::OrderDeclared(crate::engine::OrderDeclaredCmd {
                        spec: p.spec.clone(),
                        session: session.clone(),
                        pubkey: String::new(),
                        sig: String::new(),
                    }),
                    &session,
                );
                if declared != "ok" {
                    return declared;
                }
            }
            _ => {}
        }
        let mut processes: std::collections::BTreeMap<SystemLine, Vec<String>> =
            std::collections::BTreeMap::new();
        for (name, steps) in &p.processes {
            match SystemLine::from_name(name) {
                Some(line) => {
                    processes.insert(line, steps.clone());
                }
                None => return format!("流程線不認識：{name}"),
            }
        }
        let input = ExpansionInput {
            order: p.spec.clone(),
            processes,
            allowed_touches: p.allowed_touches.clone(),
        };
        let mode = if p.mode.trim().is_empty() {
            "plan".to_string()
        } else {
            p.mode.trim().to_lowercase()
        };
        let board_now = match engine.board(&oid) {
            Ok(b) => b,
            Err(e) => return format!("引擎讀取板面失敗：{e}"),
        };
        let tree = match mode.as_str() {
            "plan" => {
                let existing_names: std::collections::BTreeSet<String> =
                    board_now.keys().cloned().collect();
                match crate::orderdef::plan_order(&input) {
                    Ok(t) => {
                        for s in &t.stages {
                            if existing_names.contains(&s.name) {
                                return crate::model::Refusal::ExpansionConflict {
                                    stage: s.name.clone(),
                                    reason: "段名已存在，拒絕展開（撞號）".to_string(),
                                }
                                .render();
                            }
                        }
                        t
                    }
                    Err(r) => return r.render(),
                }
            }
            "spawn" => {
                let Some(item_id) = p.item.clone().filter(|s| !s.is_empty()) else {
                    return "spawn 模式須指定 item".to_string();
                };
                let spec = &p.spec;
                let existing: Vec<(crate::orderdef::PlannedStage, crate::transitions::TaskState)> =
                    board_now
                        .values()
                        .map(|t| {
                            (
                                crate::orderdef::PlannedStage {
                                    name: t.id.clone(),
                                    item: None,
                                    system: SystemLine::Plan,
                                    needs: t.needs.clone(),
                                    steps: Vec::new(),
                                    inherited: crate::orderdef::Inherited {
                                        appetite: spec.appetite.clone(),
                                        constraints: spec.constraints.clone(),
                                        guarantees: spec.guarantees.clone(),
                                        level: spec.level,
                                        nodes: spec.nodes.clone(),
                                        out_of_scope: spec.out_of_scope.clone(),
                                        said: spec.said.clone(),
                                    },
                                    importance: t.importance,
                                    urgency: t.urgency,
                                    priority: Some(t.priority),
                                    touches: t.touches.clone(),
                                    kinds: Vec::new(),
                                },
                                t.state,
                            )
                        })
                        .collect();
                match crate::orderdef::spawn_expand(&input, &existing, &item_id) {
                    Ok(t) => t,
                    Err(r) => return r.render(),
                }
            }
            other => return format!("mode 不認識：{other}（只接受 plan/spawn）"),
        };
        for st in &tree.stages {
            let reasons =
                crate::orderdef::weaker(&p.spec, st, &p.spec.param_floor, &p.allowed_touches);
            if !reasons.is_empty() {
                return format!("防弱化拒絕 {}：{}", st.name, reasons.join("；"));
            }
        }
        let ordered = match crate::orderdef::topo_order(&tree.stages) {
            Ok(o) => o,
            Err(r) => return r.render(),
        };
        let mut sent: Vec<String> = Vec::new();
        for st in &ordered {
            let cond_ids: Vec<String> = st
                .steps
                .iter()
                .enumerate()
                .map(|(i, _)| format!("c{}", i + 1))
                .collect();
            let conditions: Vec<crate::orderdef::ConditionDef> = st
                .steps
                .iter()
                .enumerate()
                .map(|(i, run)| crate::orderdef::ConditionDef {
                    id: cond_ids[i].clone(),
                    kind: crate::orderdef::ConditionKind::Example { run: run.clone() },
                })
                .collect();
            let first_cond = cond_ids
                .first()
                .cloned()
                .unwrap_or_else(|| "c1".to_string());
            let deliverable_path = p
                .allowed_touches
                .first()
                .cloned()
                .unwrap_or_else(|| "src/lib.rs".to_string());
            let cmd = Command::Plan(crate::engine::PlanCmd {
                stage: st.name.clone(),
                session: session.clone(),
                pubkey: String::new(),
                sig: String::new(),
                line: if p.spec.line.is_empty() {
                    "feature".to_string()
                } else {
                    p.spec.line.clone()
                },
                run: "true".to_string(),
                outcome: if p.spec.topic.is_empty() {
                    st.name.clone()
                } else {
                    p.spec.topic.clone()
                },
                needs: st.needs.clone(),
                order_title: Some(p.spec.topic.clone()),
                order_line: None,
                conditions,
                deliverables: vec![crate::orderdef::Deliverable {
                    path: deliverable_path,
                    conditions: cond_ids.clone(),
                }],
                change_defs: vec![crate::orderdef::ChangeDef {
                    title: st.name.clone(),
                    conditions: vec![first_cond.clone()],
                }],
                said: p.spec.said.clone(),
                touches: st.touches.clone(),
                matrix: vec![crate::orderdef::MatrixCell {
                    id: "m1".into(),
                    env: "local".into(),
                    scenario: st.name.clone(),
                    expect: "pass".into(),
                    condition: Some(first_cond),
                }],
                waivers: Vec::new(),
                stage_kind: None,
                min_execution: None,
                verify_envs: Vec::new(),
                feedback_refs: Vec::new(),
                touches_undeclared: false,
                priority: st.priority,
                quality_epoch: None,
                importance: st.importance,
                urgency: st.urgency,
                cost: String::new(),
                flaky: false,
                expedite: false,
                freeze: false,
                propositions: Vec::new(),
                orchestra_roles: Vec::new(),
                resource_needs: Vec::new(),
                research_refs: Vec::new(),
                mvp_contract: None,
            });
            let r = self.signed_send(p.project.as_deref(), &oid, cmd, &session);
            if r != "ok" {
                return r;
            }
            sent.push(st.name.clone());
        }
        format!("expanded {oid}: stages={}", sent.join(","))
    }

    #[tool(name = "work_next", description = "列出現在能接的段")]
    fn work_next(&self, Parameters(p): Parameters<NextParams>) -> String {
        let line = p.line.clone().unwrap_or_default();
        if p.all_projects {
            let path = crate::projects::projects_registry_path();
            let registry = match crate::projects::ProjectRegistry::load(&path) {
                Ok(r) => r,
                Err(e) => return e,
            };
            let mut entries = registry.projects.clone();
            entries.sort_by_key(|e| e.name.clone());
            let mut lines: Vec<String> = Vec::new();
            for entry in entries {
                let label = if entry.name.is_empty() {
                    entry.key.clone()
                } else {
                    entry.name.clone()
                };
                match self.resolve_engine(Some(&entry.key)) {
                    Ok((_key, engine)) => match engine.ready_lines(&line) {
                        Ok(readies) => {
                            for ready in readies {
                                lines.push(format!("{label}: {ready}"));
                            }
                        }
                        Err(e) => lines.push(format!("{label}: unavailable ({e})")),
                    },
                    Err(m) => lines.push(format!("{label}: unavailable ({m})")),
                }
            }
            return if lines.is_empty() {
                "（目前沒有能接的段）".to_string()
            } else {
                lines.join("\n")
            };
        }
        if p.project.is_none()
            && let Some(lines) = self.with_snapshot(|core| core.ready_lines(&line))
        {
            return if lines.is_empty() {
                "（目前沒有能接的段）".to_string()
            } else {
                lines.join("\n")
            };
        }
        let engine = match self.resolve_engine(p.project.as_deref()) {
            Ok((_key, e)) => e,
            Err(m) => return m,
        };
        let lines = match engine.ready_lines(&line) {
            Ok(lines) => lines,
            Err(e) => return format!("引擎讀取失敗：{e}"),
        };
        if lines.is_empty() {
            "（目前沒有能接的段）".to_string()
        } else {
            lines.join("\n")
        }
    }

    #[tool(name = "work_offer", description = "派工給某個會話（offer）")]
    fn work_offer(&self, Parameters(p): Parameters<OfferParams>) -> String {
        let intent = match p.intent() {
            Ok(intent) => intent,
            Err(e) => return e,
        };
        self.send_project(
            p.project.as_deref(),
            &p.order,
            Command::Offer(OfferCmd {
                stage: p.stage.clone(),
                session: p.session.clone(),
                intent,
                pubkey: String::new(),
                sig: String::new(),
            }),
        )
    }

    #[tool(
        name = "work_take",
        description = "接下一段並簽發段憑證（可選 workspace：該段工作根的絕對路徑；缺省沿用引擎預設 workspace 根）"
    )]
    fn work_take(&self, Parameters(p): Parameters<OrderStageSession>) -> String {
        let workspace = match p.workspace.as_deref().map(str::trim) {
            Some("") => {
                return "workspace 必須是絕對路徑（不可為空字串）；缺省請省略 workspace"
                    .to_string();
            }
            Some(ws) if !Path::new(ws).is_absolute() => {
                return format!("workspace 必須是絕對路徑：{ws}");
            }
            Some(ws) => Some(ws.to_string()),
            None => None,
        };
        let (attempt, touches) = {
            let engine = match self.resolve_engine(p.project.as_deref()) {
                Ok((_key, e)) => e,
                Err(m) => return m,
            };
            let board = match engine.board(&p.order) {
                Ok(b) => b,
                Err(e) => return format!("引擎讀取失敗：{e}"),
            };
            match board.get(&p.stage) {
                Some(t) => (t.attempt, t.touches.clone()),
                None => {
                    return Refusal::StageMissing {
                        stage: p.stage.clone(),
                    }
                    .render();
                }
            }
        };
        let r = self.signed_send(
            p.project.as_deref(),
            &p.order,
            Command::Take(TakeCmd {
                role: p.role.clone(),
                stage: p.stage.clone(),
                session: p.session.clone(),
                attempt,
                pubkey: String::new(),
                sig: String::new(),
                workspace: workspace.clone(),
            }),
            &p.session,
        );
        if r == "ok" {
            let meta = serde_json::json!({
                "order": p.order,
                "stage": p.stage,
                "attempt": attempt,
                "owner": p.session,
                "touches": touches,
            });
            format!("taken attempt={attempt} meta={meta}")
        } else {
            r
        }
    }

    #[tool(name = "work_done", description = "交件（照任務驗收，通過才收）")]
    fn work_done(&self, Parameters(p): Parameters<OrderStage>) -> String {
        let (engine_key, engine) = match self.resolve_engine(p.project.as_deref()) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let owner = match engine.board(&p.order) {
            Ok(board) => board.get(&p.stage).map(|t| t.owner.clone()),
            Err(e) => return format!("引擎讀取失敗：{e}"),
        };
        if let Some(owner) = owner.filter(|o| !o.is_empty()) {
            let seed = match self.session_seed_for(&engine_key, &engine, &owner) {
                Ok(seed) => seed,
                Err(e) => return e,
            };
            if let Err(e) = Self::register_signer_on(&engine, &owner, seed) {
                return e;
            }
        }
        match engine.done_stage(&p.order, &p.stage) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "work_priority_boost",
        description = "合法插隊：把 ready 段優先級升至 P0/P1（須已分類 said＋理由，唯一合法升級路徑）"
    )]
    fn work_priority_boost(&self, Parameters(p): Parameters<PriorityBoostParams>) -> String {
        let to_class = match p.to_class.trim().to_uppercase().as_str() {
            "P0" => crate::orderdef::PriorityClass::P0,
            "P1" => crate::orderdef::PriorityClass::P1,
            "P2" => crate::orderdef::PriorityClass::P2,
            other => return format!("優先級類別不認識：{other}（只接受 P0/P1/P2）"),
        };
        self.send_project(
            p.project.as_deref(),
            &p.order,
            Command::PriorityBoost(crate::engine::PriorityBoostCmd {
                stage: p.stage,
                to_class,
                said: p.said,
                reason: p.reason,
                expiry_seq: p.expiry_seq,
                session: "mcp-plan".to_string(),
                pubkey: String::new(),
            }),
        )
    }

    #[tool(name = "work_release", description = "把手上的段退回待做（要理由）")]
    fn work_release(&self, Parameters(p): Parameters<ReleaseParams>) -> String {
        let (engine_key, engine) = match self.resolve_engine(p.project.as_deref()) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let seed = match self.session_seed_for(&engine_key, &engine, &p.session) {
            Ok(seed) => seed,
            Err(e) => return e,
        };
        if let Err(e) = Self::register_signer_on(&engine, &p.session, seed) {
            return e;
        }
        match engine.release_stage(&p.order, &p.stage, &p.session, &p.reason) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "work_retract",
        description = "收回一段未結案的段定義（fold 守衛：狀態與依賴檢查），收回後可重新 plan"
    )]
    fn work_retract(&self, Parameters(p): Parameters<OrderStage>) -> String {
        self.send(
            &p.order,
            Command::Retract(RetractCmd {
                stage: p.stage.clone(),
            }),
        )
    }

    #[tool(
        name = "work_accept",
        description = "驗收已交件的段（不能是做這段的會話；密封段可附 sealed 揭露六欄位）"
    )]
    fn work_accept(&self, Parameters(p): Parameters<AcceptParams>) -> String {
        let sealed = match (
            &p.sealed_id,
            &p.sealed_run,
            &p.sealed_metric,
            p.sealed_bound,
            &p.sealed_direction,
            &p.sealed_salt,
        ) {
            (Some(id), Some(run), Some(metric), Some(bound), Some(direction), Some(salt)) => {
                let direction = match direction.as_str() {
                    "lower_better" => Direction::LowerBetter,
                    "higher_better" => Direction::HigherBetter,
                    _ => return "密封揭露方向不符：lower_better 或 higher_better".to_string(),
                };
                vec![SealedReveal {
                    id: id.clone(),
                    run: run.clone(),
                    metric: metric.clone(),
                    bound,
                    direction,
                    salt: salt.clone(),
                }]
            }
            (None, None, None, None, None, None) => Vec::new(),
            _ => return "密封揭露欄位不完整：六個欄位要嘛全給，要嘛都不給".to_string(),
        };
        self.signed_send(
            p.project.as_deref(),
            &p.order,
            Command::Accept(AcceptCmd {
                stage: p.stage.clone(),
                session: p.session.clone(),
                pubkey: String::new(),
                sig: String::new(),
                sealed,
            }),
            &p.session,
        )
    }

    #[tool(
        name = "work_seal",
        description = "登記密封條件承諾（只送雜湊，不送明文）"
    )]
    fn work_seal(&self, Parameters(p): Parameters<SealParams>) -> String {
        self.signed_send(
            p.project.as_deref(),
            &p.order,
            Command::SealCommit(SealCommitCmd {
                stage: p.stage.clone(),
                id: p.id.clone(),
                commitment: p.commitment.clone(),
                session: p.session.clone(),
                pubkey: String::new(),
                sig: String::new(),
            }),
            &p.session,
        )
    }

    #[tool(
        name = "work_archive",
        description = "歸檔已合併的段（驗收者身分會被檢查不是實作者）"
    )]
    fn work_archive(&self, Parameters(p): Parameters<OrderStageSession>) -> String {
        let (engine_key, engine) = match self.resolve_engine(p.project.as_deref()) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let seed = match self.session_seed_for(&engine_key, &engine, &p.session) {
            Ok(seed) => seed,
            Err(e) => return e,
        };
        if let Err(e) = Self::register_signer_on(&engine, &p.session, seed) {
            return e;
        }
        match engine.settle_as(&p.order, &p.stage, &p.session) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "work_settle",
        description = "一次走完交件→驗收→歸檔（適用 Taken 或 HandedIn 段；驗收者不能是實作者）"
    )]
    fn work_settle(&self, Parameters(p): Parameters<OrderStageSession>) -> String {
        let (engine_key, engine) = match self.resolve_engine(p.project.as_deref()) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let (owner, state, has_changes) = match engine.board(&p.order) {
            Ok(board) => match board.get(&p.stage) {
                Some(t) => (t.owner.clone(), t.state, !t.changes.is_empty()),
                None => {
                    return Refusal::StageMissing {
                        stage: p.stage.clone(),
                    }
                    .render();
                }
            },
            Err(e) => return format!("引擎讀取失敗：{e}"),
        };
        if !owner.is_empty() {
            let seed = match self.session_seed_for(&engine_key, &engine, &owner) {
                Ok(seed) => seed,
                Err(e) => return e,
            };
            if let Err(e) = Self::register_signer_on(&engine, &owner, seed) {
                return e;
            }
        }
        let seed = match self.session_seed_for(&engine_key, &engine, &p.session) {
            Ok(seed) => seed,
            Err(e) => return e,
        };
        if let Err(e) = Self::register_signer_on(&engine, &p.session, seed) {
            return e;
        }
        match state {
            crate::transitions::TaskState::Taken => {
                let done = if has_changes {
                    engine.done_stage(&p.order, &p.stage)
                } else {
                    engine.prove_and_done(&p.order, &p.stage)
                };
                match done {
                    Ok(None) => {}
                    Ok(Some(reason)) => return reason,
                    Err(e) => return e.to_string(),
                }
            }
            crate::transitions::TaskState::HandedIn => {}
            other => {
                return format!(
                    "段 {} 目前是 {}，work_settle 只接受 taken 或 handed_in",
                    p.stage,
                    other.as_str()
                );
            }
        }
        match engine.settle_as(&p.order, &p.stage, &p.session) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "work_doctor",
        description = "驗證一個專案設定是否就位（doctor）"
    )]
    fn work_doctor(&self, Parameters(p): Parameters<RootParams>) -> String {
        doctor_report(&p.root)
    }

    #[tool(
        name = "work_checkpoint",
        description = "立即寫檢查點，讓閘門與 doctor 讀到含 journal 尾端的最新狀態"
    )]
    fn work_checkpoint(&self, _p: Parameters<EmptyParams>) -> String {
        let engine = match self.eng() {
            Ok(e) => e,
            Err(m) => return m,
        };
        match engine.checkpoint() {
            Ok(()) => "ok".to_string(),
            Err(e) => e.to_string(),
        }
    }

    fn ensure_vcs(base: &std::path::Path) -> Result<String, String> {
        if base.join(".jj").is_dir() {
            return Ok("vcs=skipped-existing-jj".to_string());
        }
        let has_git = base.join(".git").exists();
        let args: Vec<&str> = if has_git {
            vec!["git", "init", "--colocate"]
        } else {
            vec!["git", "init"]
        };
        let out = std::process::Command::new("jj")
            .args(&args)
            .current_dir(base)
            .output()
            .map_err(|e| format!("找不到 jj（{e}），無法啟用版本控制"))?;
        if !out.status.success() {
            return Err(format!(
                "jj {} 失敗：{}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let probe = std::process::Command::new("jj")
            .args(["log", "--no-graph", "-r", "::@", "-T", "1"])
            .current_dir(base)
            .output()
            .map_err(|e| format!("jj log 驗證失敗（{e}）"))?;
        if !probe.status.success() {
            return Err(format!(
                "jj log 無法讀取歷史：{}",
                String::from_utf8_lossy(&probe.stderr).trim()
            ));
        }
        Ok(if has_git {
            "vcs=jj-colocated".to_string()
        } else {
            "vcs=jj-init".to_string()
        })
    }

    #[tool(
        name = "work_init",
        description = "在指定根目錄產生專案設定與原話庫（init；確保 jj 版本控制：無倉則 jj git init，既有 git 倉 colocate）"
    )]
    fn work_init(&self, Parameters(p): Parameters<InitParams>) -> String {
        let base = std::path::Path::new(&p.root);
        let cfg_dir = base.join(".work-system");
        let eng_dir = base.join(".work-system-rust");
        if let Err(e) =
            std::fs::create_dir_all(&cfg_dir).and_then(|_| std::fs::create_dir_all(&eng_dir))
        {
            return format!("init 失敗：{e}");
        }
        let mut body = format!(
            "name = \"{}\"\nlines = [{}]\n",
            p.name,
            p.lines
                .iter()
                .map(|l| format!("\"{l}\""))
                .collect::<Vec<_>>()
                .join(", ")
        );
        if let Some(micro_order) = &p.micro_order {
            body.push_str(&format!("micro_order = \"{micro_order}\"\n"));
        }
        match std::fs::write(cfg_dir.join("config.toml"), body) {
            Ok(()) => match Self::ensure_vcs(base) {
                Ok(vcs_note) => {
                    let root_canon =
                        std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
                    let eng_canon =
                        std::fs::canonicalize(&eng_dir).unwrap_or_else(|_| eng_dir.clone());
                    match crate::projects::register_project(&p.name, &root_canon, &eng_canon) {
                        Ok(entry) => {
                            format!("initialized {} project={} {vcs_note}", p.root, entry.key)
                        }
                        Err(e) => format!("initialized {} （專案登記失敗：{e}）{vcs_note}", p.root),
                    }
                }
                Err(e) => format!("init 失敗：{e}"),
            },
            Err(e) => format!("init 失敗：{e}"),
        }
    }

    #[tool(
        name = "micro_create",
        description = "開一顆微任務（建檔、排進派工、接單）"
    )]
    fn micro_create(&self, Parameters(p): Parameters<MicroCreateParams>) -> String {
        let session = p.session.clone().unwrap_or_else(|| "micro".to_string());
        let outcome = if p.touches.is_empty() {
            p.title.clone()
        } else {
            format!("{} touches={}", p.title, p.touches.join(","))
        };
        let planned = self.signed_send(
            None,
            "micro",
            Command::Plan(PlanCmd {
                stage: p.slug.clone(),
                session: session.clone(),
                line: "micro".into(),
                run: p.check.clone(),
                outcome,
                ..Default::default()
            }),
            &session,
        );
        if planned != "ok" {
            return planned;
        }
        let offered = self.send(
            "micro",
            Command::Offer(OfferCmd {
                stage: p.slug.clone(),
                session: session.clone(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        );
        if offered != "ok" {
            return offered;
        }
        let taken = self.work_take(Parameters(OrderStageSession {
            order: "micro".into(),
            stage: p.slug.clone(),
            session,
            project: None,
            role: String::new(),
            workspace: None,
        }));
        if taken.starts_with("taken") {
            format!("micro {} taken ({})", p.slug, p.said)
        } else {
            taken
        }
    }

    #[tool(
        name = "work_prove",
        description = "在背景執行該段的檢查，通過後自動交件（不等待）"
    )]
    fn work_prove(&self, Parameters(p): Parameters<OrderStage>) -> String {
        let (engine_key, engine) = match self.resolve_engine(p.project.as_deref()) {
            Ok(pair) => pair,
            Err(m) => return m,
        };
        let owner = match engine.board(&p.order) {
            Ok(board) => board.get(&p.stage).map(|t| t.owner.clone()),
            Err(e) => return format!("引擎讀取失敗：{e}"),
        };
        if let Some(owner) = owner.filter(|o| !o.is_empty()) {
            let seed = match self.session_seed_for(&engine_key, &engine, &owner) {
                Ok(seed) => seed,
                Err(e) => return e,
            };
            if let Err(e) = Self::register_signer_on(&engine, &owner, seed) {
                return e;
            }
        }
        match engine.prove_step(&p.order, &p.stage) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(
        name = "micro_done",
        description = "完成一顆微任務（跑指定檢查，通過才驗收入庫）"
    )]
    fn micro_done(&self, Parameters(p): Parameters<MicroDoneParams>) -> String {
        let engine = match self.eng() {
            Ok(e) => e,
            Err(m) => return m,
        };
        match engine.prove_and_done("micro", &p.slug) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e.to_string(),
        }
    }

    #[tool(name = "micro_list", description = "列出進行中的微任務")]
    fn micro_list(&self, _p: Parameters<EmptyParams>) -> String {
        let engine = match self.eng() {
            Ok(e) => e,
            Err(m) => return m,
        };
        let board = match engine.board("micro") {
            Ok(b) => b,
            Err(e) => return format!("引擎讀取失敗：{e}"),
        };
        let lines: Vec<String> = board
            .values()
            .filter(|t| t.state.as_str() != "archived" && t.state.as_str() != "done")
            .map(|t| format!("{} {} run={}", t.id, t.state.as_str(), t.run))
            .collect();
        if lines.is_empty() {
            "（沒有進行中的微任務）".to_string()
        } else {
            lines.join("\n")
        }
    }

    #[tool(name = "observe", description = "查引擎現況（序號與板面計數）")]
    fn observe(&self, Parameters(p): Parameters<ObserveParams>) -> String {
        let (stats, board_opt) = if self.snapshot.is_some() {
            match self.with_snapshot(|core| (core.stats(), p.order.as_ref().map(|o| core.board(o))))
            {
                Some(pair) => pair,
                None => {
                    return self
                        .startup_error
                        .clone()
                        .unwrap_or_else(|| "板面未開啟".to_string());
                }
            }
        } else {
            let engine = match self.eng() {
                Ok(e) => e,
                Err(m) => return m,
            };
            let stats = match engine.stats() {
                Ok(s) => s,
                Err(e) => return format!("引擎讀取失敗：{e}"),
            };
            let board_opt = match p.order.as_ref().map(|o| engine.board(o)) {
                Some(Ok(b)) => Some(b),
                Some(Err(e)) => return format!("引擎讀取失敗：{e}"),
                None => None,
            };
            (stats, board_opt)
        };
        let (seq, orders, stages, prove_error) = stats;
        let mut text = format!("seq={seq} orders={orders} stages={stages}");
        if !prove_error.is_empty() {
            text.push_str(&format!("\nprove_error={prove_error}"));
        }
        if let Some(board) = &board_opt {
            let all: Vec<String> = board
                .values()
                .map(|t| {
                    format!(
                        "{} {} kind-filter={}",
                        t.id,
                        t.state.as_str(),
                        p.kind.clone().unwrap_or_default()
                    )
                })
                .collect();
            let skip = p
                .tail
                .map(|n| all.len().saturating_sub(n as usize))
                .unwrap_or(0);
            for line in all.into_iter().skip(skip) {
                text.push_str(&format!("\n{line}"));
            }
        }
        text
    }
}

#[tool_handler]
impl rmcp::ServerHandler for WorkServer {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        rmcp::model::ServerConfig::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .build(),
        )
        .with_server_info(rmcp::model::Implementation::new(
            "work-system-rust",
            binary_version(),
        ))
    }
}

fn board_cache_key(board_dir: &str) -> String {
    std::path::Path::new(board_dir)
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| board_dir.to_string())
}

fn project_root_for_board(board_dir: &Path) -> PathBuf {
    if board_dir
        .file_name()
        .map(|n| n == ".work-system-rust")
        .unwrap_or(false)
    {
        board_dir
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| board_dir.to_path_buf())
    } else {
        board_dir
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| board_dir.to_path_buf())
    }
}

/// 啟動綁定登記：僅當顯式設定 WS_PROJECTS_FILE 或註冊表檔已存在時 upsert
/// （避免既有測試/部署在未 opt-in 時改寫機器註冊表）。
fn maybe_register_startup(board_dir: &str) {
    let path = crate::projects::projects_registry_path();
    if std::env::var("WS_PROJECTS_FILE").is_err() && !path.exists() {
        return;
    }
    let board = std::path::Path::new(board_dir);
    let root = project_root_for_board(board);
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let _ = crate::projects::register_project(&name, &root, board);
}

fn open_board_with_snapshot(
    dir: &str,
) -> (
    Option<std::sync::Arc<EngineHandle>>,
    Option<String>,
    Option<SnapshotCore>,
) {
    let mut last_err = String::new();
    for attempt in 0..3 {
        match EngineHandle::open(std::path::Path::new(dir), 1000) {
            Ok(e) => return (Some(std::sync::Arc::new(e)), None, None),
            Err(err) => {
                last_err = err.to_string();
                if last_err.contains("locked") {
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        continue;
                    }
                    match crate::engine::Engine::open_readonly(std::path::Path::new(dir)) {
                        Ok(core) => {
                            eprintln!(
                                "work-system: 板面寫鎖由另一伺服器持有，degraded 讀快照模式（寫入拒絕）：{dir}"
                            );
                            let key = snapshot_key(std::path::Path::new(dir));
                            return (
                                None,
                                Some(LOCKED_BOARD_MSG.to_string()),
                                Some(SnapshotCore {
                                    engine: core,
                                    dir: PathBuf::from(dir),
                                    key,
                                }),
                            );
                        }
                        Err(e2) => {
                            return (
                                None,
                                Some(format!(
                                    "板面啟動失敗：{last_err}（快照開啟亦失敗：{e2}）。work_init/work_doctor 仍可用，其餘工具待板面修復後重啟"
                                )),
                                None,
                            );
                        }
                    }
                }
                break;
            }
        }
    }
    eprintln!(
        "work-system: 板面啟動失敗，degraded 模式繼續服務（work_init/work_doctor 可用）：{last_err}"
    );
    (
        None,
        Some(format!(
            "板面啟動失敗：{last_err}。work_init/work_doctor 仍可用，其餘工具待板面修復後重啟"
        )),
        None,
    )
}

pub async fn serve_stdio() -> Result<(), String> {
    use rmcp::ServiceExt;
    let (engine, startup_error, bound_dir, snapshot): (
        Option<std::sync::Arc<EngineHandle>>,
        Option<String>,
        Option<String>,
        Option<SnapshotCore>,
    ) = match std::env::var("WS_ENGINE_DIR") {
        Ok(dir) => {
            let (engine, startup_error, snapshot) = open_board_with_snapshot(&dir);
            let bound = if engine.is_some() || snapshot.is_some() {
                Some(dir.clone())
            } else {
                None
            };
            (engine, startup_error, bound, snapshot)
        }
        Err(_) => {
            let cwd = std::env::current_dir().unwrap_or_default();
            let reg_path = crate::projects::projects_registry_path();
            match crate::projects::ProjectRegistry::load(&reg_path) {
                Ok(registry) => match registry.lookup_cwd(&cwd) {
                    Some(entry) => {
                        let (engine, startup_error, snapshot) =
                            open_board_with_snapshot(&entry.board_dir);
                        let bound = if engine.is_some() || snapshot.is_some() {
                            Some(entry.board_dir.clone())
                        } else {
                            None
                        };
                        (engine, startup_error, bound, snapshot)
                    }
                    None => (
                        None,
                        Some(format!(
                            "cwd {} 未登記於 projects.json，板面未綁定：先 work_init 登記、呼叫時帶 project 參數，或設定 WS_ENGINE_DIR",
                            cwd.display()
                        )),
                        None,
                        None,
                    ),
                },
                Err(e) => (
                    None,
                    Some(format!("projects.json 載入失敗：{e}")),
                    None,
                    None,
                ),
            }
        }
    };
    if let Some(dir) = &bound_dir {
        maybe_register_startup(dir);
    }
    let mut engines: HashMap<String, std::sync::Arc<EngineHandle>> = HashMap::new();
    if let (Some(e), Some(d)) = (&engine, &bound_dir) {
        engines.insert(board_cache_key(d), e.clone());
    }
    let live_handle = engine.clone();
    let server = WorkServer {
        engine,
        engines: Mutex::new(engines),
        startup_error,
        keys: Mutex::new(HashMap::new()),
        snapshot: snapshot.map(Mutex::new),
    };
    if let BinaryFreshness::Behind { count, .. } =
        binary_freshness(&std::env::current_dir().unwrap_or_default())
    {
        eprintln!(
            "work-system: binary 落後 {count} 提交（doctor 可看完整比對），建議重建 binary 後重啟"
        );
    }
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| e.to_string())?;
    service.waiting().await.map_err(|e| e.to_string())?;
    if let Some(handle) = &live_handle {
        let _ = handle.checkpoint();
    }
    Ok(())
}

pub fn doctor_report_pub(root: &str) -> String {
    doctor_report(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freshness_three_states() {
        let embedded = "abc1234500000000000000000000000000000000";
        let head = "abc1234500000000000000000000000000000000";
        assert_eq!(
            freshness_from(embedded, Some(head), Some(0)),
            BinaryFreshness::Current
        );
        assert_eq!(
            freshness_from(
                embedded,
                Some("def6789000000000000000000000000000000000"),
                Some(3)
            ),
            BinaryFreshness::Behind {
                count: 3,
                embedded: embedded.to_string(),
                head: "def6789000000000000000000000000000000000".to_string()
            }
        );
        assert!(matches!(
            freshness_from(
                embedded,
                Some("def6789000000000000000000000000000000000"),
                None
            ),
            BinaryFreshness::Unknown(_)
        ));
        assert!(matches!(
            freshness_from("", Some(head), Some(0)),
            BinaryFreshness::Unknown(_)
        ));
        assert!(matches!(
            freshness_from(embedded, None, None),
            BinaryFreshness::Unknown(_)
        ));
        assert_eq!(
            freshness_from("abc12345", Some(head), None),
            BinaryFreshness::Current,
            "short embedded prefix matches"
        );
        assert!(
            binary_version().contains('+'),
            "version carries git sha: {}",
            binary_version()
        );
    }
}

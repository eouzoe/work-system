//! MVP strict contract layer (order 263, T2/T3).
//!
//! The seed mirror (`super::check`, `super::runner`, `super::verdict`)
//! is retained verbatim for the 262 conformance vectors. This module
//! adds the strict mount gate used by the engine:
//! - closed `MvpContract` schema with resolvable `SourceRef`s,
//! - placeholder/manual-only acceptance rejection,
//! - duplicate/unknown/cycle rejection with structured codes,
//! - an evidence bundle + verdict over string acceptance ids,
//! - work-order/v0 strict validation for order 263 itself,
//! - baseline/ratchet and dogfood record types.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub use crate::orderdef::OrderSpec;

use super::verdict::sha256_hex;

pub const MVP_EVIDENCE_SCHEMA: &str = "intent-contract/evidence-v0";

pub fn contract_digest(c: &MvpContract) -> String {
    let body = serde_json::to_string(c).unwrap_or_default();
    sha256_hex(body.as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceKind {
    Said,
    Cid,
    Path,
    Url,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    pub kind: SourceKind,
    #[serde(rename = "ref")]
    pub reference: String,
}

impl SourceRef {
    pub fn said(reference: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::Said,
            reference: reference.into(),
        }
    }
    pub fn path(reference: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::Path,
            reference: reference.into(),
        }
    }
    pub fn cid(reference: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::Cid,
            reference: reference.into(),
        }
    }
    pub fn url(reference: impl Into<String>) -> Self {
        Self {
            kind: SourceKind::Url,
            reference: reference.into(),
        }
    }
    pub fn render(&self) -> String {
        let kind = match self.kind {
            SourceKind::Said => "said",
            SourceKind::Cid => "cid",
            SourceKind::Path => "path",
            SourceKind::Url => "url",
        };
        format!("{kind}:{}", self.reference)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MvpAcKind {
    Command { run: String },
    Manual { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpAcceptance {
    pub id: String,
    pub kind: MvpAcKind,
    #[serde(default)]
    pub desc: String,
}

impl MvpAcceptance {
    pub fn command(id: impl Into<String>, run: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: MvpAcKind::Command { run: run.into() },
            desc: String::new(),
        }
    }
    pub fn run_str(&self) -> Option<&str> {
        match &self.kind {
            MvpAcKind::Command { run } => Some(run),
            MvpAcKind::Manual { .. } => None,
        }
    }
    pub fn is_command(&self) -> bool {
        matches!(self.kind, MvpAcKind::Command { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpRequirement {
    pub id: String,
    pub statement: String,
    #[serde(rename = "sourceRefs", default)]
    pub source_refs: Vec<SourceRef>,
    #[serde(rename = "acceptanceIds", default)]
    pub acceptance_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpTask {
    pub id: String,
    #[serde(rename = "requirementIds", default)]
    pub requirement_ids: Vec<String>,
    #[serde(rename = "acceptanceIds", default)]
    pub acceptance_ids: Vec<String>,
    #[serde(default)]
    pub deps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpContract {
    #[serde(default)]
    pub sources: Vec<SourceRef>,
    #[serde(rename = "intentStatement", default)]
    pub intent_statement: String,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub ambiguities: Vec<String>,
    #[serde(default)]
    pub requirements: Vec<MvpRequirement>,
    #[serde(default)]
    pub acceptances: Vec<MvpAcceptance>,
    #[serde(default)]
    pub tasks: Vec<MvpTask>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RejectionCode {
    SourceMissing,
    SourceUnresolved,
    IntentUnconfirmed,
    Ambiguous,
    PlaceholderAcceptance,
    ManualOnly,
    DuplicateId,
    UnknownRef,
    Cycle,
    EmptyRequirements,
    EmptyTasks,
    EmptyAcceptances,
    RequirementWithoutExecutable,
    TaskWithoutRequirement,
}

impl RejectionCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SourceMissing => "SOURCE_MISSING",
            Self::SourceUnresolved => "SOURCE_UNRESOLVED",
            Self::IntentUnconfirmed => "INTENT_UNCONFIRMED",
            Self::Ambiguous => "AMBIGUOUS",
            Self::PlaceholderAcceptance => "PLACEHOLDER_ACCEPTANCE",
            Self::ManualOnly => "MANUAL_ONLY",
            Self::DuplicateId => "DUPLICATE_ID",
            Self::UnknownRef => "UNKNOWN_REF",
            Self::Cycle => "CYCLE",
            Self::EmptyRequirements => "EMPTY_REQUIREMENTS",
            Self::EmptyTasks => "EMPTY_TASKS",
            Self::EmptyAcceptances => "EMPTY_ACCEPTANCES",
            Self::RequirementWithoutExecutable => "REQUIREMENT_WITHOUT_EXECUTABLE",
            Self::TaskWithoutRequirement => "TASK_WITHOUT_REQUIREMENT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpRejection {
    pub code: RejectionCode,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl MvpRejection {
    fn new(code: RejectionCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            id: None,
        }
    }
    fn with_id(code: RejectionCode, id: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            id: Some(id.into()),
        }
    }
    pub fn code_str(&self) -> &'static str {
        self.code.as_str()
    }
    pub fn render(&self) -> String {
        match &self.id {
            Some(id) => format!("{} {id}: {}", self.code.as_str(), self.detail),
            None => format!("{}: {}", self.code.as_str(), self.detail),
        }
    }
}

/// Placeholder command: exits 0 (or is empty) without observing the
/// system under test. Mirrors the Lean equality class and extends it
/// to the documented `test -s`/existence and pure-`echo` classes.
pub fn is_placeholder_run(run: &str) -> bool {
    let t = run.trim();
    if t.is_empty() || t == "true" || t == ":" || t == "exit 0" {
        return true;
    }
    let first = t.split_whitespace().next().unwrap_or("");
    if first == "test" {
        // `test -s/-f/-e/-d <path...>` alone is an existence check.
        return t
            .split_whitespace()
            .any(|w| ["-s", "-f", "-e", "-d"].contains(&w))
            && !t.contains(';')
            && !t.contains("&&");
    }
    if first == "echo"
        && !t.contains(';')
        && !t.contains('|')
        && !t.contains('&')
        && !t.contains('>')
    {
        return true;
    }
    false
}

pub fn is_executable_run(run: &str) -> bool {
    !run.trim().is_empty() && !is_placeholder_run(run)
}

/// Default resolver: said/cid must be in the known set, path must
/// exist (absolute, or relative to `base`), url must be http(s).
pub fn default_resolver<'a>(
    known_said_or_cid: &'a BTreeSet<String>,
    base: &'a Path,
) -> impl Fn(&SourceRef) -> bool + 'a {
    move |src: &SourceRef| resolve_source(src, known_said_or_cid, base)
}

pub fn resolve_source(src: &SourceRef, known: &BTreeSet<String>, base: &Path) -> bool {
    if src.reference.trim().is_empty() {
        return false;
    }
    match src.kind {
        SourceKind::Said | SourceKind::Cid => known.contains(&src.reference),
        SourceKind::Path => {
            let p = Path::new(&src.reference);
            p.is_absolute() && p.exists() || base.join(p).exists()
        }
        SourceKind::Url => {
            src.reference.starts_with("https://") || src.reference.starts_with("http://")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedMvpContract {
    pub contract: MvpContract,
    pub digest: String,
}

fn dup_ids(ids: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut dups = Vec::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            dups.push(id.clone());
        }
    }
    dups
}

fn reaches(tasks: &[MvpTask], fuel: usize, target: &str, curr: &str) -> bool {
    if fuel == 0 {
        return false;
    }
    match tasks.iter().find(|t| t.id == curr) {
        None => false,
        Some(t) => t
            .deps
            .iter()
            .any(|d| d == target || reaches(tasks, fuel - 1, target, d)),
    }
}

/// Strict MVP check. Fail-closed: every entry not in the known
/// source set, any placeholder/manual-only acceptance referenced by
/// a requirement, duplicate ids, unknown refs, or cycles reject.
pub fn check_mvp(
    c: &MvpContract,
    resolve: &dyn Fn(&SourceRef) -> bool,
) -> Result<CheckedMvpContract, Vec<MvpRejection>> {
    let mut errs: Vec<MvpRejection> = Vec::new();
    if c.sources.is_empty() {
        errs.push(MvpRejection::new(
            RejectionCode::SourceMissing,
            "contract sources empty",
        ));
    }
    for src in &c.sources {
        if !resolve(src) {
            errs.push(MvpRejection::with_id(
                RejectionCode::SourceUnresolved,
                src.render(),
                "source does not resolve to a real record (ghost source)",
            ));
        }
    }
    if !c.confirmed {
        errs.push(MvpRejection::new(
            RejectionCode::IntentUnconfirmed,
            "intent is not confirmed",
        ));
    }
    if !c.ambiguities.is_empty() {
        errs.push(MvpRejection::new(
            RejectionCode::Ambiguous,
            format!("unresolved ambiguities: {}", c.ambiguities.join(", ")),
        ));
    }
    if c.requirements.is_empty() {
        errs.push(MvpRejection::new(
            RejectionCode::EmptyRequirements,
            "no requirements",
        ));
    }
    if c.tasks.is_empty() {
        errs.push(MvpRejection::new(RejectionCode::EmptyTasks, "no tasks"));
    }
    if c.acceptances.is_empty() {
        errs.push(MvpRejection::new(
            RejectionCode::EmptyAcceptances,
            "no acceptances",
        ));
    }

    for group in [
        (
            "requirement",
            c.requirements
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>(),
        ),
        (
            "acceptance",
            c.acceptances
                .iter()
                .map(|a| a.id.clone())
                .collect::<Vec<_>>(),
        ),
        (
            "task",
            c.tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        ),
    ] {
        for dup in dup_ids(&group.1) {
            errs.push(MvpRejection::with_id(
                RejectionCode::DuplicateId,
                dup,
                format!("duplicate {} id", group.0),
            ));
        }
        if group.1.iter().any(|id| id.trim().is_empty()) {
            errs.push(MvpRejection::new(
                RejectionCode::DuplicateId,
                format!("empty {} id", group.0),
            ));
        }
    }

    let acc_by_id: BTreeMap<&str, &MvpAcceptance> =
        c.acceptances.iter().map(|a| (a.id.as_str(), a)).collect();
    for acc in &c.acceptances {
        match &acc.kind {
            MvpAcKind::Command { run } => {
                if is_placeholder_run(run) {
                    errs.push(MvpRejection::with_id(
                        RejectionCode::PlaceholderAcceptance,
                        acc.id.clone(),
                        format!("placeholder command acceptance rejects: {run:?}"),
                    ));
                }
            }
            MvpAcKind::Manual { .. } => {}
        }
    }
    let has_executable = c.acceptances.iter().any(|a| match a.run_str() {
        Some(run) => is_executable_run(run),
        None => false,
    });
    if !c.acceptances.is_empty() && !has_executable {
        errs.push(MvpRejection::new(
            RejectionCode::ManualOnly,
            "no executable command acceptance (manual-only cannot pass)",
        ));
    }

    let req_ids: BTreeSet<&str> = c.requirements.iter().map(|r| r.id.as_str()).collect();
    let acc_ids: BTreeSet<&str> = acc_by_id.keys().copied().collect();
    let task_ids: BTreeSet<&str> = c.tasks.iter().map(|t| t.id.as_str()).collect();

    for req in &c.requirements {
        if req.source_refs.is_empty() && c.sources.is_empty() {
            errs.push(MvpRejection::with_id(
                RejectionCode::SourceMissing,
                req.id.clone(),
                "requirement has no sources",
            ));
        }
        for src in &req.source_refs {
            if !resolve(src) {
                errs.push(MvpRejection::with_id(
                    RejectionCode::SourceUnresolved,
                    req.id.clone(),
                    format!("requirement source {} does not resolve", src.render()),
                ));
            }
        }
        for aid in &req.acceptance_ids {
            match acc_by_id.get(aid.as_str()) {
                None => errs.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    req.id.clone(),
                    format!("requirement references unknown acceptance {aid}"),
                )),
                Some(acc) => {
                    let executable = match acc.run_str() {
                        Some(run) => is_executable_run(run),
                        None => false,
                    };
                    if !executable {
                        errs.push(MvpRejection::with_id(
                            RejectionCode::RequirementWithoutExecutable,
                            req.id.clone(),
                            format!("requirement acceptance {aid} is not executable"),
                        ));
                    }
                }
            }
        }
        if req.acceptance_ids.is_empty() {
            errs.push(MvpRejection::with_id(
                RejectionCode::RequirementWithoutExecutable,
                req.id.clone(),
                "requirement has no acceptance",
            ));
        }
    }

    for task in &c.tasks {
        if task.requirement_ids.is_empty() {
            errs.push(MvpRejection::with_id(
                RejectionCode::TaskWithoutRequirement,
                task.id.clone(),
                "task has no requirements",
            ));
        }
        for rid in &task.requirement_ids {
            if !req_ids.contains(rid.as_str()) {
                errs.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    task.id.clone(),
                    format!("task references unknown requirement {rid}"),
                ));
            }
        }
        for aid in &task.acceptance_ids {
            if !acc_ids.contains(aid.as_str()) {
                errs.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    task.id.clone(),
                    format!("task references unknown acceptance {aid}"),
                ));
            }
        }
        for dep in &task.deps {
            if !task_ids.contains(dep.as_str()) {
                errs.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    task.id.clone(),
                    format!("task references unknown dep {dep}"),
                ));
            }
        }
    }

    let fuel = c.tasks.len() + 1;
    for task in &c.tasks {
        if task
            .deps
            .iter()
            .any(|d| reaches(&c.tasks, fuel, &task.id, d))
        {
            errs.push(MvpRejection::with_id(
                RejectionCode::Cycle,
                task.id.clone(),
                "task dependency cycle",
            ));
        }
    }

    if errs.is_empty() {
        Ok(CheckedMvpContract {
            digest: contract_digest(c),
            contract: c.clone(),
        })
    } else {
        Err(errs)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpEvidenceEntry {
    pub aid: String,
    pub run: String,
    pub exit_code: i64,
    pub stdout: String,
    pub stdout_sha256: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MvpEvidenceBundle {
    pub schema: String,
    pub entries: Vec<MvpEvidenceEntry>,
}

impl MvpEvidenceBundle {
    pub fn empty() -> Self {
        Self {
            schema: MVP_EVIDENCE_SCHEMA.to_string(),
            entries: Vec::new(),
        }
    }
    pub fn digest(&self) -> String {
        sha256_hex(serde_json::to_string(self).unwrap_or_default().as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
pub enum MvpVerdict {
    Accept,
    Reject { reasons: Vec<MvpRejection> },
}

impl MvpVerdict {
    pub fn is_accept(&self) -> bool {
        matches!(self, Self::Accept)
    }
    pub fn render_codes(&self) -> Vec<String> {
        match self {
            Self::Accept => Vec::new(),
            Self::Reject { reasons } => reasons.iter().map(|r| r.render()).collect(),
        }
    }
}

/// Required command acceptances: all executable commands (checked
/// contracts have no placeholders, so this is every command acc).
pub fn required_mvp_commands(c: &MvpContract) -> Vec<String> {
    c.acceptances
        .iter()
        .filter(|a| a.run_str().is_some_and(is_executable_run))
        .map(|a| a.id.clone())
        .collect()
}

pub fn verdict_mvp(checked: &CheckedMvpContract, ev: &MvpEvidenceBundle) -> MvpVerdict {
    let c = &checked.contract;
    let mut reasons: Vec<MvpRejection> = Vec::new();
    if ev.schema != MVP_EVIDENCE_SCHEMA {
        reasons.push(MvpRejection::new(
            RejectionCode::UnknownRef,
            format!("evidence schema {} != {MVP_EVIDENCE_SCHEMA}", ev.schema),
        ));
    }
    let required = required_mvp_commands(c);
    if required.is_empty() {
        reasons.push(MvpRejection::new(
            RejectionCode::ManualOnly,
            "no required command acceptance",
        ));
    }
    for e in &ev.entries {
        if !required.contains(&e.aid) {
            reasons.push(MvpRejection::with_id(
                RejectionCode::UnknownRef,
                e.aid.clone(),
                "evidence aid is not a required command acceptance",
            ));
        }
    }
    for aid in &required {
        let matches: Vec<&MvpEvidenceEntry> = ev.entries.iter().filter(|e| &e.aid == aid).collect();
        if matches.is_empty() {
            reasons.push(MvpRejection::with_id(
                RejectionCode::UnknownRef,
                aid.clone(),
                "missing evidence",
            ));
            continue;
        }
        if matches.len() > 1 {
            reasons.push(MvpRejection::with_id(
                RejectionCode::DuplicateId,
                aid.clone(),
                format!("{} evidence entries", matches.len()),
            ));
        }
        let expected = c
            .acceptances
            .iter()
            .find(|a| &a.id == aid)
            .and_then(|a| a.run_str())
            .unwrap_or_default();
        for e in &matches {
            if e.run != expected {
                reasons.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    aid.clone(),
                    "evidence run mismatch",
                ));
            }
            if e.exit_code != 0 {
                reasons.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    aid.clone(),
                    format!("exit_code {}", e.exit_code),
                ));
            }
            if sha256_hex(e.stdout.as_bytes()) != e.stdout_sha256 {
                reasons.push(MvpRejection::with_id(
                    RejectionCode::UnknownRef,
                    aid.clone(),
                    "stdout_sha256 mismatch",
                ));
            }
        }
    }
    if reasons.is_empty() {
        MvpVerdict::Accept
    } else {
        MvpVerdict::Reject { reasons }
    }
}

/// Run a checked MVP contract in `cwd` and collect evidence.
/// Reuses the seed runner on the numeric mirror, then maps aids back.
pub fn run_mvp(
    checked: &CheckedMvpContract,
    cwd: &Path,
) -> Result<MvpEvidenceBundle, crate::contract::runner::RunnerError> {
    run_mvp_with_timeout(checked, cwd, crate::contract::runner::DEFAULT_TIMEOUT)
}

pub fn run_mvp_with_timeout(
    checked: &CheckedMvpContract,
    cwd: &Path,
    timeout: std::time::Duration,
) -> Result<MvpEvidenceBundle, crate::contract::runner::RunnerError> {
    let (raw, _) = to_raw_contract(&checked.contract);
    let bundle = crate::contract::runner::run_contract_with_timeout(&raw, cwd, timeout)?;
    // The seed runner refuses contracts failing the *base* check;
    // a strictly-checked MVP contract also passes base check when
    // sources are non-empty numeric mirrors, so this succeeds.
    let num_to_id: BTreeMap<u64, String> = checked
        .contract
        .acceptances
        .iter()
        .enumerate()
        .map(|(i, a)| ((i + 1) as u64, a.id.clone()))
        .collect();
    Ok(MvpEvidenceBundle {
        schema: MVP_EVIDENCE_SCHEMA.to_string(),
        entries: bundle
            .entries
            .into_iter()
            .map(|e| MvpEvidenceEntry {
                aid: num_to_id
                    .get(&e.aid)
                    .cloned()
                    .unwrap_or_else(|| e.aid.to_string()),
                run: e.run,
                exit_code: e.exit_code,
                stdout: e.stdout,
                stdout_sha256: e.stdout_sha256,
                duration_ms: e.duration_ms,
            })
            .collect(),
    })
}

/// Numeric mirror for the seed runner/verdict (262 conformance path).
/// Returns the raw contract and the aid map (string id -> numeric id).
pub fn to_raw_contract(c: &MvpContract) -> (super::RawContract, BTreeMap<String, u64>) {
    let mut source_ids: BTreeMap<String, u64> = BTreeMap::new();
    let mut next_cid = 1u64;
    let mut cid_of = |src: &SourceRef| {
        let key = src.render();
        *source_ids.entry(key).or_insert_with(|| {
            let v = next_cid;
            next_cid += 1;
            v
        })
    };
    let intent_sources: Vec<u64> = c.sources.iter().map(&mut cid_of).collect();
    let acc_num: BTreeMap<String, u64> = c
        .acceptances
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id.clone(), (i + 1) as u64))
        .collect();
    let req_num: BTreeMap<String, u64> = c
        .requirements
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.clone(), (i + 1) as u64))
        .collect();
    let task_num: BTreeMap<String, u64> = c
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.clone(), (i + 1) as u64))
        .collect();
    let num = |map: &BTreeMap<String, u64>, id: &str| map.get(id).copied().unwrap_or(0);

    let raw = super::RawContract {
        intent: super::Intent {
            iid: 1,
            sources: intent_sources,
            statement: c.intent_statement.clone(),
            ambiguities: c.ambiguities.clone(),
            confirmed: c.confirmed,
        },
        reqs: c
            .requirements
            .iter()
            .map(|r| super::Requirement {
                rid: num(&req_num, &r.id),
                statement: r.statement.clone(),
                sources: {
                    let mut srcs: Vec<u64> = r.source_refs.iter().map(&mut cid_of).collect();
                    if srcs.is_empty() {
                        srcs = c.sources.iter().map(&mut cid_of).collect();
                    }
                    srcs
                },
                acceptance_ids: r.acceptance_ids.iter().map(|a| num(&acc_num, a)).collect(),
            })
            .collect(),
        accs: c
            .acceptances
            .iter()
            .map(|a| super::Acceptance {
                aid: num(&acc_num, &a.id),
                kind: match &a.kind {
                    MvpAcKind::Command { run } => super::AcKind::Command { run: run.clone() },
                    MvpAcKind::Manual { why } => super::AcKind::Manual { why: why.clone() },
                },
                desc: a.desc.clone(),
            })
            .collect(),
        tasks: c
            .tasks
            .iter()
            .map(|t| super::Task {
                tid: num(&task_num, &t.id),
                intent_id: 1,
                requirement_ids: t.requirement_ids.iter().map(|r| num(&req_num, r)).collect(),
                acceptance_ids: t.acceptance_ids.iter().map(|a| num(&acc_num, a)).collect(),
                deps: t.deps.iter().map(|d| num(&task_num, d)).collect(),
            })
            .collect(),
    };
    (raw, acc_num)
}

/// A validated work-order document (strict 263 profile).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValidatedOrder {
    pub id: String,
    pub value: serde_json::Value,
}

/// Top-level keys allowed in the strict 263 work-order profile
/// (the 263 registration keys plus the philosophy core fields).
pub const ORDER_263_ALLOWED_KEYS: &[&str] = &[
    "schema",
    "id",
    "title",
    "status",
    "created_at",
    "audience",
    "supersedes",
    "sources",
    "why",
    "goal",
    "non_goals",
    "constraints",
    "data_inputs",
    "architecture",
    "requirements",
    "guarantees",
    "baselines",
    "real_task_plan",
    "deliverables",
    "tasks",
    "acceptance",
    "execution_plan",
    "tcb",
    "open_questions",
    "next_after_confirmation",
    "known_gaps",
    "lock",
    "confirmed_at",
    "confirmed_by",
    "role",
    "verification_order",
    "verification_note",
    "failure_register",
    "report",
    "evidence",
    "assumptions",
];

/// Strict validation: seed validator + unknown top-level fields +
/// placeholder command acceptance. Diagnostics are structured.
pub fn validate_order_strict(d: &serde_json::Value) -> Vec<crate::contract::order::Diagnostic> {
    let mut errs = crate::contract::order::validate_value(d);
    let diag = |code: &str, message: String| crate::contract::order::Diagnostic {
        code: code.to_string(),
        message,
    };
    if let Some(obj) = d.as_object() {
        for key in obj.keys() {
            if !ORDER_263_ALLOWED_KEYS.contains(&key.as_str()) {
                errs.push(diag(
                    "UNKNOWN_FIELD",
                    format!("unknown top-level field {key}"),
                ));
            }
        }
    }
    if let Some(accs) = d.get("acceptance").and_then(|v| v.as_array()) {
        for a in accs {
            if a.get("kind").and_then(|v| v.as_str()) == Some("command")
                && let Some(run) = a.get("run").and_then(|v| v.as_str())
                && is_placeholder_run(run)
            {
                errs.push(diag(
                    "PLACEHOLDER_ACCEPTANCE",
                    format!(
                        "acceptance {} placeholder run {run:?}",
                        a.get("id").and_then(|v| v.as_str()).unwrap_or("?")
                    ),
                ));
            }
        }
    }
    errs
}

pub fn validate_order_263_strict(
    d: &serde_json::Value,
) -> Result<ValidatedOrder, Vec<crate::contract::order::Diagnostic>> {
    let errs = validate_order_strict(d);
    if errs.is_empty() {
        Ok(ValidatedOrder {
            id: d
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            value: d.clone(),
        })
    } else {
        Err(errs)
    }
}

/// Ratchet baseline (counts only rise, perf budget only falls).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub theorems: u64,
    pub vectors: u64,
    pub negative_tests: u64,
    #[serde(rename = "perfBudgetMs")]
    pub perf_budget_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ratchet {
    pub baseline: Baseline,
}

impl Ratchet {
    pub fn allows(&self, next: &Baseline) -> bool {
        next.theorems >= self.baseline.theorems
            && next.vectors >= self.baseline.vectors
            && next.negative_tests >= self.baseline.negative_tests
            && next.perf_budget_ms <= self.baseline.perf_budget_ms
    }
    pub fn join(&self, other: &Baseline) -> Baseline {
        Baseline {
            theorems: self.baseline.theorems.max(other.theorems),
            vectors: self.baseline.vectors.max(other.vectors),
            negative_tests: self.baseline.negative_tests.max(other.negative_tests),
            perf_budget_ms: self.baseline.perf_budget_ms.min(other.perf_budget_ms),
        }
    }
}

/// One real-task (dogfood) record, JSONL-serializable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DogfoodRecord {
    pub task_id: String,
    pub sources: Vec<SourceRef>,
    pub contract_digest: String,
    pub attempts: u64,
    pub verdicts: Vec<String>,
    #[serde(rename = "rejection_codes", default)]
    pub rejection_codes: Vec<String>,
    #[serde(rename = "acceptance_runs", default)]
    pub acceptance_runs: Vec<MvpEvidenceEntry>,
    pub exit_code: i64,
    pub stdout_sha256: String,
    pub duration_ms: u64,
    pub wall_time_ms: u64,
    pub mcp_call_count: u64,
    #[serde(default)]
    pub friction: Vec<String>,
    pub human_confirmation: String,
}

impl DogfoodRecord {
    pub fn evidence_digest(&self) -> String {
        sha256_hex(
            serde_json::to_string(&self.acceptance_runs)
                .unwrap_or_default()
                .as_bytes(),
        )
    }
}

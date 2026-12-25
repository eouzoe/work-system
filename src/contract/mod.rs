#![forbid(unsafe_code)]
//! Intent -> Task Contract compiler core (Rust mirror of Lean `WorkKernel.IntentContract`).
//!
//! `check` is the fail-closed type checker: it accepts only contracts that
//! satisfy source traceability, no unresolved ambiguity, executable acceptance,
//! unique ids, existing references and acyclic dependencies.
//!
//! Hash identity is abstract (`Cid = u64`); real content addressing lives
//! elsewhere. JSON schema is closed: unknown fields and unknown kinds are
//! rejected at deserialization.

pub mod mvp;
pub mod order;
pub mod runner;
pub mod verdict;

use serde::{Deserialize, Serialize};

pub type Cid = u64;
pub type Id = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AcKind {
    Command { run: String },
    Manual { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acceptance {
    pub aid: Id,
    pub kind: AcKind,
    pub desc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub rid: Id,
    pub statement: String,
    pub sources: Vec<Cid>,
    #[serde(rename = "acceptanceIds")]
    pub acceptance_ids: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub iid: Id,
    pub sources: Vec<Cid>,
    pub statement: String,
    pub ambiguities: Vec<String>,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub tid: Id,
    #[serde(rename = "intentId")]
    pub intent_id: Id,
    #[serde(rename = "requirementIds")]
    pub requirement_ids: Vec<Id>,
    #[serde(rename = "acceptanceIds")]
    pub acceptance_ids: Vec<Id>,
    pub deps: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawContract {
    pub intent: Intent,
    pub reqs: Vec<Requirement>,
    pub accs: Vec<Acceptance>,
    pub tasks: Vec<Task>,
}

fn count_id(x: Id, xs: &[Id]) -> usize {
    xs.iter().filter(|&&y| y == x).count()
}

fn no_dup(xs: &[Id]) -> bool {
    xs.iter().all(|&x| count_id(x, xs) == 1)
}

fn find_acc(accs: &[Acceptance], aid: Id) -> Option<&Acceptance> {
    accs.iter().find(|a| a.aid == aid)
}

fn find_req(reqs: &[Requirement], rid: Id) -> Option<&Requirement> {
    reqs.iter().find(|r| r.rid == rid)
}

fn find_task(tasks: &[Task], tid: Id) -> Option<&Task> {
    tasks.iter().find(|t| t.tid == tid)
}

pub(crate) fn executable(kind: &AcKind) -> bool {
    // A command acceptance whose run is empty/whitespace-only is a
    // vacuous pass (`sh -c ""` exits 0) and must not count as
    // executable -- mirrors Lean `executable` requiring a
    // non-whitespace character.
    match kind {
        AcKind::Command { run } => !run.trim().is_empty(),
        AcKind::Manual { .. } => false,
    }
}

fn acc_executable(accs: &[Acceptance], aid: Id) -> bool {
    match find_acc(accs, aid) {
        Some(a) => executable(&a.kind),
        None => false,
    }
}

fn req_ok(c: &RawContract, r: &Requirement) -> bool {
    !r.sources.is_empty()
        && r.acceptance_ids
            .iter()
            .all(|&aid| find_acc(&c.accs, aid).is_some())
        && r.acceptance_ids
            .iter()
            .any(|&aid| acc_executable(&c.accs, aid))
}

fn task_ok(c: &RawContract, t: &Task) -> bool {
    t.intent_id == c.intent.iid
        && !t.requirement_ids.is_empty()
        && t.requirement_ids
            .iter()
            .all(|&rid| find_req(&c.reqs, rid).is_some())
        && t.acceptance_ids
            .iter()
            .all(|&aid| find_acc(&c.accs, aid).is_some())
        && t.deps.iter().all(|&d| find_task(&c.tasks, d).is_some())
}

fn reaches(tasks: &[Task], fuel: u32, target: Id, curr: Id) -> bool {
    if fuel == 0 {
        return false;
    }
    match find_task(tasks, curr) {
        None => false,
        Some(t) => t
            .deps
            .iter()
            .any(|&d| d == target || reaches(tasks, fuel - 1, target, d)),
    }
}

fn acyclic(tasks: &[Task]) -> bool {
    let fuel = tasks.len() as u32 + 1;
    tasks
        .iter()
        .all(|t| !t.deps.iter().any(|&d| reaches(tasks, fuel, t.tid, d)))
}

/// Fail-closed type checker mirroring Lean `WorkKernel.IntentContract.check`.
pub fn check(c: &RawContract) -> bool {
    c.intent.confirmed
        && c.intent.ambiguities.is_empty()
        && !c.intent.sources.is_empty()
        && !c.reqs.is_empty()
        && !c.tasks.is_empty()
        && no_dup(&c.reqs.iter().map(|r| r.rid).collect::<Vec<_>>())
        && no_dup(&c.accs.iter().map(|a| a.aid).collect::<Vec<_>>())
        && no_dup(&c.tasks.iter().map(|t| t.tid).collect::<Vec<_>>())
        && c.reqs.iter().all(|r| req_ok(c, r))
        && c.tasks.iter().all(|t| task_ok(c, t))
        && acyclic(&c.tasks)
}

/// Helper: parse a raw contract from JSON with closed schema.
pub fn parse_contract(json: &str) -> Result<RawContract, serde_json::Error> {
    serde_json::from_str(json)
}

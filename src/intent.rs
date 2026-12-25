use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub fn is_valid_said(value: &str) -> bool {
    value.len() == 8
        && value
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

pub fn is_valid_node_id(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    value.len() >= 3
        && value.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Idea,
    Requirement,
    Decision,
    Correction,
    Question,
}

impl Kind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::Idea => "idea",
            Kind::Requirement => "requirement",
            Kind::Decision => "decision",
            Kind::Correction => "correction",
            Kind::Question => "question",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "_tag", rename_all = "lowercase")]
pub enum Reference {
    Commit { id: String },
    File { path: String },
    Said { id: String },
    Url { href: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Condition {
    pub id: String,
    pub run: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PriorVerdict {
    Adopted,
    Adapted,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Prior {
    pub source: Reference,
    pub verdict: PriorVerdict,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "_tag", rename_all = "snake_case")]
pub enum Step {
    Answered {
        answer: String,
    },
    Dropped {
        why: String,
    },
    Learned {
        check: String,
        rule: String,
    },
    Ordered {
        order: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        go: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prototype: Option<String>,
    },
    Promoted {
        requirement: String,
    },
    Recorded {
        #[serde(rename = "where")]
        where_ref: Reference,
    },
    Refined {
        statement: String,
    },
    Rejected {
        why: String,
    },
    Researched {
        sources: Vec<Reference>,
    },
    Satisfied {
        evidence: Vec<Reference>,
    },
    Specified {
        conditions: Vec<Condition>,
        prior: Vec<Prior>,
    },
}

impl Step {
    pub fn tag(&self) -> &'static str {
        match self {
            Step::Answered { .. } => "answered",
            Step::Dropped { .. } => "dropped",
            Step::Learned { .. } => "learned",
            Step::Ordered { .. } => "ordered",
            Step::Promoted { .. } => "promoted",
            Step::Recorded { .. } => "recorded",
            Step::Refined { .. } => "refined",
            Step::Rejected { .. } => "rejected",
            Step::Researched { .. } => "researched",
            Step::Satisfied { .. } => "satisfied",
            Step::Specified { .. } => "specified",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "_tag", rename_all = "lowercase")]
pub enum Link {
    Joins { node: String },
    Opens { kind: Kind, node: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "_tag", rename_all = "lowercase")]
pub enum Verdict {
    Links { items: Vec<Link> },
    None { why: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "_tag", rename_all = "lowercase")]
pub enum Event {
    Advanced {
        at: String,
        by: String,
        node: String,
        step: Step,
    },
    Classified {
        at: String,
        by: String,
        reading: String,
        said: String,
        verdict: Verdict,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
    },
    Needs {
        at: String,
        by: String,
        node: String,
        on: String,
    },
    DispositionSet {
        at: String,
        by: String,
        node: String,
        disposition: Disposition,
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Disposition {
    #[default]
    Ordered,
    Parked,
    Archived,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    pub state: String,
    pub needs: Vec<String>,
    pub said: Vec<String>,
    pub changed: String,
    pub history: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<Disposition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_session: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub classified: BTreeMap<String, Vec<String>>,
    pub nodes: BTreeMap<String, Node>,
}

pub const EDGES: [(&str, &str, &str, &str); 15] = [
    ("idea", "open", "researched", "researched"),
    ("idea", "researched", "refined", "refined"),
    ("idea", "refined", "promoted", "promoted"),
    ("idea", "open", "dropped", "dropped"),
    ("idea", "researched", "dropped", "dropped"),
    ("idea", "refined", "dropped", "dropped"),
    ("requirement", "open", "specified", "specified"),
    ("requirement", "specified", "ordered", "ordered"),
    ("requirement", "ordered", "satisfied", "satisfied"),
    ("requirement", "open", "rejected", "rejected"),
    ("requirement", "specified", "rejected", "rejected"),
    ("requirement", "ordered", "rejected", "rejected"),
    ("decision", "open", "recorded", "recorded"),
    ("correction", "open", "learned", "learned"),
    ("question", "open", "answered", "answered"),
];

pub fn next_state(kind: Kind, from: &str, step: &str) -> Option<&'static str> {
    EDGES
        .iter()
        .find(|e| e.0 == kind.as_str() && e.1 == from && e.2 == step)
        .map(|e| e.3)
}

pub fn is_terminal(state: &str) -> bool {
    matches!(
        state,
        "promoted" | "dropped" | "satisfied" | "rejected" | "recorded" | "learned" | "answered"
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    AlreadyClassified {
        said: String,
    },
    NodeExists {
        node: String,
    },
    NoSuchNode {
        node: String,
    },
    NoEdge {
        node: String,
        kind: Kind,
        from: String,
        step: String,
    },
    NoSuchRequirement {
        requirement: String,
    },
    Cycle {
        node: String,
        on: String,
    },
    InvalidId {
        value: String,
    },
    ParkedReasonMissing {
        node: String,
    },
}

impl Refusal {
    pub fn render(&self) -> String {
        match self {
            Refusal::AlreadyClassified { said } => format!("said:{said} 已經分類過了"),
            Refusal::NodeExists { node } => format!("節點 {node} 已經存在"),
            Refusal::NoSuchNode { node } => format!("沒有節點 {node}"),
            Refusal::NoEdge {
                node,
                kind,
                from,
                step,
            } => {
                format!(
                    "節點 {node}（{}）從 {from} 不能用步驟 {step}",
                    kind.as_str()
                )
            }
            Refusal::NoSuchRequirement { requirement } => {
                format!("promoted 指向的 {requirement} 不是存在的 requirement 節點")
            }
            Refusal::Cycle { node, on } => format!("{node} 等 {on} 而 {on} 已等著 {node}，會成圈"),
            Refusal::InvalidId { value } => format!("編號 {value} 格式不對"),
            Refusal::ParkedReasonMissing { node } => format!("節點 {node} 標 parked 必須附理由"),
        }
    }
}

pub fn depends_on(state: &State, from: &str, target: &str, seen: &mut HashSet<String>) -> bool {
    if from == target {
        return true;
    }
    if !seen.insert(from.to_string()) {
        return false;
    }
    match state.nodes.get(from) {
        Some(node) => node
            .needs
            .iter()
            .any(|n| depends_on(state, n, target, seen)),
        None => false,
    }
}

pub fn decide(state: &State, event: &Event) -> Result<(), Refusal> {
    match event {
        Event::Advanced { node, step, .. } => {
            if !is_valid_node_id(node) {
                return Err(Refusal::InvalidId {
                    value: node.clone(),
                });
            }
            let found = state
                .nodes
                .get(node)
                .ok_or_else(|| Refusal::NoSuchNode { node: node.clone() })?;
            if next_state(found.kind, &found.state, step.tag()).is_none() {
                return Err(Refusal::NoEdge {
                    node: node.clone(),
                    kind: found.kind,
                    from: found.state.clone(),
                    step: step.tag().to_string(),
                });
            }
            if let Step::Promoted { requirement } = step
                && state.nodes.get(requirement).map(|n| n.kind) != Some(Kind::Requirement)
            {
                return Err(Refusal::NoSuchRequirement {
                    requirement: requirement.clone(),
                });
            }
            Ok(())
        }
        Event::Needs { node, on, .. } => {
            if !state.nodes.contains_key(node) {
                return Err(Refusal::NoSuchNode { node: node.clone() });
            }
            if !state.nodes.contains_key(on) {
                return Err(Refusal::NoSuchNode { node: on.clone() });
            }
            let mut seen = HashSet::new();
            if depends_on(state, on, node, &mut seen) {
                return Err(Refusal::Cycle {
                    node: node.clone(),
                    on: on.clone(),
                });
            }
            Ok(())
        }
        Event::DispositionSet {
            node,
            disposition,
            reason,
            ..
        } => {
            if !state.nodes.contains_key(node) {
                return Err(Refusal::NoSuchNode { node: node.clone() });
            }
            if *disposition == Disposition::Parked && reason.trim().is_empty() {
                return Err(Refusal::ParkedReasonMissing { node: node.clone() });
            }
            Ok(())
        }
        Event::Classified { said, verdict, .. } => {
            if !is_valid_said(said) {
                return Err(Refusal::InvalidId {
                    value: said.clone(),
                });
            }
            if state.classified.contains_key(said) {
                return Err(Refusal::AlreadyClassified { said: said.clone() });
            }
            if let Verdict::Links { items } = verdict {
                let mut opened: HashSet<&str> = HashSet::new();
                for link in items {
                    match link {
                        Link::Joins { node } => {
                            if !is_valid_node_id(node) {
                                return Err(Refusal::InvalidId {
                                    value: node.clone(),
                                });
                            }
                            if !state.nodes.contains_key(node) && !opened.contains(node.as_str()) {
                                return Err(Refusal::NoSuchNode { node: node.clone() });
                            }
                        }
                        Link::Opens { node, .. } => {
                            if !is_valid_node_id(node) {
                                return Err(Refusal::InvalidId {
                                    value: node.clone(),
                                });
                            }
                            if state.nodes.contains_key(node) || opened.contains(node.as_str()) {
                                return Err(Refusal::NodeExists { node: node.clone() });
                            }
                            opened.insert(node.as_str());
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

pub fn evolve(state: &mut State, event: &Event) {
    match event {
        Event::Advanced { at, node, step, .. } => {
            let to = state
                .nodes
                .get(node)
                .and_then(|n| next_state(n.kind, &n.state.clone(), step.tag()));
            if let (Some(found), Some(to)) = (state.nodes.get_mut(node), to) {
                found.state = to.to_string();
                found.changed = at.clone();
                found.history.push(step.clone());
            }
        }
        Event::Needs { at, node, on, .. } => {
            if let Some(found) = state.nodes.get_mut(node)
                && !found.needs.iter().any(|n| n == on)
            {
                found.needs.push(on.clone());
                found.changed = at.clone();
            }
        }
        Event::DispositionSet {
            at,
            node,
            disposition,
            reason,
            ..
        } => {
            if let Some(found) = state.nodes.get_mut(node) {
                found.disposition = Some(*disposition);
                found.disposition_reason = if reason.trim().is_empty() {
                    None
                } else {
                    Some(reason.clone())
                };
                found.changed = at.clone();
            }
        }
        Event::Classified {
            at,
            said,
            verdict,
            session,
            ..
        } => {
            let mut linked = Vec::new();
            if let Verdict::Links { items } = verdict {
                for link in items {
                    match link {
                        Link::Joins { node } => {
                            linked.push(node.clone());
                            if let Some(found) = state.nodes.get_mut(node) {
                                found.said.push(said.clone());
                                found.changed = at.clone();
                                if session.is_some() {
                                    found.last_session = session.clone();
                                }
                            }
                        }
                        Link::Opens { kind, node } => {
                            linked.push(node.clone());
                            state.nodes.insert(
                                node.clone(),
                                Node {
                                    id: node.clone(),
                                    kind: *kind,
                                    state: "open".into(),
                                    needs: Vec::new(),
                                    said: vec![said.clone()],
                                    changed: at.clone(),
                                    history: Vec::new(),
                                    disposition: None,
                                    disposition_reason: None,
                                    last_session: session.clone(),
                                },
                            );
                        }
                    }
                }
            }
            state.classified.insert(said.clone(), linked);
        }
    }
}

/// 225 §6 unshaped 准入：回第一個不合格 node（不存在／無 ordered 史／ordered 指向他單）。
pub fn unshaped_nodes(state: &State, order: &str, nodes: &[String]) -> Option<String> {
    let prefix = format!("{order}:");
    for node in nodes {
        let Some(found) = state.nodes.get(node) else {
            return Some(node.clone());
        };
        let has = found
            .history
            .iter()
            .any(|s| matches!(s, Step::Ordered { order: o, .. } if o.starts_with(&prefix)));
        if !has {
            return Some(node.clone());
        }
    }
    None
}

/// session 覆蓋計數：(帶 last_session 節點數, 節點總數)，供 doctor/覆蓋率量測（219 §4）。
pub fn session_coverage(state: &State) -> (usize, usize) {
    let with = state
        .nodes
        .values()
        .filter(|n| n.last_session.is_some())
        .count();
    (with, state.nodes.len())
}

pub fn apply(state: &mut State, event: &Event) -> Result<(), Refusal> {
    decide(state, event)?;
    evolve(state, event);
    Ok(())
}

pub fn fold(events: &[Event]) -> Result<State, (usize, Refusal)> {
    let mut state = State::default();
    for (index, event) in events.iter().enumerate() {
        apply(&mut state, event).map_err(|r| (index, r))?;
    }
    Ok(state)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub node: String,
    pub step: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    pub said: Vec<String>,
    pub loose: Vec<Unfinished>,
}

const ARTIFACT_STEPS: &[(Kind, &str, &str)] = &[
    (Kind::Correction, "learned", "變成一個會失敗的檢查"),
    (Kind::Decision, "recorded", "寫進已定紀錄並寫明取代哪一條"),
    (
        Kind::Requirement,
        "ordered",
        "變成任務：先 specified，再 ordered 到工單的段",
    ),
];

fn artifact_done(kind: Kind, state: &str) -> Option<bool> {
    match kind {
        Kind::Correction => Some(state == "learned"),
        Kind::Decision => Some(state == "recorded"),
        Kind::Requirement => Some(matches!(state, "ordered" | "satisfied" | "rejected")),
        _ => None,
    }
}

pub fn missing(state: &State, spoken: &[String]) -> Missing {
    let said: Vec<String> = spoken
        .iter()
        .filter(|s| !state.classified.contains_key(s.as_str()))
        .cloned()
        .collect();
    let heard: HashSet<&str> = spoken.iter().map(|s| s.as_str()).collect();
    let mut loose = Vec::new();
    for node in state.nodes.values() {
        let Some(done) = artifact_done(node.kind, &node.state) else {
            continue;
        };
        let Some(first) = node.said.first() else {
            continue;
        };
        if heard.contains(first.as_str()) && !done {
            let step = ARTIFACT_STEPS
                .iter()
                .find(|a| a.0 == node.kind)
                .map(|a| a.2)
                .unwrap_or("");
            loose.push(Unfinished {
                node: node.id.clone(),
                step: step.to_string(),
            });
        }
    }
    Missing { said, loose }
}

pub fn open_nodes(state: &State) -> Vec<&Node> {
    state
        .nodes
        .values()
        .filter(|n| !is_terminal(&n.state))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Zone {
    Autonomous,
    Explicit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CheckerKind {
    Invariant,
    Property,
    Example,
    Measure,
    Structure,
    Absence,
    Trace,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Guarantee {
    pub checker: CheckerKind,
    #[serde(rename = "checkerRef")]
    pub checker_ref: String,
    pub id: String,
    #[serde(rename = "manualWhy", default, skip_serializing_if = "Option::is_none")]
    pub manual_why: Option<String>,
    pub source: String,
    pub statement: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ambiguity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assumption: Option<String>,
    pub id: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    pub zone: Zone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntentSpec {
    pub ambiguities: Vec<Ambiguity>,
    pub appetite: String,
    pub guarantees: Vec<Guarantee>,
    pub id: String,
    #[serde(rename = "inScope")]
    pub in_scope: Vec<String>,
    #[serde(rename = "outOfScope")]
    pub out_of_scope: Vec<String>,
    pub problem: String,
    pub said: Vec<String>,
    pub version: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateState {
    Blocked,
    Defer,
    Ready,
}

impl GateState {
    pub fn as_str(&self) -> &'static str {
        match self {
            GateState::Blocked => "blocked",
            GateState::Defer => "defer",
            GateState::Ready => "ready",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateResult {
    pub state: GateState,
    pub asks: Vec<String>,
    pub assumptions: Vec<String>,
    pub issues: Vec<String>,
}

const VAGUE_WORDS: [&str; 11] = [
    "適當",
    "盡量",
    "盡可能",
    "正常運作",
    "合理",
    "良好",
    "之類",
    "等等",
    "左右",
    "大概",
    "應該",
];

fn vague_hits(where_: &str, text: &str, out: &mut Vec<String>) {
    if VAGUE_WORDS.iter().any(|w| text.contains(w)) {
        out.push(format!("vague:{where_}"));
    }
}

fn duplicate_ids(ids: &[String], out: &mut Vec<String>) {
    let mut seen: HashSet<&str> = HashSet::new();
    for id in ids {
        if !seen.insert(id.as_str()) {
            out.push(format!("duplicate-id:{id}"));
        }
    }
}

fn is_date_shape(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn settled(a: &Ambiguity) -> bool {
    a.resolution
        .as_deref()
        .map(|r| !r.trim().is_empty())
        .unwrap_or(false)
}

pub fn problems(spec: &IntentSpec) -> Vec<String> {
    let mut issues = Vec::new();
    vague_hits("problem", &spec.problem, &mut issues);
    for g in &spec.guarantees {
        vague_hits(&format!("guarantee:{}", g.id), &g.statement, &mut issues);
    }
    for (i, s) in spec.in_scope.iter().enumerate() {
        vague_hits(&format!("in-scope:{i}"), s, &mut issues);
    }
    for (i, s) in spec.out_of_scope.iter().enumerate() {
        vague_hits(&format!("out-of-scope:{i}"), s, &mut issues);
    }
    for a in &spec.ambiguities {
        vague_hits(&format!("ambiguity:{}", a.id), &a.question, &mut issues);
    }
    if spec.guarantees.is_empty() {
        issues.push("guarantees-empty".to_string());
    }
    if spec.in_scope.is_empty() {
        issues.push("in-scope-empty".to_string());
    }
    if spec.out_of_scope.is_empty() {
        issues.push("out-of-scope-empty".to_string());
    }
    if !is_date_shape(&spec.appetite) {
        issues.push(format!("appetite-not-a-date:{}", spec.appetite));
    }
    duplicate_ids(
        &spec
            .guarantees
            .iter()
            .map(|g| g.id.clone())
            .collect::<Vec<_>>(),
        &mut issues,
    );
    duplicate_ids(
        &spec
            .ambiguities
            .iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>(),
        &mut issues,
    );
    let said_set: HashSet<&str> = spec.said.iter().map(|s| s.as_str()).collect();
    for g in &spec.guarantees {
        if !said_set.contains(g.source.as_str()) {
            issues.push(format!("guarantee-source-not-in-said:{}", g.id));
        }
        if g.checker_ref.trim().is_empty() {
            issues.push(format!("unfalsifiable:{}", g.id));
        }
        if g.checker == CheckerKind::Manual
            && g.manual_why
                .as_deref()
                .map(|w| w.trim().is_empty())
                .unwrap_or(true)
        {
            issues.push(format!("manual-without-why:{}", g.id));
        }
    }
    let out_set: HashSet<&str> = spec.out_of_scope.iter().map(|s| s.trim()).collect();
    for s in &spec.in_scope {
        if out_set.contains(s.trim()) {
            issues.push(format!("scope-overlap:{}", s.trim()));
        }
    }
    for a in &spec.ambiguities {
        if a.zone == Zone::Autonomous
            && !settled(a)
            && a.assumption
                .as_deref()
                .map(|x| x.trim().is_empty())
                .unwrap_or(true)
        {
            issues.push(format!("assumption-missing:{}", a.id));
        }
    }
    issues
}

pub fn gate(spec: &IntentSpec) -> GateResult {
    let issues = problems(spec);
    let asks: Vec<String> = spec
        .ambiguities
        .iter()
        .filter(|a| a.zone == Zone::Explicit && !settled(a))
        .map(|a| a.id.clone())
        .collect();
    let assumptions: Vec<String> = spec
        .ambiguities
        .iter()
        .filter(|a| a.zone == Zone::Autonomous && a.resolution.is_none())
        .map(|a| a.id.clone())
        .collect();
    let state = if !issues.is_empty() {
        GateState::Blocked
    } else if !asks.is_empty() {
        GateState::Defer
    } else {
        GateState::Ready
    };
    GateResult {
        state,
        asks,
        assumptions,
        issues,
    }
}

fn canonical(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        serde_json::Value::Array(items) => {
            format!(
                "[{}]",
                items.iter().map(canonical).collect::<Vec<_>>().join(",")
            )
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            format!(
                "{{{}}}",
                keys.iter()
                    .map(|k| format!(
                        "{}:{}",
                        serde_json::to_string(*k).unwrap_or_default(),
                        canonical(&map[*k])
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    }
}

pub fn freeze(spec: &IntentSpec) -> (String, i64) {
    use sha2::{Digest, Sha256};
    let value = serde_json::to_value(spec).unwrap_or(serde_json::Value::Null);
    let digest = Sha256::digest(canonical(&value).as_bytes());
    (
        digest.iter().map(|b| format!("{b:02x}")).collect(),
        spec.version,
    )
}

pub fn same_pin(a: &IntentSpec, b: &IntentSpec) -> (bool, Vec<String>) {
    let mut reasons = Vec::new();
    if a.id != b.id {
        reasons.push(format!("id-mismatch:{}!={}", a.id, b.id));
    }
    if a.version != b.version {
        reasons.push(format!("version-mismatch:{}!={}", a.version, b.version));
    }
    if freeze(a).0 != freeze(b).0 {
        reasons.push("content-changed".to_string());
    }
    let ok = reasons.is_empty();
    (ok, reasons)
}

pub fn validate(spec: &IntentSpec) -> Result<(), String> {
    if spec.said.is_empty() {
        return Err("said must not be empty".to_string());
    }
    let said_ok = |s: &str| {
        s.len() == 13
            && s.starts_with("said:")
            && s[5..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    };
    for s in &spec.said {
        if !said_ok(s) {
            return Err(format!("bad said id: {s}"));
        }
    }
    for g in &spec.guarantees {
        if !said_ok(&g.source) {
            return Err(format!("bad guarantee source: {}", g.source));
        }
    }
    let slug_ok = !spec.id.is_empty()
        && spec
            .id
            .chars()
            .next()
            .map(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            .unwrap_or(false)
        && spec
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !slug_ok {
        return Err(format!("bad intent id: {}", spec.id));
    }
    if spec.version < 1 {
        return Err(format!("version below 1: {}", spec.version));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> String {
        "2026-12-13T00:00:00.000Z".into()
    }
    fn classify_open(said: &str, node: &str, kind: Kind) -> Event {
        Event::Classified {
            at: at(),
            by: "plan".into(),
            reading: "r".into(),
            said: said.into(),
            verdict: Verdict::Links {
                items: vec![Link::Opens {
                    kind,
                    node: node.into(),
                }],
            },
            session: None,
        }
    }
    fn advance(node: &str, step: Step) -> Event {
        Event::Advanced {
            at: at(),
            by: "plan".into(),
            node: node.into(),
            step,
        }
    }

    #[test]
    fn requirement_happy_path_and_illegal_edge() {
        let mut state = State::default();
        apply(
            &mut state,
            &classify_open("aaaa0001", "req-one", Kind::Requirement),
        )
        .unwrap();
        let direct = advance("req-one", Step::Satisfied { evidence: vec![] });
        assert!(matches!(
            decide(&state, &direct),
            Err(Refusal::NoEdge { .. })
        ));
        apply(
            &mut state,
            &advance(
                "req-one",
                Step::Specified {
                    conditions: vec![Condition {
                        id: "c1".into(),
                        run: "cargo test".into(),
                    }],
                    prior: vec![],
                },
            ),
        )
        .unwrap();
        apply(
            &mut state,
            &advance(
                "req-one",
                Step::Ordered {
                    order: "139:impl".into(),
                    go: None,
                    prototype: None,
                },
            ),
        )
        .unwrap();
        assert_eq!(state.nodes["req-one"].state, "ordered");
        apply(
            &mut state,
            &advance("req-one", Step::Satisfied { evidence: vec![] }),
        )
        .unwrap();
        assert!(is_terminal(&state.nodes["req-one"].state));
    }

    #[test]
    fn classified_session_baggage_and_legacy_replay() {
        let mut state = State::default();
        let mut ev = classify_open("aaaa0010", "sess-node", Kind::Requirement);
        if let Event::Classified { session, .. } = &mut ev {
            *session = Some("sess-x".into());
        }
        apply(&mut state, &ev).unwrap();
        assert_eq!(
            state.nodes["sess-node"].last_session.as_deref(),
            Some("sess-x")
        );
        assert_eq!(session_coverage(&state), (1, 1));
        // 舊事件 JSON（無 session 欄）照樣解碼重播，last_session 維持 None。
        let legacy: Event = serde_json::from_str(r#"{"_tag":"classified","at":"2026-12-13T00:00:00.000Z","by":"plan","reading":"r","said":"aaaa0011","verdict":{"_tag":"links","items":[{"_tag":"opens","kind":"requirement","node":"legacy-node"}]}}"#).expect("legacy event decodes");
        apply(&mut state, &legacy).unwrap();
        assert_eq!(state.nodes["legacy-node"].last_session, None);
        assert_eq!(session_coverage(&state), (1, 2));
    }

    #[test]
    fn classify_refusals() {
        let mut state = State::default();
        apply(
            &mut state,
            &classify_open("aaaa0001", "req-one", Kind::Requirement),
        )
        .unwrap();
        assert!(matches!(
            apply(
                &mut state,
                &classify_open("aaaa0001", "req-two", Kind::Requirement)
            ),
            Err(Refusal::AlreadyClassified { .. })
        ));
        assert!(matches!(
            apply(
                &mut state,
                &classify_open("aaaa0002", "req-one", Kind::Idea)
            ),
            Err(Refusal::NodeExists { .. })
        ));
        let join_missing = Event::Classified {
            at: at(),
            by: "plan".into(),
            reading: "r".into(),
            said: "aaaa0003".into(),
            verdict: Verdict::Links {
                items: vec![Link::Joins {
                    node: "ghost-node".into(),
                }],
            },
            session: None,
        };
        assert!(matches!(
            apply(&mut state, &join_missing),
            Err(Refusal::NoSuchNode { .. })
        ));
        assert!(matches!(
            apply(&mut state, &classify_open("ZZZ", "req-two", Kind::Idea)),
            Err(Refusal::InvalidId { .. })
        ));
    }

    #[test]
    fn needs_cycle_and_promoted_target() {
        let mut state = State::default();
        apply(&mut state, &classify_open("aaaa0001", "node-a", Kind::Idea)).unwrap();
        apply(
            &mut state,
            &classify_open("aaaa0002", "node-b", Kind::Requirement),
        )
        .unwrap();
        let needs = |node: &str, on: &str| Event::Needs {
            at: at(),
            by: "plan".into(),
            node: node.into(),
            on: on.into(),
        };
        apply(&mut state, &needs("node-a", "node-b")).unwrap();
        assert!(matches!(
            apply(&mut state, &needs("node-b", "node-a")),
            Err(Refusal::Cycle { .. })
        ));
        assert!(matches!(
            apply(&mut state, &needs("node-a", "node-a")),
            Err(Refusal::Cycle { .. })
        ));
        apply(
            &mut state,
            &advance("node-a", Step::Researched { sources: vec![] }),
        )
        .unwrap();
        apply(
            &mut state,
            &advance(
                "node-a",
                Step::Refined {
                    statement: "s".into(),
                },
            ),
        )
        .unwrap();
        let bad_promote = advance(
            "node-a",
            Step::Promoted {
                requirement: "node-a".into(),
            },
        );
        assert!(matches!(
            decide(&state, &bad_promote),
            Err(Refusal::NoSuchRequirement { .. })
        ));
        apply(
            &mut state,
            &advance(
                "node-a",
                Step::Promoted {
                    requirement: "node-b".into(),
                },
            ),
        )
        .unwrap();
        assert_eq!(state.nodes["node-a"].state, "promoted");
    }

    #[test]
    fn missing_reports_unclassified_and_unfinished() {
        let mut state = State::default();
        apply(
            &mut state,
            &classify_open("aaaa0001", "req-one", Kind::Requirement),
        )
        .unwrap();
        apply(
            &mut state,
            &classify_open("aaaa0002", "fix-one", Kind::Correction),
        )
        .unwrap();
        let spoken = vec![
            "aaaa0001".to_string(),
            "aaaa0002".to_string(),
            "aaaa0009".to_string(),
        ];
        let m = missing(&state, &spoken);
        assert_eq!(m.said, vec!["aaaa0009".to_string()]);
        assert_eq!(m.loose.len(), 2);
        apply(
            &mut state,
            &advance(
                "fix-one",
                Step::Learned {
                    check: "tests/x.rs".into(),
                    rule: "r".into(),
                },
            ),
        )
        .unwrap();
        let m2 = missing(&state, &spoken);
        assert_eq!(m2.loose.len(), 1);
        assert_eq!(m2.loose[0].node, "req-one");
    }

    #[test]
    fn artifact_done_decision_recorded_equality_both_ways() {
        assert_eq!(
            artifact_done(Kind::Decision, "recorded"),
            Some(true),
            "decision 已 recorded 視為完成"
        );
        assert_eq!(
            artifact_done(Kind::Decision, "open"),
            Some(false),
            "decision 未 recorded 不得視為完成"
        );
        assert_eq!(
            artifact_done(Kind::Decision, "learned"),
            Some(false),
            "decision 在其他狀態不得視為完成"
        );
        let mut state = State::default();
        apply(
            &mut state,
            &classify_open("aaaa0010", "dec-one", Kind::Decision),
        )
        .unwrap();
        let spoken = vec!["aaaa0010".to_string()];
        let m = missing(&state, &spoken);
        assert_eq!(m.loose.len(), 1, "open 的 decision 被聽見後應列入未完成");
        assert_eq!(m.loose[0].node, "dec-one");
        apply(
            &mut state,
            &advance(
                "dec-one",
                Step::Recorded {
                    where_ref: Reference::File {
                        path: "docs/dec.md".into(),
                    },
                },
            ),
        )
        .unwrap();
        assert_eq!(state.nodes["dec-one"].state, "recorded");
        let m2 = missing(&state, &spoken);
        assert!(
            m2.loose.is_empty(),
            "recorded 的 decision 不得再列入未完成，got {:?}",
            m2.loose
        );
    }

    #[test]
    fn historical_json_shapes_decode() {
        let classified: Event = serde_json::from_str(
            r#"{"_tag":"classified","at":"2026-11-28T01:10:00.095Z","by":"plan","reading":"x","said":"fcca48f0","verdict":{"_tag":"links","items":[{"_tag":"opens","kind":"requirement","node":"intent-model"}]}}"#,
        ).unwrap();
        let specified: Event = serde_json::from_str(
            r#"{"_tag":"advanced","at":"t","by":"plan","node":"req-one","step":{"_tag":"specified","conditions":[{"id":"c1","run":"cargo test"}],"prior":[{"source":{"_tag":"said","id":"aaaa0001"},"verdict":"adopted","why":"就是這樣"}]}}"#,
        ).unwrap();
        assert!(matches!(specified, Event::Advanced { .. }));
        let mut state = State::default();
        apply(&mut state, &classified).unwrap();
        assert_eq!(state.nodes["intent-model"].kind, Kind::Requirement);
    }

    fn base_spec() -> IntentSpec {
        IntentSpec {
            ambiguities: vec![],
            appetite: "2026-12-31".into(),
            guarantees: vec![Guarantee {
                checker: CheckerKind::Example,
                checker_ref: "tools/work/intent.test.ts".into(),
                id: "g-ready".into(),
                manual_why: None,
                source: "said:23b1ab91".into(),
                statement: "未核准的不可逆效果永不執行".into(),
            }],
            id: "intent-demo".into(),
            in_scope: vec!["意圖規格與關卡".into()],
            out_of_scope: vec!["合規內核".into()],
            problem: "代理常誤解指令，定義不清時直接做錯".into(),
            said: vec!["said:23b1ab91".into()],
            version: 1,
        }
    }

    #[test]
    fn intentgate_ready_freeze_and_pin() {
        let spec = base_spec();
        let result = gate(&spec);
        assert_eq!(result.state, GateState::Ready);
        assert!(result.issues.is_empty());
        let (hash, version) = freeze(&spec);
        assert_eq!(hash.len(), 64);
        assert!(
            hash.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(version, 1);
        assert_eq!(freeze(&spec).0, hash, "freeze is reproducible");
        assert_eq!(same_pin(&spec, &spec), (true, vec![]));
        let mut changed = spec.clone();
        changed.guarantees[0].statement = "已核準的不可逆效果才執行".into();
        let (ok, reasons) = same_pin(&spec, &changed);
        assert!(!ok);
        assert!(
            reasons.iter().any(|r| r == "content-changed"),
            "{reasons:?}"
        );
    }

    #[test]
    fn intentgate_explicit_defer_then_resolved() {
        let mut spec = base_spec();
        spec.ambiguities = vec![Ambiguity {
            assumption: None,
            id: "a-scope".into(),
            question: "範圍含括歷史資料嗎".into(),
            resolution: None,
            zone: Zone::Explicit,
        }];
        let result = gate(&spec);
        assert_eq!(result.state, GateState::Defer);
        assert_eq!(result.asks, vec!["a-scope".to_string()]);
        assert!(result.issues.is_empty());
        spec.ambiguities[0].resolution = Some("只含括本單之後的資料".into());
        assert_eq!(gate(&spec).state, GateState::Ready);
    }

    #[test]
    fn intentgate_autonomous_assumption() {
        let mut spec = base_spec();
        spec.ambiguities = vec![Ambiguity {
            assumption: Some("預設用本機執行，超時再升級".into()),
            id: "a-runner".into(),
            question: "在哪裡執行".into(),
            resolution: None,
            zone: Zone::Autonomous,
        }];
        let result = gate(&spec);
        assert_eq!(result.state, GateState::Ready);
        assert_eq!(result.assumptions, vec!["a-runner".to_string()]);
        spec.ambiguities[0].assumption = None;
        let silent = gate(&spec);
        assert_eq!(silent.state, GateState::Blocked);
        assert!(
            silent
                .issues
                .contains(&"assumption-missing:a-runner".to_string())
        );
    }

    #[test]
    fn intentgate_vague_and_exact_rule_lists() {
        let mut vague = base_spec();
        vague.guarantees = vec![Guarantee {
            checker: CheckerKind::Measure,
            checker_ref: "bench".into(),
            id: "g-slow".into(),
            manual_why: None,
            source: "said:23b1ab91".into(),
            statement: "回應時間大概不超過一秒".into(),
        }];
        assert_eq!(
            gate(&vague).issues,
            vec!["vague:guarantee:g-slow".to_string()]
        );

        let mut silent = base_spec();
        silent.ambiguities = vec![Ambiguity {
            assumption: None,
            id: "a-runner".into(),
            question: "在哪裡執行".into(),
            resolution: None,
            zone: Zone::Autonomous,
        }];
        assert_eq!(
            gate(&silent).issues,
            vec!["assumption-missing:a-runner".to_string()]
        );

        let mut overlap = base_spec();
        overlap.out_of_scope = vec!["意圖規格與關卡".into()];
        assert_eq!(
            gate(&overlap).issues,
            vec!["scope-overlap:意圖規格與關卡".to_string()]
        );

        let mut orphan = base_spec();
        orphan.guarantees[0].source = "said:4823a59d".into();
        assert_eq!(
            gate(&orphan).issues,
            vec!["guarantee-source-not-in-said:g-ready".to_string()]
        );
    }

    #[test]
    fn intentgate_validate_rejects_empty_said() {
        let mut spec = base_spec();
        spec.said = vec![];
        assert!(validate(&spec).is_err());
        assert!(validate(&base_spec()).is_ok());
    }

    #[test]
    fn intentgate_random_shapes_single_state() {
        let mut seed: u64 = 127;
        let mut rnd = move || {
            seed = (seed.wrapping_mul(1103515245).wrapping_add(12345)) % 2147483648;
            seed as f64 / 2147483648.0
        };
        for _ in 0..500 {
            let mut spec = base_spec();
            let zone = |r: f64| {
                if r < 0.5 {
                    Zone::Autonomous
                } else {
                    Zone::Explicit
                }
            };
            let mut a1 = Ambiguity {
                assumption: None,
                id: "a-one".into(),
                question: "問題一".into(),
                resolution: None,
                zone: zone(rnd()),
            };
            if rnd() < 0.5 {
                a1.resolution = Some("已決定".into());
            }
            if rnd() < 0.5 {
                a1.assumption = Some("先這樣假設".into());
            }
            let mut a2 = Ambiguity {
                assumption: None,
                id: "a-two".into(),
                question: "問題二".into(),
                resolution: None,
                zone: zone(rnd()),
            };
            if rnd() < 0.5 {
                a2.resolution = Some("已決定".into());
            }
            spec.ambiguities = vec![a1, a2];
            if rnd() < 0.3 {
                spec.guarantees = vec![];
            }
            let result = gate(&spec);
            assert!(matches!(
                result.state,
                GateState::Ready | GateState::Defer | GateState::Blocked
            ));
            for ask in &result.asks {
                assert_eq!(
                    spec.ambiguities.iter().find(|a| &a.id == ask).unwrap().zone,
                    Zone::Explicit
                );
            }
            if result.state == GateState::Ready {
                assert!(result.asks.is_empty() && result.issues.is_empty());
            }
            if result.state == GateState::Defer {
                assert!(!result.asks.is_empty() && result.issues.is_empty());
            }
        }
    }
}

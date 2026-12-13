//! Intent fold: the intent layer of the six-layer loop, mirroring
//! formal/intent.qnt and the predecessor TypeScript core model.
//! Events are classified / advanced / needs; the fold derives
//! nodes and classified saids. Dispatch stages are the same node
//! algebra under the ordered link: a requirement node reaching
//! `ordered` names the order stage it feeds.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub fn is_valid_said(value: &str) -> bool {
    value.len() == 8 && value.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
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
    Answered { answer: String },
    Dropped { why: String },
    Learned { check: String, rule: String },
    Ordered {
        order: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        go: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prototype: Option<String>,
    },
    Promoted { requirement: String },
    Recorded {
        #[serde(rename = "where")]
        where_ref: Reference,
    },
    Refined { statement: String },
    Rejected { why: String },
    Researched { sources: Vec<Reference> },
    Satisfied { evidence: Vec<Reference> },
    Specified { conditions: Vec<Condition>, prior: Vec<Prior> },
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
    Advanced { at: String, by: String, node: String, step: Step },
    Classified { at: String, by: String, reading: String, said: String, verdict: Verdict },
    Needs { at: String, by: String, node: String, on: String },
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub classified: BTreeMap<String, Vec<String>>,
    pub nodes: BTreeMap<String, Node>,
}

// (kind, from, step, to) — verbatim from formal/intent.qnt EDGES.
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
    EDGES.iter().find(|e| e.0 == kind.as_str() && e.1 == from && e.2 == step).map(|e| e.3)
}

pub fn is_terminal(state: &str) -> bool {
    matches!(state, "promoted" | "dropped" | "satisfied" | "rejected" | "recorded" | "learned" | "answered")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    AlreadyClassified { said: String },
    NodeExists { node: String },
    NoSuchNode { node: String },
    NoEdge { node: String, kind: Kind, from: String, step: String },
    NoSuchRequirement { requirement: String },
    Cycle { node: String, on: String },
    InvalidId { value: String },
}

impl Refusal {
    pub fn render(&self) -> String {
        match self {
            Refusal::AlreadyClassified { said } => format!("said:{said} 已經分類過了"),
            Refusal::NodeExists { node } => format!("節點 {node} 已經存在"),
            Refusal::NoSuchNode { node } => format!("沒有節點 {node}"),
            Refusal::NoEdge { node, kind, from, step } => {
                format!("節點 {node}（{}）從 {from} 不能用步驟 {step}", kind.as_str())
            }
            Refusal::NoSuchRequirement { requirement } => {
                format!("promoted 指向的 {requirement} 不是存在的 requirement 節點")
            }
            Refusal::Cycle { node, on } => format!("{node} 等 {on} 而 {on} 已等著 {node}，會成圈"),
            Refusal::InvalidId { value } => format!("編號 {value} 格式不對"),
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
        Some(node) => node.needs.iter().any(|n| depends_on(state, n, target, seen)),
        None => false,
    }
}

pub fn decide(state: &State, event: &Event) -> Result<(), Refusal> {
    match event {
        Event::Advanced { node, step, .. } => {
            if !is_valid_node_id(node) {
                return Err(Refusal::InvalidId { value: node.clone() });
            }
            let found = state.nodes.get(node).ok_or_else(|| Refusal::NoSuchNode { node: node.clone() })?;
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
                return Err(Refusal::NoSuchRequirement { requirement: requirement.clone() });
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
                return Err(Refusal::Cycle { node: node.clone(), on: on.clone() });
            }
            Ok(())
        }
        Event::Classified { said, verdict, .. } => {
            if !is_valid_said(said) {
                return Err(Refusal::InvalidId { value: said.clone() });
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
                                return Err(Refusal::InvalidId { value: node.clone() });
                            }
                            if !state.nodes.contains_key(node) && !opened.contains(node.as_str()) {
                                return Err(Refusal::NoSuchNode { node: node.clone() });
                            }
                        }
                        Link::Opens { node, .. } => {
                            if !is_valid_node_id(node) {
                                return Err(Refusal::InvalidId { value: node.clone() });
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
            let to = state.nodes.get(node).and_then(|n| next_state(n.kind, &n.state.clone(), step.tag()));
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
        Event::Classified { at, said, verdict, .. } => {
            let mut linked = Vec::new();
            if let Verdict::Links { items } = verdict {
                for link in items {
                    match link {
                        Link::Joins { node } => {
                            linked.push(node.clone());
                            if let Some(found) = state.nodes.get_mut(node) {
                                found.said.push(said.clone());
                                found.changed = at.clone();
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

/// decide + evolve. A refused event changes nothing.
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
    (Kind::Requirement, "ordered", "變成任務：先 specified，再 ordered 到工單的段"),
];

fn artifact_done(kind: Kind, state: &str) -> Option<bool> {
    match kind {
        Kind::Correction => Some(state == "learned"),
        Kind::Decision => Some(state == "recorded"),
        Kind::Requirement => Some(matches!(state, "ordered" | "satisfied" | "rejected")),
        _ => None,
    }
}

/// Turn-end accounting: saids never classified, and nodes whose
/// artifact step is still outstanding. Mirrors the predecessor
/// `missing` exactly, including that only a node's first said,
/// when actually spoken, makes its artifact owed.
pub fn missing(state: &State, spoken: &[String]) -> Missing {
    let said: Vec<String> = spoken.iter().filter(|s| !state.classified.contains_key(s.as_str())).cloned().collect();
    let heard: HashSet<&str> = spoken.iter().map(|s| s.as_str()).collect();
    let mut loose = Vec::new();
    for node in state.nodes.values() {
        let Some(done) = artifact_done(node.kind, &node.state) else { continue };
        let Some(first) = node.said.first() else { continue };
        if heard.contains(first.as_str()) && !done {
            let step = ARTIFACT_STEPS.iter().find(|a| a.0 == node.kind).map(|a| a.2).unwrap_or("");
            loose.push(Unfinished { node: node.id.clone(), step: step.to_string() });
        }
    }
    Missing { said, loose }
}

pub fn open_nodes(state: &State) -> Vec<&Node> {
    state.nodes.values().filter(|n| !is_terminal(&n.state)).collect()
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
            verdict: Verdict::Links { items: vec![Link::Opens { kind, node: node.into() }] },
        }
    }
    fn advance(node: &str, step: Step) -> Event {
        Event::Advanced { at: at(), by: "plan".into(), node: node.into(), step }
    }

    #[test]
    fn requirement_happy_path_and_illegal_edge() {
        let mut state = State::default();
        apply(&mut state, &classify_open("aaaa0001", "req-one", Kind::Requirement)).unwrap();
        let direct = advance("req-one", Step::Satisfied { evidence: vec![] });
        assert!(matches!(decide(&state, &direct), Err(Refusal::NoEdge { .. })));
        apply(&mut state, &advance("req-one", Step::Specified {
            conditions: vec![Condition { id: "c1".into(), run: "cargo test".into() }],
            prior: vec![],
        })).unwrap();
        apply(&mut state, &advance("req-one", Step::Ordered { order: "139:impl".into(), go: None, prototype: None })).unwrap();
        assert_eq!(state.nodes["req-one"].state, "ordered");
        apply(&mut state, &advance("req-one", Step::Satisfied { evidence: vec![] })).unwrap();
        assert!(is_terminal(&state.nodes["req-one"].state));
    }

    #[test]
    fn classify_refusals() {
        let mut state = State::default();
        apply(&mut state, &classify_open("aaaa0001", "req-one", Kind::Requirement)).unwrap();
        assert!(matches!(apply(&mut state, &classify_open("aaaa0001", "req-two", Kind::Requirement)), Err(Refusal::AlreadyClassified { .. })));
        assert!(matches!(apply(&mut state, &classify_open("aaaa0002", "req-one", Kind::Idea)), Err(Refusal::NodeExists { .. })));
        let join_missing = Event::Classified {
            at: at(), by: "plan".into(), reading: "r".into(), said: "aaaa0003".into(),
            verdict: Verdict::Links { items: vec![Link::Joins { node: "ghost-node".into() }] },
        };
        assert!(matches!(apply(&mut state, &join_missing), Err(Refusal::NoSuchNode { .. })));
        assert!(matches!(apply(&mut state, &classify_open("ZZZ", "req-two", Kind::Idea)), Err(Refusal::InvalidId { .. })));
    }

    #[test]
    fn needs_cycle_and_promoted_target() {
        let mut state = State::default();
        apply(&mut state, &classify_open("aaaa0001", "node-a", Kind::Idea)).unwrap();
        apply(&mut state, &classify_open("aaaa0002", "node-b", Kind::Requirement)).unwrap();
        let needs = |node: &str, on: &str| Event::Needs { at: at(), by: "plan".into(), node: node.into(), on: on.into() };
        apply(&mut state, &needs("node-a", "node-b")).unwrap();
        assert!(matches!(apply(&mut state, &needs("node-b", "node-a")), Err(Refusal::Cycle { .. })));
        assert!(matches!(apply(&mut state, &needs("node-a", "node-a")), Err(Refusal::Cycle { .. })));
        apply(&mut state, &advance("node-a", Step::Researched { sources: vec![] })).unwrap();
        apply(&mut state, &advance("node-a", Step::Refined { statement: "s".into() })).unwrap();
        let bad_promote = advance("node-a", Step::Promoted { requirement: "node-a".into() });
        assert!(matches!(decide(&state, &bad_promote), Err(Refusal::NoSuchRequirement { .. })));
        apply(&mut state, &advance("node-a", Step::Promoted { requirement: "node-b".into() })).unwrap();
        assert_eq!(state.nodes["node-a"].state, "promoted");
    }

    #[test]
    fn missing_reports_unclassified_and_unfinished() {
        let mut state = State::default();
        apply(&mut state, &classify_open("aaaa0001", "req-one", Kind::Requirement)).unwrap();
        apply(&mut state, &classify_open("aaaa0002", "fix-one", Kind::Correction)).unwrap();
        let spoken = vec!["aaaa0001".to_string(), "aaaa0002".to_string(), "aaaa0009".to_string()];
        let m = missing(&state, &spoken);
        assert_eq!(m.said, vec!["aaaa0009".to_string()]);
        assert_eq!(m.loose.len(), 2);
        apply(&mut state, &advance("fix-one", Step::Learned { check: "tests/x.rs".into(), rule: "r".into() })).unwrap();
        let m2 = missing(&state, &spoken);
        assert_eq!(m2.loose.len(), 1);
        assert_eq!(m2.loose[0].node, "req-one");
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
}

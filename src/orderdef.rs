
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionKind {
    Example { run: String },
    Property { test: String, runs: u32, seed: u64 },
    Invariant { spec: String },
    Trace { spec: String },
    Measure { metric: String, run: String, direction: Direction, bound: i64 },
    Absence { pattern: String, paths: Vec<String> },
    Manual { why: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    LowerBetter,
    HigherBetter,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConditionDef {
    pub id: String,
    #[serde(flatten)]
    pub kind: ConditionKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Deliverable {
    pub path: String,
    #[serde(default)]
    pub conditions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeDef {
    pub title: String,
    #[serde(default)]
    pub conditions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MatrixCell {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub env: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub expect: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Waiver {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub signed_by: String,
    #[serde(default)]
    pub at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EnvDecl {
    #[serde(default)]
    pub cwd_rel: String,
    #[serde(default)]
    pub engine_dir_rel: String,
    #[serde(default)]
    pub binary: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateDebt {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub order: String,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub settled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StageFormat {
    #[serde(default)]
    pub conditions: Vec<ConditionDef>,
    #[serde(default)]
    pub deliverables: Vec<Deliverable>,
    #[serde(default, rename = "changeDefs")]
    pub change_defs: Vec<ChangeDef>,
    #[serde(default)]
    pub matrix: Vec<MatrixCell>,
    #[serde(default)]
    pub waivers: Vec<Waiver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_execution: Option<f64>,
    #[serde(default)]
    pub verify_envs: Vec<EnvDecl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    EmptyCheck { condition: String },
    DuplicateCondition { condition: String },
    UnknownConditionRef { owner: String, condition: String },
    NoExecutionCondition { owner: String },
    DocCountMeasure { condition: String },
    ManualWithoutWhy { condition: String },
    RunsOutOfRange { condition: String, runs: u32 },
    MatrixMissing { stage: String },
    OrphanCondition { condition: String },
    DeliverableUncovered { path: String },
    TouchesUndeclared { stage: String },
    TouchesUncovered { prefix: String },
}

impl Violation {
    pub fn render(&self) -> String {
        match self {
            Violation::EmptyCheck { condition } => {
                format!("條件 {condition} 沒有寫要跑什麼，無法驗證")
            }
            Violation::DuplicateCondition { condition } => {
                format!("條件 {condition} 重複定義")
            }
            Violation::UnknownConditionRef { owner, condition } => {
                format!("{owner} 引用了不存在的條件 {condition}")
            }
            Violation::NoExecutionCondition { owner } => {
                format!("{owner} 沒有執行型條件，只有文字或人工檢查，不算證據")
            }
            Violation::DocCountMeasure { condition } => {
                format!("條件 {condition} 是數文件行數的量測，證明不了成立，禁止作證據")
            }
            Violation::ManualWithoutWhy { condition } => {
                format!("人工條件 {condition} 沒寫為什麼只能人工檢查")
            }
            Violation::RunsOutOfRange { condition, runs } => {
                format!("條件 {condition} 的 runs={runs} 超過上限 100，證明迴圈不許無界")
            }
            Violation::MatrixMissing { stage } => {
                format!("{stage} 缺少矩陣宣告（matrix 為空且無聯署 waivers 豁免），拒絕建段")
            }
            Violation::OrphanCondition { condition } => {
                format!("條件 {condition} 未被任何 deliverable 或 changeDef 引用（孤兒條件）")
            }
            Violation::DeliverableUncovered { path } => {
                format!("產物 {path} 未被矩陣格或執行型條件覆蓋")
            }
            Violation::TouchesUndeclared { stage } => {
                format!("{stage} touches 為空且未明示 touches_undeclared，拒絕建段")
            }
            Violation::TouchesUncovered { prefix } => {
                format!("touches 前綴 {prefix} 與任何 deliverable 或條件路徑不相交")
            }
        }
    }
}

fn is_doc_count_run(run: &str) -> bool {
    let has_counter = run.split_whitespace().any(|w| {
        (w == "rg" || w == "grep")
            || (w.starts_with('-') && w.contains('c') && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_alphabetic()))
    });
    let counters = run.contains("rg ") || run.contains("grep ");
    has_counter && counters && run.contains(".md")
}

fn check_field(condition: &str, value: &str, out: &mut Vec<Violation>) {
    if value.trim().is_empty() {
        out.push(Violation::EmptyCheck { condition: condition.to_string() });
    }
}

fn is_execution(kind: &ConditionKind) -> bool {
    match kind {
        ConditionKind::Example { .. }
        | ConditionKind::Property { .. }
        | ConditionKind::Invariant { .. }
        | ConditionKind::Trace { .. } => true,
        ConditionKind::Measure { run, .. } => !is_doc_count_run(run),
        ConditionKind::Absence { .. } | ConditionKind::Manual { .. } => false,
    }
}

pub fn decide_stage(stage: &str, format: &StageFormat) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut by_id: BTreeMap<&str, &ConditionKind> = BTreeMap::new();
    for cond in &format.conditions {
        if by_id.insert(cond.id.as_str(), &cond.kind).is_some() {
            out.push(Violation::DuplicateCondition { condition: cond.id.clone() });
        }
        match &cond.kind {
            ConditionKind::Example { run } => check_field(&cond.id, run, &mut out),
            ConditionKind::Property { test, runs, .. } => {
                check_field(&cond.id, test, &mut out);
                if *runs == 0 {
                    out.push(Violation::EmptyCheck { condition: cond.id.clone() });
                } else if *runs > 100 {
                    out.push(Violation::RunsOutOfRange { condition: cond.id.clone(), runs: *runs });
                }
            }
            ConditionKind::Invariant { spec } | ConditionKind::Trace { spec } => {
                check_field(&cond.id, spec, &mut out)
            }
            ConditionKind::Measure { metric, run, .. } => {
                check_field(&cond.id, metric, &mut out);
                check_field(&cond.id, run, &mut out);
                if is_doc_count_run(run) {
                    out.push(Violation::DocCountMeasure { condition: cond.id.clone() });
                }
            }
            ConditionKind::Absence { pattern, paths } => {
                check_field(&cond.id, pattern, &mut out);
                if paths.is_empty() {
                    out.push(Violation::EmptyCheck { condition: cond.id.clone() });
                }
            }
            ConditionKind::Manual { why } => {
                if why.trim().is_empty() {
                    out.push(Violation::ManualWithoutWhy { condition: cond.id.clone() });
                }
            }
        }
    }
    let covers_execution = |owner: &str, ids: &[String], out: &mut Vec<Violation>| {
        let mut execution = false;
        for id in ids {
            match by_id.get(id.as_str()) {
                Some(kind) => execution |= is_execution(kind),
                None => out.push(Violation::UnknownConditionRef {
                    owner: owner.to_string(),
                    condition: id.clone(),
                }),
            }
        }
        if !execution {
            out.push(Violation::NoExecutionCondition { owner: owner.to_string() });
        }
    };
    for d in &format.deliverables {
        covers_execution(&format!("產物 {}", d.path), &d.conditions, &mut out);
    }
    for c in &format.change_defs {
        covers_execution(&format!("變更「{}」", c.title), &c.conditions, &mut out);
    }
    if !format.conditions.is_empty()
        && !format.conditions.iter().any(|c| is_execution(&c.kind) || matches!(c.kind, ConditionKind::Absence { .. }))
    {
        out.push(Violation::NoExecutionCondition { owner: stage.to_string() });
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceStamp {
    #[serde(default)]
    pub output_sha256: String,
    #[serde(default)]
    pub run_sha256: String,
    #[serde(default)]
    pub exit_code: i64,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub capture: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub env_fingerprint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quality {
    pub passed: BTreeSet<String>,
    pub proofs: BTreeSet<String>,
    pub metrics: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub evidence: BTreeMap<String, EvidenceStamp>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sig: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub seq: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metric_dirs: BTreeMap<String, Direction>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedCommit {
    pub id: String,
    pub commitment: String,
    pub judge_fp: String,
    #[serde(default)]
    pub executed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedReveal {
    pub id: String,
    pub run: String,
    pub metric: String,
    pub bound: i64,
    pub direction: Direction,
    pub salt: String,
}



#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RatchetViolation {
    LostPass { id: String },
    LostProof { id: String },
    RegressedMetric { metric: String, old: i64, new: i64 },
    MissingMetric { metric: String },
    UnregisteredMetric { metric: String },
}

impl RatchetViolation {
    pub fn render(&self) -> String {
        match self {
            RatchetViolation::LostPass { id } => format!("通過的條件 {id} 不見了，品質棘輪不許倒退"),
            RatchetViolation::LostProof { id } => format!("證明 {id} 不見了，品質棘輪不許倒退"),
            RatchetViolation::RegressedMetric { metric, old, new } => {
                format!("指標 {metric} 從 {old} 變成 {new}，方向是變差")
            }
            RatchetViolation::MissingMetric { metric } => {
                format!("指標 {metric} 消失了，無法確認沒有變差")
            }
            RatchetViolation::UnregisteredMetric { metric } => {
                format!("指標 {metric} 沒有登記方向，先登記再談好壞")
            }
        }
    }
}

pub fn ratchet_check(
    old: &Quality,
    new: &Quality,
    directions: &BTreeMap<String, Direction>,
) -> Vec<RatchetViolation> {
    let mut out = Vec::new();
    for id in &old.passed {
        if !new.passed.contains(id) {
            out.push(RatchetViolation::LostPass { id: id.clone() });
        }
    }
    for id in &old.proofs {
        if !new.proofs.contains(id) {
            out.push(RatchetViolation::LostProof { id: id.clone() });
        }
    }
    for (metric, old_value) in &old.metrics {
        let Some(direction) = directions.get(metric) else {
            out.push(RatchetViolation::UnregisteredMetric { metric: metric.clone() });
            continue;
        };
        match new.metrics.get(metric) {
            None => out.push(RatchetViolation::MissingMetric { metric: metric.clone() }),
            Some(new_value) => {
                let regressed = match direction {
                    Direction::LowerBetter => new_value > old_value,
                    Direction::HigherBetter => new_value < old_value,
                };
                if regressed {
                    out.push(RatchetViolation::RegressedMetric {
                        metric: metric.clone(),
                        old: *old_value,
                        new: *new_value,
                    });
                }
            }
        }
    }
    out
}

pub fn ratchet_join(
    old: &Quality,
    new: &Quality,
    directions: &BTreeMap<String, Direction>,
) -> Quality {
    let mut out = Quality {
        passed: old.passed.union(&new.passed).cloned().collect(),
        proofs: old.proofs.union(&new.proofs).cloned().collect(),
        metrics: old.metrics.clone(),
        evidence: old.evidence.clone(),
        sig: String::new(),
        seq: old.seq.max(new.seq),
        metric_dirs: old.metric_dirs.clone(),
    };
    out.evidence.extend(new.evidence.iter().map(|(k, v)| (k.clone(), v.clone())));
    out.metric_dirs.extend(new.metric_dirs.iter().map(|(k, v)| (k.clone(), *v)));
    for (metric, new_value) in &new.metrics {
        match out.metrics.get(metric) {
            None => {
                out.metrics.insert(metric.clone(), *new_value);
            }
            Some(old_value) => {
                let best = match directions.get(metric) {
                    Some(Direction::LowerBetter) => (*old_value).min(*new_value),
                    Some(Direction::HigherBetter) => (*old_value).max(*new_value),
                    None => *old_value,
                };
                out.metrics.insert(metric.clone(), best);
            }
        }
    }
    out
}

pub fn purify(touched: &BTreeSet<String>, allowed: &BTreeSet<String>) -> Result<Vec<String>, Vec<String>> {
    let inside = |path: &str| {
        allowed.iter().any(|a| a == path || (a.ends_with('/') && path.starts_with(a.as_str())))
    };
    let over: Vec<String> = touched.iter().filter(|p| !inside(p)).cloned().collect();
    if over.is_empty() {
        Ok(touched.iter().cloned().collect())
    } else {
        Err(over)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(id: &str) -> ConditionDef {
        ConditionDef { id: id.into(), kind: ConditionKind::Example { run: "cargo test".into() } }
    }

    #[test]
    fn valid_stage_passes() {
        let format = StageFormat {
            conditions: vec![example("c-test")],
            deliverables: vec![Deliverable { path: "src/lib.rs".into(), conditions: vec!["c-test".into()] }],
            change_defs: vec![ChangeDef { title: "落格式".into(), conditions: vec!["c-test".into()] }],
            ..Default::default()
        };
        assert!(decide_stage("s1", &format).is_empty());
    }

    #[test]
    fn legacy_stage_without_declarations_passes() {
        assert!(decide_stage("s1", &StageFormat::default()).is_empty());
    }

    #[test]
    fn legacy_shapes_without_new_fields_still_load() {
        // 舊 checkpoint/plan JSON（無 matrix/waivers/stage_kind/min_execution/verify_envs）必須載入且預設空。
        let format: StageFormat = serde_json::from_str(r#"{"conditions":[],"deliverables":[],"changeDefs":[]}"#).expect("legacy StageFormat JSON loads");
        assert!(format.matrix.is_empty() && format.waivers.is_empty() && format.stage_kind.is_none());
        assert!(format.min_execution.is_none() && format.verify_envs.is_empty());
        let stamp: EvidenceStamp = serde_json::from_str(r#"{"output_sha256":"x","run_sha256":"y","exit_code":0,"origin":"visible","capture":true}"#).expect("legacy EvidenceStamp JSON loads");
        assert_eq!(stamp.env_fingerprint, "");
        let roundtrip = serde_json::to_string(&format).expect("serialize StageFormat");
        let back: StageFormat = serde_json::from_str(&roundtrip).expect("roundtrip StageFormat");
        assert_eq!(back, format);
    }

    #[test]
    fn manual_only_stage_is_refused_for_missing_execution() {
        let format = StageFormat {
            conditions: vec![ConditionDef { id: "c-manual".into(), kind: ConditionKind::Manual { why: "需要人看".into() } }],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(
            violations.contains(&Violation::NoExecutionCondition { owner: "s1".into() }),
            "manual-only stage must name missing execution: {violations:?}"
        );
    }

    #[test]
    fn absence_counts_as_execution_evidence_at_decide() {
        let format = StageFormat {
            conditions: vec![
                ConditionDef { id: "c-manual".into(), kind: ConditionKind::Manual { why: "需要人看".into() } },
                ConditionDef { id: "c-absent".into(), kind: ConditionKind::Absence { pattern: "TODO".into(), paths: vec!["src".into()] } },
            ],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(
            !violations.iter().any(|v| matches!(v, Violation::NoExecutionCondition { .. })),
            "absence is executed evidence (in-process scan runs): {violations:?}"
        );
    }

    #[test]
    fn weak_stage_reports_every_violation() {
        let format = StageFormat {
            conditions: vec![
                ConditionDef { id: "c-doc".into(), kind: ConditionKind::Measure {
                    metric: "docs".into(), run: "rg -c 'TODO' README.md".into(),
                    direction: Direction::LowerBetter, bound: 0 } },
                ConditionDef { id: "c-manual".into(), kind: ConditionKind::Manual { why: "".into() } },
            ],
            deliverables: vec![Deliverable { path: "README.md".into(), conditions: vec!["c-doc".into(), "c-missing".into()] }],
            change_defs: vec![ChangeDef { title: "改文件".into(), conditions: vec!["c-manual".into()] }],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        let rendered: Vec<String> = violations.iter().map(|v| v.render()).collect();
        assert!(rendered.iter().any(|r| r.contains("數文件行數")), "{rendered:?}");
        assert!(rendered.iter().any(|r| r.contains("禁止作證據")), "{rendered:?}");
        assert!(rendered.iter().any(|r| r.contains("不存在的條件 c-missing")), "{rendered:?}");
        assert!(rendered.iter().any(|r| r.contains("人工條件 c-manual 沒寫為什麼")), "{rendered:?}");
        assert_eq!(violations.iter().filter(|v| matches!(v, Violation::NoExecutionCondition { .. })).count(), 3);
        assert!(violations.contains(&Violation::NoExecutionCondition { owner: "s1".into() }), "stage-level rule names the stage: {violations:?}");
    }

    #[test]
    fn duplicate_and_empty_checks_are_caught() {
        let format = StageFormat {
            conditions: vec![
                example("dup"),
                ConditionDef { id: "dup".into(), kind: ConditionKind::Example { run: " ".into() } },
            ],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(violations.contains(&Violation::DuplicateCondition { condition: "dup".into() }));
        assert!(violations.contains(&Violation::EmptyCheck { condition: "dup".into() }));
    }

    #[test]
    fn ratchet_rejects_regression_and_loss() {
        let mut dirs = BTreeMap::new();
        dirs.insert("ir".to_string(), Direction::LowerBetter);
        dirs.insert("mutants-killed".to_string(), Direction::HigherBetter);
        let old = Quality {
            passed: ["a".into(), "b".into()].into_iter().collect(),
            proofs: ["p1".into()].into_iter().collect(),
            metrics: [("ir".into(), 100), ("mutants-killed".into(), 40)].into_iter().collect(),
            ..Default::default()
        };
        let new = Quality {
            passed: ["a".into(), "c".into()].into_iter().collect(),
            proofs: ["p1".into(), "p2".into()].into_iter().collect(),
            metrics: [("ir".into(), 120)].into_iter().collect(),
            ..Default::default()
        };
        let violations = ratchet_check(&old, &new, &dirs);
        assert!(violations.contains(&RatchetViolation::LostPass { id: "b".into() }));
        assert!(violations.contains(&RatchetViolation::RegressedMetric { metric: "ir".into(), old: 100, new: 120 }));
        assert!(violations.contains(&RatchetViolation::MissingMetric { metric: "mutants-killed".into() }));
        assert!(ratchet_check(&old, &old, &dirs).is_empty());
    }

    #[test]
    fn ratchet_join_takes_union_and_best_per_direction() {
        let mut dirs = BTreeMap::new();
        dirs.insert("ir".to_string(), Direction::LowerBetter);
        dirs.insert("mutants-killed".to_string(), Direction::HigherBetter);
        let first = Quality {
            passed: ["a".into()].into_iter().collect(),
            proofs: ["p1".into()].into_iter().collect(),
            metrics: [("ir".into(), 10), ("mutants-killed".into(), 40), ("mystery".into(), 3)].into_iter().collect(),
            ..Default::default()
        };
        let second = Quality {
            passed: ["a".into(), "b".into()].into_iter().collect(),
            proofs: ["p2".into()].into_iter().collect(),
            metrics: [("ir".into(), 5), ("mutants-killed".into(), 35), ("mystery".into(), 9), ("extra".into(), 1)].into_iter().collect(),
            ..Default::default()
        };
        let joined = ratchet_join(&first, &second, &dirs);
        assert_eq!(joined.passed, ["a".to_string(), "b".to_string()].into_iter().collect());
        assert_eq!(joined.proofs, ["p1".to_string(), "p2".to_string()].into_iter().collect());
        assert_eq!(joined.metrics.get("ir"), Some(&5));
        assert_eq!(joined.metrics.get("mutants-killed"), Some(&40));
        assert_eq!(joined.metrics.get("mystery"), Some(&3), "unregistered direction keeps the established value");
        assert_eq!(joined.metrics.get("extra"), Some(&1));
        assert!(joined.sig.is_empty());
        let third = Quality {
            passed: ["a".into(), "c".into()].into_iter().collect(),
            metrics: [("ir".into(), 7), ("mutants-killed".into(), 50), ("mystery".into(), 3), ("extra".into(), 1)].into_iter().collect(),
            ..Default::default()
        };
        let violations = ratchet_check(&joined, &third, &dirs);
        assert!(violations.contains(&RatchetViolation::LostPass { id: "b".into() }));
        assert!(violations.contains(&RatchetViolation::LostProof { id: "p1".into() }));
        assert!(violations.contains(&RatchetViolation::RegressedMetric { metric: "ir".into(), old: 5, new: 7 }));
    }

    #[test]
    fn condition_serde_roundtrip_all_kinds() {
        let cases = vec![
            example("a"),
            ConditionDef { id: "b".into(), kind: ConditionKind::Property { test: "t.rs".into(), runs: 10, seed: 7 } },
            ConditionDef { id: "c".into(), kind: ConditionKind::Invariant { spec: "s.qnt".into() } },
            ConditionDef { id: "d".into(), kind: ConditionKind::Trace { spec: "d.qnt".into() } },
            ConditionDef { id: "e".into(), kind: ConditionKind::Measure { metric: "ir".into(), run: "divan".into(), direction: Direction::LowerBetter, bound: 100 } },
            ConditionDef { id: "f".into(), kind: ConditionKind::Absence { pattern: "TODO".into(), paths: vec!["src".into()] } },
            ConditionDef { id: "g".into(), kind: ConditionKind::Manual { why: "需要人看".into() } },
        ];
        for case in cases {
            let text = serde_json::to_string(&case).expect("serialize");
            let back: ConditionDef = serde_json::from_str(&text).expect("deserialize own output");
            assert_eq!(back, case, "roundtrip: {text}");
        }
    }

    #[test]
    fn every_kind_empty_field_is_caught() {
        let cases: Vec<(ConditionDef, &str)> = vec![
            (ConditionDef { id: "a".into(), kind: ConditionKind::Invariant { spec: " ".into() } }, "a"),
            (ConditionDef { id: "b".into(), kind: ConditionKind::Trace { spec: String::new() } }, "b"),
            (ConditionDef { id: "c".into(), kind: ConditionKind::Property { test: "t.rs".into(), runs: 0, seed: 1 } }, "c"),
            (ConditionDef { id: "d".into(), kind: ConditionKind::Measure { metric: "".into(), run: "divan".into(), direction: Direction::LowerBetter, bound: 0 } }, "d"),
            (ConditionDef { id: "e".into(), kind: ConditionKind::Absence { pattern: "TODO".into(), paths: vec![] } }, "e"),
            (ConditionDef { id: "f".into(), kind: ConditionKind::Absence { pattern: " ".into(), paths: vec!["src".into()] } }, "f"),
        ];
        for (cond, id) in cases {
            let format = StageFormat { conditions: vec![cond], ..Default::default() };
            let violations = decide_stage("s1", &format);
            assert!(violations.contains(&Violation::EmptyCheck { condition: id.to_string() }), "{id}: {violations:?}");
        }
    }

    #[test]
    fn doc_count_variants_are_caught_and_plain_grep_is_not() {
        for run in ["rg -c 'TODO' README.md", "grep -c TODO docs/x.md", "rg --count TODO a.md", "rg -nc TODO a.md"] {
            let format = StageFormat {
                conditions: vec![ConditionDef { id: "m".into(), kind: ConditionKind::Measure {
                    metric: "docs".into(), run: run.into(), direction: Direction::LowerBetter, bound: 0 } }],
                ..Default::default()
            };
            assert!(decide_stage("s1", &format).contains(&Violation::DocCountMeasure { condition: "m".into() }), "{run}");
        }
        let format = StageFormat {
            conditions: vec![ConditionDef { id: "m".into(), kind: ConditionKind::Measure {
                metric: "todos".into(), run: "rg -n TODO src/main.rs".into(), direction: Direction::LowerBetter, bound: 3 } }],
            deliverables: vec![Deliverable { path: "src/main.rs".into(), conditions: vec!["m".into()] }],
            ..Default::default()
        };
        assert!(decide_stage("s1", &format).is_empty(), "counting source hits is an execution measure, not doc count");
    }

    #[test]
    fn unknown_field_in_deliverable_is_rejected() {
        let bad = r#"{"path":"src/lib.rs","conditions":[],"bogus":1}"#;
        assert!(serde_json::from_str::<Deliverable>(bad).is_err());
        let good = r#"{"path":"src/lib.rs","conditions":[]}"#;
        assert!(serde_json::from_str::<Deliverable>(good).is_ok());
    }

    #[test]
    fn ratchet_unregistered_metric_is_refused() {
        let old = Quality { metrics: [("mystery".into(), 5)].into_iter().collect(), ..Default::default() };
        let violations = ratchet_check(&old, &old, &BTreeMap::new());
        assert!(violations.contains(&RatchetViolation::UnregisteredMetric { metric: "mystery".into() }));
    }

    #[test]
    fn purify_directory_prefix_fence() {
        let touched: BTreeSet<String> =
            ["src/a.rs".into(), "src/deep/b.rs".into(), "docs/c.md".into()].into_iter().collect();
        let allowed: BTreeSet<String> = ["src/".into(), "docs/c.md".into()].into_iter().collect();
        assert!(purify(&touched, &allowed).is_ok());
        let over: BTreeSet<String> = ["srcx/a.rs".into()].into_iter().collect();
        assert_eq!(purify(&over, &allowed).unwrap_err(), vec!["srcx/a.rs".to_string()]);
    }

    #[test]
    fn runs_out_of_range_is_caught() {
        let format = StageFormat {
            conditions: vec![ConditionDef {
                id: "c-prop".into(),
                kind: ConditionKind::Property { test: "cargo test".into(), runs: 1000, seed: 1 },
            }],
            deliverables: vec![Deliverable { path: "src/lib.rs".into(), conditions: vec!["c-prop".into()] }],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(violations.contains(&Violation::RunsOutOfRange { condition: "c-prop".into(), runs: 1000 }), "{violations:?}");
        assert_eq!(violations[0].render(), "條件 c-prop 的 runs=1000 超過上限 100，證明迴圈不許無界");
    }

    #[test]
    fn purify_lists_every_overreach() {
        let touched: BTreeSet<String> = ["src/a.rs".into(), "etc/passwd".into()].into_iter().collect();
        let allowed: BTreeSet<String> = ["src/a.rs".into()].into_iter().collect();
        assert_eq!(purify(&touched, &allowed).unwrap_err(), vec!["etc/passwd".to_string()]);
        let ok: BTreeSet<String> = ["src/a.rs".into()].into_iter().collect();
        assert_eq!(purify(&ok, &allowed).unwrap(), vec!["src/a.rs".to_string()]);
    }
}

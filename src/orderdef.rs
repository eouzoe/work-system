use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionKind {
    Example {
        run: String,
    },
    Property {
        test: String,
        runs: u32,
        seed: u64,
    },
    Invariant {
        spec: String,
    },
    Trace {
        spec: String,
    },
    Measure {
        metric: String,
        run: String,
        direction: Direction,
        bound: i64,
    },
    Absence {
        pattern: String,
        paths: Vec<String>,
    },
    Manual {
        why: String,
    },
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

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum PriorityClass {
    P0,
    #[default]
    P1,
    P2,
}

impl PriorityClass {
    pub fn index(self) -> u8 {
        match self {
            PriorityClass::P0 => 0,
            PriorityClass::P1 => 1,
            PriorityClass::P2 => 2,
        }
    }
    pub fn from_index(index: u8) -> PriorityClass {
        match index {
            0 => PriorityClass::P0,
            1 => PriorityClass::P1,
            _ => PriorityClass::P2,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            PriorityClass::P0 => "P0",
            PriorityClass::P1 => "P1",
            PriorityClass::P2 => "P2",
        }
    }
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
    pub priority: Option<PriorityClass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_execution: Option<f64>,
    #[serde(default)]
    pub verify_envs: Vec<EnvDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feedback_refs: Vec<String>,
    #[serde(default)]
    pub quality_epoch: u64,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub importance: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub urgency: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cost: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flaky: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub expedite: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub freeze: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub propositions: Vec<PropositionDecl>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        rename = "orchestraRoles"
    )]
    pub orchestra_roles: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        rename = "resourceNeeds"
    )]
    pub resource_needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub research_refs: Vec<String>,
}

/// 命題密封宣告（seal v2）：by condition 宣告覆蓋域、證偽方式與殘餘風險（verdict 段必填）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PropositionDecl {
    #[serde(default)]
    pub condition: String,
    #[serde(default)]
    pub domain: Vec<String>,
    #[serde(default)]
    pub falsifiers: Vec<String>,
    #[serde(default)]
    pub residual_risk: String,
}

/// genesis 前匿名 plan/offer 板面級限額（162 roster，180 §4）：僅作失控煞車，
/// 批量迴歸（1500 段長鏈）等合法大量 plan 不受影響，限額設 100k。
pub const ANON_PLAN_OFFER_LIMIT: u64 = 100_000;

pub fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

pub fn is_false(v: &bool) -> bool {
    !*v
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
    ContractMissing { stage: String },
    ResearchRefsMissing { stage: String },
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
            Violation::ContractMissing { stage } => {
                format!(
                    "{stage} contract-first：內核路徑段缺少 formal deliverable 且無 contract 聯署豁免，拒絕建段"
                )
            }
            Violation::ResearchRefsMissing { stage } => {
                format!(
                    "{stage} 缺 research_refs（研究出處），請宣告出處 URL/路徑或 research 聯署豁免"
                )
            }
        }
    }
}

fn is_doc_count_run(run: &str) -> bool {
    let has_counter = run.split_whitespace().any(|w| {
        (w == "rg" || w == "grep")
            || (w.starts_with('-')
                && w.contains('c')
                && w.len() > 1
                && w[1..].chars().all(|c| c.is_ascii_alphabetic()))
    });
    let counters = run.contains("rg ") || run.contains("grep ");
    has_counter && counters && run.contains(".md")
}

fn check_field(condition: &str, value: &str, out: &mut Vec<Violation>) {
    if value.trim().is_empty() {
        out.push(Violation::EmptyCheck {
            condition: condition.to_string(),
        });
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
            out.push(Violation::DuplicateCondition {
                condition: cond.id.clone(),
            });
        }
        match &cond.kind {
            ConditionKind::Example { run } => check_field(&cond.id, run, &mut out),
            ConditionKind::Property { test, runs, .. } => {
                check_field(&cond.id, test, &mut out);
                if *runs == 0 {
                    out.push(Violation::EmptyCheck {
                        condition: cond.id.clone(),
                    });
                } else if *runs > 100 {
                    out.push(Violation::RunsOutOfRange {
                        condition: cond.id.clone(),
                        runs: *runs,
                    });
                }
            }
            ConditionKind::Invariant { spec } | ConditionKind::Trace { spec } => {
                check_field(&cond.id, spec, &mut out)
            }
            ConditionKind::Measure { metric, run, .. } => {
                check_field(&cond.id, metric, &mut out);
                check_field(&cond.id, run, &mut out);
                if is_doc_count_run(run) {
                    out.push(Violation::DocCountMeasure {
                        condition: cond.id.clone(),
                    });
                }
            }
            ConditionKind::Absence { pattern, paths } => {
                check_field(&cond.id, pattern, &mut out);
                if paths.is_empty() {
                    out.push(Violation::EmptyCheck {
                        condition: cond.id.clone(),
                    });
                }
            }
            ConditionKind::Manual { why } => {
                if why.trim().is_empty() {
                    out.push(Violation::ManualWithoutWhy {
                        condition: cond.id.clone(),
                    });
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
            out.push(Violation::NoExecutionCondition {
                owner: owner.to_string(),
            });
        }
    };
    for d in &format.deliverables {
        covers_execution(&format!("產物 {}", d.path), &d.conditions, &mut out);
    }
    for c in &format.change_defs {
        covers_execution(&format!("變更「{}」", c.title), &c.conditions, &mut out);
    }
    if !format.conditions.is_empty()
        && !format
            .conditions
            .iter()
            .any(|c| is_execution(&c.kind) || matches!(c.kind, ConditionKind::Absence { .. }))
    {
        out.push(Violation::NoExecutionCondition {
            owner: stage.to_string(),
        });
    }
    // 215：tech/impl 段研究出處宣告（epoch0 存量豁免；research waiver 放行）。
    if format.quality_epoch >= 1
        && matches!(
            effective_stage_kind(stage, format).as_deref(),
            Some("tech") | Some("impl")
        )
        && format.research_refs.iter().all(|r| r.trim().is_empty())
        && !waiver_covers(&format.waivers, "research")
    {
        out.push(Violation::ResearchRefsMissing {
            stage: stage.to_string(),
        });
    }
    out
}

pub fn effective_stage_kind(stage: &str, format: &StageFormat) -> Option<String> {
    if let Some(kind) = &format.stage_kind {
        let kind = kind.trim().to_lowercase();
        if !kind.is_empty() {
            return Some(kind);
        }
    }
    // 段名 fallback 只認 verdict（§3c 明示過渡雙認）；tech 僅認宣告，避免 trace 回放誤傷。
    match stage {
        "verdict" => Some("verdict".to_string()),
        _ => None,
    }
}

pub const AGE_WINDOW_SEQ: u64 = 500;

/// 品質閘引進 epoch：plan 時由 live 路徑戳記；缺省 0 = 引進前凍結段落，prove 期品質閘豁免（祖父條款）。
pub const QUALITY_EPOCH: u64 = 1;

/// 主線整合泳道核心路徑（170 §1）：命中者恆串行於 main 泳道。
pub const CORE_LANE_PREFIXES: &[&str] = &[
    "src/engine",
    "src/engine.rs",
    "src/mcp.rs",
    "Cargo.toml",
    "Cargo.lock",
];

fn touches_parent(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    match path.rfind('/') {
        Some(i) => &path[..i],
        None => "",
    }
}

/// touches 相交：前綴互含或同父目錄（170 §1 泳道圖邊定義）。
pub fn touches_intersect(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| {
        b.iter()
            .any(|y| path_intersects(x, y) || touches_parent(x) == touches_parent(y))
    })
}

/// 泳道指派（純函式）：空 touches 或命中核心路徑 → "main"；其餘以最小 touches
/// 的首元件為泳道鍵（相交 touches 必然落同鍵，天然同道）。
pub fn assign_lane(touches: &[String]) -> String {
    if touches.is_empty() {
        return "main".to_string();
    }
    for touch in touches {
        let normalized = touch.trim_end_matches('/');
        for core in CORE_LANE_PREFIXES {
            if normalized == *core
                || normalized.starts_with(&format!("{core}/"))
                || core.starts_with(&format!("{normalized}/"))
            {
                return "main".to_string();
            }
        }
    }
    let first = touches
        .iter()
        .min()
        .expect("non-empty touches checked above");
    first
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("main")
        .to_string()
}

/// 任一時刻有效 P0 段數上限（訂單層計數以段為單位，見 170 §3）。
pub const P0_ACTIVE_QUOTA: usize = 2;

/// 老化：等待窗數把有效類往上拉（上限 P1、永不產生新 P0）；effective = min(declared, max(index-windows,1))（196 §2），老化不得降級宣告值。
pub fn effective_priority(
    declared: PriorityClass,
    ready_since_seq: u64,
    current_seq: u64,
) -> PriorityClass {
    if ready_since_seq == 0 || current_seq <= ready_since_seq {
        return declared;
    }
    let windows = (current_seq - ready_since_seq) / AGE_WINDOW_SEQ;
    let shifted = declared.index().saturating_sub(windows.min(2) as u8);
    PriorityClass::from_index(declared.index().min(shifted.max(1)))
}

/// 參數行：(id, needs, declared importance, declared urgency, flaky)。0 = 未宣告（預設 2）。
pub type ParamRow = (String, Vec<String>, u8, u8, bool);

fn param_base(declared: u8) -> u8 {
    match declared {
        0 => 2,
        1..=5 => declared,
        _ => 5,
    }
}

/// 205 §3.1 priority inheritance：I/U 沿 blocking 圖傳播 max（下游傳播值拉升上游）；
/// 直接依賴數為 blocking 計數項。回傳 id → (effI, effU, direct_dependents)。
pub fn effective_params(rows: &[ParamRow]) -> BTreeMap<String, (u8, u8, usize)> {
    let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut base: BTreeMap<String, (u8, u8)> = BTreeMap::new();
    for (id, needs, i_decl, u_decl, flaky) in rows {
        let u_base = if *flaky {
            param_base(*u_decl).max(4)
        } else {
            param_base(*u_decl)
        };
        base.insert(id.clone(), (param_base(*i_decl), u_base));
        for need in needs {
            dependents.entry(need.clone()).or_default().push(id.clone());
        }
    }
    fn eff(
        id: &str,
        base: &BTreeMap<String, (u8, u8)>,
        dependents: &BTreeMap<String, Vec<String>>,
        memo: &mut BTreeMap<String, (u8, u8)>,
        visiting: &mut BTreeSet<String>,
    ) -> (u8, u8) {
        if let Some(v) = memo.get(id) {
            return *v;
        }
        let own = base.get(id).copied().unwrap_or((2, 2));
        if !visiting.insert(id.to_string()) {
            return own;
        }
        let mut out = own;
        if let Some(deps) = dependents.get(id) {
            for d in deps {
                let dv = eff(d, base, dependents, memo, visiting);
                out.0 = out.0.max(dv.0);
                out.1 = out.1.max(dv.1);
            }
        }
        visiting.remove(id);
        memo.insert(id.to_string(), out);
        out
    }
    let mut memo: BTreeMap<String, (u8, u8)> = BTreeMap::new();
    let mut out: BTreeMap<String, (u8, u8, usize)> = BTreeMap::new();
    for (id, _, _, _, _) in rows {
        let (ei, eu) = eff(id, &base, &dependents, &mut memo, &mut BTreeSet::new());
        let blocking = dependents.get(id).map(|v| v.len()).unwrap_or(0);
        out.insert(id.clone(), (ei, eu, blocking));
    }
    out
}

/// Boost expiry 惰性失效：expiry_seq=0 永不過期；seq 超過 expiry 時席位失效（196 §2）。
pub fn boost_expired(expiry_seq: u64, seq: u64) -> bool {
    expiry_seq > 0 && seq > expiry_seq
}

/// 196 §2 score：I*4 + U*2 + min(blocking,5) + min(age_windows,2)*2。
pub fn task_score(eff_i: u8, eff_u: u8, blocking: usize, age_windows: u64) -> i64 {
    eff_i as i64 * 4 + eff_u as i64 * 2 + (blocking.min(5) as i64) + (age_windows.min(2) as i64) * 2
}

/// 211 admission：expedite 進行中主線停准入；freeze 鏈與 expedite 自身不受限。
pub fn admission_allows(is_expedite: bool, is_freeze: bool, expedite_active: bool) -> bool {
    is_freeze || is_expedite || !expedite_active
}

/// expedite 1 席：全板面 expedite taken/offered 計數須為 0 才可再准入 expedite。
pub fn expedite_seat_free(active_expedite_taken: usize) -> bool {
    active_expedite_taken == 0
}

#[derive(Clone, Debug)]
pub struct ReadyRow {
    pub seat_rank: u8,
    pub score: i64,
    pub ready_since_seq: u64,
    pub order: String,
    pub stage: String,
    pub text: String,
}

/// ready 排序純函式：Boost 席位恆前列，其餘 score 降序、ready_since 升序、同序以 (order, stage) 斷平。
pub fn sort_ready_rows(rows: &mut [ReadyRow]) {
    use std::cmp::Reverse;
    rows.sort_by(|a, b| {
        (
            a.seat_rank,
            Reverse(a.score),
            a.ready_since_seq,
            &a.order,
            &a.stage,
        )
            .cmp(&(
                b.seat_rank,
                Reverse(b.score),
                b.ready_since_seq,
                &b.order,
                &b.stage,
            ))
    });
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum SystemLine {
    #[default]
    Plan,
    Engine,
    Course,
    Fullstack,
    Art,
    Him,
}

impl SystemLine {
    pub fn as_str(&self) -> &'static str {
        match self {
            SystemLine::Plan => "plan",
            SystemLine::Engine => "engine",
            SystemLine::Course => "course",
            SystemLine::Fullstack => "fullstack",
            SystemLine::Art => "art",
            SystemLine::Him => "him",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "plan" => Some(SystemLine::Plan),
            "engine" => Some(SystemLine::Engine),
            "course" => Some(SystemLine::Course),
            "fullstack" => Some(SystemLine::Fullstack),
            "art" => Some(SystemLine::Art),
            "him" => Some(SystemLine::Him),
            _ => None,
        }
    }
    pub fn required_lines() -> [SystemLine; 5] {
        [
            SystemLine::Plan,
            SystemLine::Engine,
            SystemLine::Course,
            SystemLine::Fullstack,
            SystemLine::Art,
        ]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CoveredItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub item: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OrderItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub systems: Vec<SystemLine>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParamFloor {
    #[serde(default)]
    pub importance: u8,
    #[serde(default)]
    pub urgency: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<PriorityClass>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OrderSpec {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub acceptance: Vec<CoveredItem>,
    #[serde(default)]
    pub appetite: String,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub guarantees: Vec<String>,
    #[serde(default)]
    pub items: Vec<OrderItem>,
    #[serde(default)]
    pub level: u8,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default, rename = "outOfScope")]
    pub out_of_scope: Vec<String>,
    #[serde(default)]
    pub said: Vec<String>,
    #[serde(default)]
    pub line: String,
    #[serde(default, rename = "paramFloor")]
    pub param_floor: ParamFloor,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Inherited {
    #[serde(default)]
    pub appetite: String,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub guarantees: Vec<String>,
    #[serde(default)]
    pub level: u8,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default, rename = "outOfScope")]
    pub out_of_scope: Vec<String>,
    #[serde(default)]
    pub said: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedStage {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default)]
    pub system: SystemLine,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub inherited: Inherited,
    #[serde(default)]
    pub importance: u8,
    #[serde(default)]
    pub urgency: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<PriorityClass>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default)]
    pub kinds: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ExpansionInput {
    pub order: OrderSpec,
    pub processes: BTreeMap<SystemLine, Vec<String>>,
    pub allowed_touches: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct StageTree {
    pub stages: Vec<PlannedStage>,
}

fn inherited_of(order: &OrderSpec) -> Inherited {
    Inherited {
        appetite: order.appetite.clone(),
        constraints: order.constraints.clone(),
        guarantees: order.guarantees.clone(),
        level: order.level,
        nodes: order.nodes.clone(),
        out_of_scope: order.out_of_scope.clone(),
        said: order.said.clone(),
    }
}

fn planned_stage(
    order: &OrderSpec,
    input: &ExpansionInput,
    name: &str,
    item: Option<String>,
    system: SystemLine,
    needs: Vec<String>,
    steps: Vec<String>,
) -> PlannedStage {
    PlannedStage {
        name: name.to_string(),
        item,
        system,
        needs,
        steps,
        inherited: inherited_of(order),
        importance: order.param_floor.importance,
        urgency: order.param_floor.urgency,
        priority: order.param_floor.priority,
        touches: input.allowed_touches.clone(),
        kinds: Vec::new(),
    }
}

fn him_steps(input: &ExpansionInput) -> Vec<String> {
    input
        .processes
        .get(&SystemLine::Him)
        .cloned()
        .unwrap_or_else(|| vec!["look".to_string()])
}

fn check_processes(input: &ExpansionInput) -> Result<(), crate::model::Refusal> {
    for line in SystemLine::required_lines() {
        match input.processes.get(&line) {
            Some(steps) if !steps.is_empty() => {}
            _ => {
                return Err(crate::model::Refusal::ProcessesMissing {
                    line: line.as_str().to_string(),
                });
            }
        }
    }
    Ok(())
}

fn resolve_ref(id: &str, prior_names: &BTreeSet<String>, item_ids: &BTreeSet<String>) -> String {
    if prior_names.contains(id) {
        id.to_string()
    } else if item_ids.contains(id) {
        format!("{id}-fixed")
    } else {
        format!("{id}-missing")
    }
}

fn item_pieces(
    order: &OrderSpec,
    item: &OrderItem,
    input: &ExpansionInput,
    prior_names: &BTreeSet<String>,
) -> Vec<PlannedStage> {
    let item_ids: BTreeSet<String> = order.items.iter().map(|i| i.id.clone()).collect();
    let mut out: Vec<PlannedStage> = Vec::new();
    let him = him_steps(input);
    let mut prev_name: Option<String> = None;
    for (idx, sys) in item.systems.iter().enumerate() {
        let name = format!("{}-{}", item.id, sys.as_str());
        let steps = input.processes.get(sys).cloned().unwrap_or_default();
        let needs = if idx == 0 {
            let mut ns = vec!["tech".to_string()];
            for after in &item.after {
                ns.push(resolve_ref(after, prior_names, &item_ids));
            }
            ns
        } else {
            vec![prev_name.clone().unwrap_or_else(|| "tech".to_string())]
        };
        out.push(planned_stage(
            order,
            input,
            &name,
            Some(item.id.clone()),
            *sys,
            needs,
            steps,
        ));
        prev_name = Some(name);
    }
    let last_name = prev_name.unwrap_or_else(|| "tech".to_string());
    out.push(planned_stage(
        order,
        input,
        &format!("{}-fixed", item.id),
        Some(item.id.clone()),
        SystemLine::Him,
        vec![last_name],
        him,
    ));
    out
}

fn closing_stages(
    order: &OrderSpec,
    input: &ExpansionInput,
    prior: &[PlannedStage],
) -> Vec<PlannedStage> {
    let all_names: Vec<String> = prior.iter().map(|s| s.name.clone()).collect();
    vec![
        planned_stage(
            order,
            input,
            "final-review",
            None,
            SystemLine::Him,
            all_names,
            him_steps(input),
        ),
        planned_stage(
            order,
            input,
            "settle",
            None,
            SystemLine::Plan,
            vec!["final-review".to_string()],
            input
                .processes
                .get(&SystemLine::Plan)
                .cloned()
                .unwrap_or_default(),
        ),
    ]
}

/// 225 §2 plan() 固定形：tech 開場、每 item pieces、final-review、settle。
pub fn plan_order(input: &ExpansionInput) -> Result<StageTree, crate::model::Refusal> {
    check_processes(input)?;
    coverage(&input.order)?;
    let order = &input.order;
    let mut stages: Vec<PlannedStage> = vec![planned_stage(
        order,
        input,
        "tech",
        None,
        SystemLine::Plan,
        Vec::new(),
        input
            .processes
            .get(&SystemLine::Plan)
            .cloned()
            .unwrap_or_default(),
    )];
    let mut prior: BTreeSet<String> = stages.iter().map(|s| s.name.clone()).collect();
    for item in &order.items {
        let pieces = item_pieces(order, item, input, &prior);
        for pc in pieces {
            prior.insert(pc.name.clone());
            stages.push(pc);
        }
    }
    stages.extend(closing_stages(order, input, &stages));
    Ok(StageTree { stages })
}

/// 225 §5 spawn 增量：保留既有段（去收尾），加入新 item pieces 並重算收尾。
pub fn spawn_expand(
    input: &ExpansionInput,
    existing: &[(PlannedStage, crate::transitions::TaskState)],
    item_id: &str,
) -> Result<StageTree, crate::model::Refusal> {
    check_processes(input)?;
    coverage(&input.order)?;
    for (st, state) in existing {
        if (st.name == "final-review" || st.name == "settle")
            && !matches!(
                state,
                crate::transitions::TaskState::Ready
                    | crate::transitions::TaskState::Blocked
                    | crate::transitions::TaskState::Offered
            )
        {
            return Err(crate::model::Refusal::ExpansionConflict {
                stage: st.name.clone(),
                reason: "收尾段已離開 open，拒絕增量展開".to_string(),
            });
        }
    }
    let item = input
        .order
        .items
        .iter()
        .find(|i| i.id == item_id)
        .ok_or_else(|| crate::model::Refusal::ExpansionConflict {
            stage: item_id.to_string(),
            reason: "item 不存在於工單規格".to_string(),
        })?;
    let mut stages: Vec<PlannedStage> = existing
        .iter()
        .filter(|(s, _)| s.name != "final-review" && s.name != "settle")
        .map(|(s, _)| s.clone())
        .collect();
    let mut prior: BTreeSet<String> = stages.iter().map(|s| s.name.clone()).collect();
    for pc in item_pieces(&input.order, item, input, &prior) {
        if !prior.contains(&pc.name) {
            prior.insert(pc.name.clone());
            stages.push(pc);
        }
    }
    stages.extend(closing_stages(&input.order, input, &stages));
    Ok(StageTree { stages })
}

/// 225 §4 coverage 三檢：acceptance 非空、每 AC.item 與每 after 指向既有 item。
pub fn coverage(order: &OrderSpec) -> Result<(), crate::model::Refusal> {
    let conflict = |reason: String| crate::model::Refusal::ExpansionConflict {
        stage: order.id.clone(),
        reason,
    };
    if order.acceptance.is_empty() {
        return Err(conflict("acceptance 為空".to_string()));
    }
    let item_ids: BTreeSet<String> = order.items.iter().map(|i| i.id.clone()).collect();
    for ac in &order.acceptance {
        if !item_ids.contains(&ac.item) {
            return Err(conflict(format!(
                "acceptance {} 指向不存在的 item {}",
                ac.id, ac.item
            )));
        }
    }
    for item in &order.items {
        for after in &item.after {
            if !item_ids.contains(after) {
                return Err(conflict(format!(
                    "item {} 的 after 指向不存在的 item {}",
                    item.id, after
                )));
            }
        }
    }
    Ok(())
}

/// 225 §4 拓撲序（inside 規則）：裸名為樹內依賴成環拒絕；跨單 "<oid>:<stage>" 原樣保留不入圖。
pub fn topo_order(stages: &[PlannedStage]) -> Result<Vec<PlannedStage>, crate::model::Refusal> {
    let names: BTreeSet<String> = stages.iter().map(|s| s.name.clone()).collect();
    let mut done: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<PlannedStage> = Vec::new();
    let mut remaining: Vec<PlannedStage> = stages.to_vec();
    while !remaining.is_empty() {
        let mut progressed = false;
        let mut next: Vec<PlannedStage> = Vec::new();
        for st in remaining {
            let ready = st
                .needs
                .iter()
                .filter(|n| names.contains(*n))
                .all(|n| done.contains(n.as_str()));
            if ready {
                done.insert(st.name.clone());
                out.push(st);
                progressed = true;
            } else {
                next.push(st);
            }
        }
        if !progressed {
            let stage = next.first().map(|s| s.name.clone()).unwrap_or_default();
            return Err(crate::model::Refusal::ExpansionConflict {
                stage,
                reason: "needs 成環或指向未規劃段".to_string(),
            });
        }
        remaining = next;
    }
    Ok(out)
}

/// 225 §3 weaker 十檢：回非空理由清單即拒絕（集合包含＋下限比較，outcome 文字不入判據）。
pub fn weaker(
    order: &OrderSpec,
    task: &PlannedStage,
    floor: &ParamFloor,
    allowed_touches: &[String],
) -> Vec<String> {
    let mut reasons: Vec<String> = Vec::new();
    let subset = |need: &[String], have: &[String]| need.iter().all(|n| have.contains(n));
    let inh = &task.inherited;
    if !subset(&order.said, &inh.said) {
        reasons.push("W1 said 未被段完整承接".to_string());
    }
    if !subset(&order.nodes, &inh.nodes) {
        reasons.push("W2 nodes 未被段完整承接".to_string());
    }
    if !subset(&order.guarantees, &inh.guarantees) {
        reasons.push("W3 guarantees 未被段完整承接".to_string());
    }
    if task.inherited.level < order.level {
        reasons.push("W4 level 低於工單下限".to_string());
    }
    if inh.appetite.is_empty() || inh.appetite > order.appetite {
        reasons.push("W5 appetite 超出工單期限".to_string());
    }
    if !subset(&order.constraints, &inh.constraints) {
        reasons.push("W6 constraints 未被段完整承接".to_string());
    }
    if !subset(&order.out_of_scope, &inh.out_of_scope) {
        reasons.push("W7 outOfScope 未被段完整承接".to_string());
    }
    if task.importance < floor.importance || task.urgency < floor.urgency {
        reasons.push("W8 參數低於下限".to_string());
    }
    if let Some(fp) = floor.priority
        && task.priority.is_some_and(|tp| tp.index() > fp.index())
    {
        reasons.push("W8 priority 低於下限".to_string());
    }
    if task.steps.is_empty() {
        reasons.push("W9 段無執行步驟".to_string());
    }
    if !task.kinds.is_empty()
        && !task.kinds.iter().any(|k| {
            matches!(
                k.as_str(),
                "example" | "property" | "invariant" | "trace" | "measure"
            )
        })
    {
        reasons.push("W9 無執行型 condition kind".to_string());
    }
    if task.touches.is_empty() {
        reasons.push("W10 touches 為空".to_string());
    } else if task
        .touches
        .iter()
        .any(|t| !allowed_touches.iter().any(|a| path_intersects(t, a)))
    {
        reasons.push("W10 touches 超出允許域".to_string());
    }
    reasons
}

/// OrderSpec 指紋（FingerprintMismatch 形狀比對用）：canonical JSON 的 SHA-256。
pub fn spec_fingerprint(spec: &OrderSpec) -> String {
    use sha2::Digest;
    let bytes = serde_json::to_vec(spec).unwrap_or_default();
    sha2::Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// seal v2（verdict 段, epoch>=1）：執行型 stamp 須帶 domain_coverage 與 residual_risk；
/// commit_sha 綁定與現行 HEAD 不符時視為已過期。回傳理由清單（空 = 通過）。
pub fn seal_v2_refusals(
    stage: &str,
    format: &StageFormat,
    quality: &Quality,
    current_sha: &str,
) -> Vec<String> {
    if format.quality_epoch == 0
        || effective_stage_kind(stage, format).as_deref() != Some("verdict")
    {
        return Vec::new();
    }
    let mut reasons: Vec<String> = Vec::new();
    for cid in &quality.passed {
        if let Some(stamp) = quality.evidence.get(cid) {
            if stamp.residual_risk.trim().is_empty() {
                reasons.push(format!("條件 {cid} 缺 residual_risk（命題密封必填）"));
            }
            if stamp.domain_coverage.is_empty() {
                reasons.push(format!("條件 {cid} 缺 domain_coverage"));
            }
            if !stamp.commit_sha.is_empty()
                && !current_sha.is_empty()
                && stamp.commit_sha != current_sha
            {
                reasons.push(format!("條件 {cid} seal 已過期（commit_sha 不符）"));
            }
        }
    }
    reasons
}

pub fn default_min_execution(kind: Option<&str>) -> f64 {
    match kind {
        Some("impl") => 0.5,
        Some("verdict") => 0.34,
        _ => 0.0,
    }
}

pub(crate) fn waiver_covers(waivers: &[Waiver], scope: &str) -> bool {
    waivers.iter().any(|w| {
        (w.scope == scope || w.scope == "all")
            && !w.reason.trim().is_empty()
            && !w.signed_by.trim().is_empty()
    })
}

fn path_intersects(a: &str, b: &str) -> bool {
    let a = a.trim_end_matches('/');
    let b = b.trim_end_matches('/');
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

pub const KERNEL_PATHS: &[&str] = &[
    "src/contract/",
    "src/engine/",
    "src/journal.rs",
    "src/mmaplog.rs",
    "src/snapshot.rs",
    "src/orderdef.rs",
    "src/transitions.rs",
    "formal/",
    "src/engine.rs",
    "src/intent.rs",
    "src/model.rs",
    "src/router.rs",
    "src/errors.rs",
];

pub const ADAPTER_PATHS: &[&str] = &[
    "src/main.rs",
    "src/mcp.rs",
    "src/ship.rs",
    "src/projects.rs",
    "src/lib.rs",
];

pub fn kernel_touches(touches: &[String]) -> bool {
    touches
        .iter()
        .any(|t| KERNEL_PATHS.iter().any(|k| path_intersects(t, k)))
}

pub fn has_formal_deliverable(deliverables: &[Deliverable]) -> bool {
    deliverables
        .iter()
        .any(|d| d.path == "formal" || d.path.starts_with("formal/"))
}

/// 157 §3a 純判定：矩陣宣告、條件/產物覆蓋、touches 覆蓋。
/// 僅當段類別可判定（宣告 stage_kind 或段名 verdict）時適用，舊單未宣告形狀不回溯。
pub fn decide_quality(
    stage: &str,
    format: &StageFormat,
    touches: &[String],
    touches_undeclared: bool,
) -> Vec<Violation> {
    let mut out = Vec::new();
    let Some(_kind) = effective_stage_kind(stage, format) else {
        return out;
    };
    if format.matrix.is_empty() && !waiver_covers(&format.waivers, "matrix") {
        out.push(Violation::MatrixMissing {
            stage: stage.to_string(),
        });
    }
    if !format.deliverables.is_empty() || !format.change_defs.is_empty() {
        let mut referenced: BTreeSet<&str> = BTreeSet::new();
        for d in &format.deliverables {
            referenced.extend(d.conditions.iter().map(|c| c.as_str()));
        }
        for c in &format.change_defs {
            referenced.extend(c.conditions.iter().map(|x| x.as_str()));
        }
        for cond in &format.conditions {
            if !referenced.contains(cond.id.as_str()) {
                out.push(Violation::OrphanCondition {
                    condition: cond.id.clone(),
                });
            }
        }
        if !format.matrix.is_empty() {
            let by_id: BTreeMap<&str, &ConditionKind> = format
                .conditions
                .iter()
                .map(|c| (c.id.as_str(), &c.kind))
                .collect();
            let cell_conditions: BTreeSet<&str> = format
                .matrix
                .iter()
                .filter_map(|cell| cell.condition.as_deref())
                .collect();
            for d in &format.deliverables {
                let covered_by_matrix = d
                    .conditions
                    .iter()
                    .any(|c| cell_conditions.contains(c.as_str()));
                let has_execution = d
                    .conditions
                    .iter()
                    .filter_map(|c| by_id.get(c.as_str()))
                    .any(|kind| is_execution(kind));
                if !covered_by_matrix && !has_execution {
                    out.push(Violation::DeliverableUncovered {
                        path: d.path.clone(),
                    });
                }
            }
        }
    }
    if touches.is_empty() {
        if !touches_undeclared {
            out.push(Violation::TouchesUndeclared {
                stage: stage.to_string(),
            });
        }
    } else {
        let mut targets: Vec<&str> = format
            .deliverables
            .iter()
            .map(|d| d.path.as_str())
            .collect();
        for cond in &format.conditions {
            if let ConditionKind::Absence { paths, .. } = &cond.kind {
                targets.extend(paths.iter().map(|p| p.as_str()));
            }
        }
        if !targets.is_empty() {
            for prefix in touches {
                if !targets.iter().any(|t| path_intersects(prefix, t)) {
                    out.push(Violation::TouchesUncovered {
                        prefix: prefix.clone(),
                    });
                }
            }
        }
    }
    out
}

/// 157 §3b 純判定：行為級證據比例下限（分母＝宣告的執行型條件）。
pub fn evidence_floor(
    stage: &str,
    conditions: &[ConditionDef],
    quality: &Quality,
    floor: f64,
) -> Option<crate::model::Refusal> {
    if floor <= 0.0 {
        return None;
    }
    let mut denominator = 0usize;
    let mut numerator = 0usize;
    for cond in conditions {
        if !is_execution(&cond.kind) {
            continue;
        }
        denominator += 1;
        if quality.passed.contains(&cond.id)
            && let Some(stamp) = quality.evidence.get(&cond.id)
            && stamp.origin == "visible"
            && stamp.capture
        {
            numerator += 1;
        }
    }
    if denominator == 0 {
        return None;
    }
    let ratio = numerator as f64 / denominator as f64;
    if ratio < floor {
        Some(crate::model::Refusal::EvidenceFloor {
            stage: stage.to_string(),
            got: format!("{numerator}/{denominator}"),
            floor,
        })
    } else {
        None
    }
}

pub fn contract_prove_refusal(
    stage: &str,
    quality_epoch: u64,
    is_impl: bool,
    actual_touched: &std::collections::BTreeSet<String>,
    deliverables: &[Deliverable],
    waivers: &[Waiver],
) -> Option<crate::model::Refusal> {
    if quality_epoch == 0 || !is_impl {
        return None;
    }
    let hits: Vec<&str> = actual_touched
        .iter()
        .filter(|p| KERNEL_PATHS.iter().any(|k| path_intersects(p, k)))
        .map(|p| p.as_str())
        .collect();
    if hits.is_empty() || has_formal_deliverable(deliverables) || waiver_covers(waivers, "contract")
    {
        return None;
    }
    Some(crate::model::Refusal::ContractUnfulfilled {
        stage: stage.to_string(),
        paths: hits.join(","),
    })
}

/// 157 §3c 純判定：verdict 段殘餘矩陣節門。
pub fn decide_verdict_residual(stage: &str, format: &StageFormat) -> Option<crate::model::Refusal> {
    if effective_stage_kind(stage, format).as_deref() != Some("verdict") {
        return None;
    }
    if waiver_covers(&format.waivers, "verdict") {
        return None;
    }
    let mut reasons: Vec<&str> = Vec::new();
    if format.matrix.is_empty() {
        reasons.push("matrix 為空");
    }
    if format.verify_envs.is_empty() {
        reasons.push("verify_envs 未宣告");
    }
    let has_residual_manual = format.conditions.iter().any(|cond| {
        matches!(&cond.kind, ConditionKind::Manual { why } if why.contains("殘餘")
            && format.matrix.iter().any(|cell| !cell.id.is_empty() && why.contains(&cell.id)))
    });
    if !has_residual_manual {
        reasons.push("缺少引用 matrix 格 id 的殘餘 Manual 條件");
    }
    if reasons.is_empty() {
        None
    } else {
        Some(crate::model::Refusal::VerdictResidual {
            stage: stage.to_string(),
            reasons: reasons.join("；"),
        })
    }
}

pub struct GateRow {
    pub tool: &'static str,
    pub gates: &'static [&'static str],
}

/// 157 §3e gate 覆蓋枚舉表：每個 MCP 工具必過的閘。純讀工具標 `readonly` 豁免；
/// 工具增刪/改名必須同 commit 更新本表並回答「過哪幾道閘」。
pub const GATE_MATRIX: &[GateRow] = &[
    GateRow {
        tool: "work_status",
        gates: &["readonly"],
    },
    GateRow {
        tool: "work_next",
        gates: &["readonly"],
    },
    GateRow {
        tool: "observe",
        gates: &["readonly"],
    },
    GateRow {
        tool: "work_doctor",
        gates: &["readonly"],
    },
    GateRow {
        tool: "work_intent_status",
        gates: &["readonly"],
    },
    GateRow {
        tool: "micro_list",
        gates: &["readonly"],
    },
    GateRow {
        tool: "work_init",
        gates: &["init"],
    },
    GateRow {
        tool: "work_intent_classify",
        gates: &["intent"],
    },
    GateRow {
        tool: "work_intent_import",
        gates: &["intent"],
    },
    GateRow {
        tool: "work_disposition",
        gates: &["intent"],
    },
    GateRow {
        tool: "work_member_register",
        gates: &["signature", "roster"],
    },
    GateRow {
        tool: "work_member_revoke",
        gates: &["signature", "roster"],
    },
    GateRow {
        tool: "work_member_role",
        gates: &["signature", "roster"],
    },
    GateRow {
        tool: "work_expand",
        gates: &["intent", "said", "format"],
    },
    GateRow {
        tool: "work_plan",
        gates: &["signature", "said", "format"],
    },
    GateRow {
        tool: "work_offer",
        gates: &["intent"],
    },
    GateRow {
        tool: "work_take",
        gates: &["signature", "capability"],
    },
    GateRow {
        tool: "work_prove",
        gates: &[
            "capability",
            "evidence-floor",
            "verdict-residual",
            "gate-debt",
        ],
    },
    GateRow {
        tool: "work_priority_boost",
        gates: &["said", "reason", "quota"],
    },
    GateRow {
        tool: "work_done",
        gates: &["capability", "said"],
    },
    GateRow {
        tool: "work_accept",
        gates: &["signature", "self-accept"],
    },
    GateRow {
        tool: "work_archive",
        gates: &["replay"],
    },
    GateRow {
        tool: "work_release",
        gates: &["signature", "capability"],
    },
    GateRow {
        tool: "work_retract",
        gates: &["state-guard"],
    },
    GateRow {
        tool: "work_seal",
        gates: &["signature"],
    },
    GateRow {
        tool: "work_settle",
        gates: &["signature", "capability", "said", "self-accept", "replay"],
    },
    GateRow {
        tool: "work_checkpoint",
        gates: &["snapshot"],
    },
    GateRow {
        tool: "micro_create",
        gates: &["signature", "format", "capability"],
    },
    GateRow {
        tool: "micro_done",
        gates: &["capability", "evidence-floor"],
    },
];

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domain_coverage: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub falsifiers: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub residual_risk: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit_sha: String,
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
    /// 263 MVP: runner evidence bundle bound to a contract stage.
    /// Journaled inside the quality record; replay restores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mvp_evidence: Option<crate::contract::mvp::MvpEvidenceBundle>,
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
            RatchetViolation::LostPass { id } => {
                format!("通過的條件 {id} 不見了，品質棘輪不許倒退")
            }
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
            out.push(RatchetViolation::UnregisteredMetric {
                metric: metric.clone(),
            });
            continue;
        };
        match new.metrics.get(metric) {
            None => out.push(RatchetViolation::MissingMetric {
                metric: metric.clone(),
            }),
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
        mvp_evidence: new
            .mvp_evidence
            .clone()
            .or_else(|| old.mvp_evidence.clone()),
    };
    out.evidence
        .extend(new.evidence.iter().map(|(k, v)| (k.clone(), v.clone())));
    out.metric_dirs
        .extend(new.metric_dirs.iter().map(|(k, v)| (k.clone(), *v)));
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

pub fn purify(
    touched: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
) -> Result<Vec<String>, Vec<String>> {
    let inside = |path: &str| {
        allowed
            .iter()
            .any(|a| a == path || (a.ends_with('/') && path.starts_with(a.as_str())))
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
        ConditionDef {
            id: id.into(),
            kind: ConditionKind::Example {
                run: "cargo test".into(),
            },
        }
    }

    #[test]
    fn valid_stage_passes() {
        let format = StageFormat {
            conditions: vec![example("c-test")],
            deliverables: vec![Deliverable {
                path: "src/lib.rs".into(),
                conditions: vec!["c-test".into()],
            }],
            change_defs: vec![ChangeDef {
                title: "落格式".into(),
                conditions: vec!["c-test".into()],
            }],
            ..Default::default()
        };
        assert!(decide_stage("s1", &format).is_empty());
    }

    #[test]
    fn contract_prove_refusal_covers_actual_kernel_touch() {
        let store_only = vec![Deliverable {
            path: "src/engine/store.rs".into(),
            conditions: vec!["c-test".into()],
        }];
        let with_formal = vec![
            Deliverable {
                path: "src/engine/store.rs".into(),
                conditions: vec!["c-test".into()],
            },
            Deliverable {
                path: "formal/dispatch.qnt".into(),
                conditions: vec!["c-test".into()],
            },
        ];
        let waived = vec![Waiver {
            id: "w1".into(),
            scope: "contract".into(),
            reason: "r".into(),
            signed_by: "acceptor".into(),
            at: String::new(),
        }];
        let kernel_actual: std::collections::BTreeSet<String> =
            ["src/engine/store.rs".to_string()].into_iter().collect();
        let clean_actual: std::collections::BTreeSet<String> =
            ["src/lib.rs".to_string()].into_iter().collect();

        let refusal = contract_prove_refusal("impl", 1, true, &kernel_actual, &store_only, &[]);
        assert!(
            matches!(
                refusal,
                Some(crate::model::Refusal::ContractUnfulfilled { .. })
            ),
            "kernel actual touch without formal refused: {refusal:?}"
        );
        assert!(
            contract_prove_refusal("impl", 1, true, &kernel_actual, &with_formal, &[]).is_none(),
            "formal deliverable clears"
        );
        assert!(
            contract_prove_refusal("impl", 1, true, &kernel_actual, &store_only, &waived).is_none(),
            "contract waiver clears"
        );
        assert!(
            contract_prove_refusal("impl", 0, true, &kernel_actual, &store_only, &[]).is_none(),
            "epoch0 grandfather clears"
        );
        assert!(
            contract_prove_refusal("impl", 1, false, &kernel_actual, &store_only, &[]).is_none(),
            "non-impl kind clears"
        );
        assert!(
            contract_prove_refusal("impl", 1, true, &clean_actual, &store_only, &[]).is_none(),
            "non-kernel actual touch clears"
        );
    }

    #[test]
    fn legacy_stage_without_declarations_passes() {
        assert!(decide_stage("s1", &StageFormat::default()).is_empty());
    }

    #[test]
    fn legacy_shapes_without_new_fields_still_load() {
        // 舊 checkpoint/plan JSON（無 matrix/waivers/stage_kind/min_execution/verify_envs）必須載入且預設空。
        let format: StageFormat =
            serde_json::from_str(r#"{"conditions":[],"deliverables":[],"changeDefs":[]}"#)
                .expect("legacy StageFormat JSON loads");
        assert!(
            format.matrix.is_empty() && format.waivers.is_empty() && format.stage_kind.is_none()
        );
        assert!(format.min_execution.is_none() && format.verify_envs.is_empty());
        let stamp: EvidenceStamp = serde_json::from_str(r#"{"output_sha256":"x","run_sha256":"y","exit_code":0,"origin":"visible","capture":true}"#).expect("legacy EvidenceStamp JSON loads");
        assert_eq!(stamp.env_fingerprint, "");
        let roundtrip = serde_json::to_string(&format).expect("serialize StageFormat");
        let back: StageFormat = serde_json::from_str(&roundtrip).expect("roundtrip StageFormat");
        assert_eq!(back, format);
    }

    #[test]
    fn kernel_paths_enumeration_covers_source_tree() {
        fn collect(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("read src dir") {
                let entry = entry.expect("dir entry");
                let path = entry.path();
                if path.is_dir() {
                    collect(&path, root, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(
                        path.strip_prefix(root)
                            .expect("strip root")
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        collect(&root.join("src"), root, &mut files);
        assert!(!files.is_empty());
        let listed = |p: &str| {
            KERNEL_PATHS.iter().chain(ADAPTER_PATHS.iter()).any(|e| {
                if let Some(prefix) = e.strip_suffix('/') {
                    p.starts_with(prefix)
                } else {
                    p == *e
                }
            })
        };
        for f in &files {
            assert!(listed(f), "source file not classified kernel/adapter: {f}");
        }
        for entry in KERNEL_PATHS.iter().chain(ADAPTER_PATHS.iter()) {
            let target = root.join(entry.trim_end_matches('/'));
            assert!(target.exists(), "listed path missing: {entry}");
        }
        assert!(kernel_touches(&["src/engine/store.rs".to_string()]));
        assert!(kernel_touches(&["formal/dispatch.qnt".to_string()]));
        assert!(!kernel_touches(&["src/mcp.rs".to_string()]));
        assert!(!kernel_touches(&["README.md".to_string()]));
    }

    fn quality_format(kind: &str) -> StageFormat {
        StageFormat {
            conditions: vec![
                example("c1"),
                ConditionDef {
                    id: "c-orphan".into(),
                    kind: ConditionKind::Example { run: "true".into() },
                },
            ],
            deliverables: vec![Deliverable {
                path: "src/lib.rs".into(),
                conditions: vec!["c1".into()],
            }],
            stage_kind: Some(kind.into()),
            ..Default::default()
        }
    }

    #[test]
    fn quality_matrix_missing_and_signed_waiver() {
        let format = quality_format("verdict");
        let violations = decide_quality("verdict", &format, &["src/".into()], false);
        assert!(
            violations.contains(&Violation::MatrixMissing {
                stage: "verdict".into()
            }),
            "{violations:?}"
        );
        let mut waived = format.clone();
        waived.waivers = vec![Waiver {
            id: "w1".into(),
            scope: "matrix".into(),
            reason: "單機矩陣不可得".into(),
            signed_by: "accepter-1".into(),
            at: "2026-12-14".into(),
        }];
        let violations = decide_quality("verdict", &waived, &["src/".into()], false);
        assert!(
            !violations
                .iter()
                .any(|v| matches!(v, Violation::MatrixMissing { .. })),
            "{violations:?}"
        );
        let mut unsigned = format;
        unsigned.waivers = vec![Waiver {
            id: "w1".into(),
            scope: "matrix".into(),
            reason: "理由".into(),
            signed_by: String::new(),
            at: String::new(),
        }];
        let violations = decide_quality("verdict", &unsigned, &["src/".into()], false);
        assert!(
            violations.contains(&Violation::MatrixMissing {
                stage: "verdict".into()
            }),
            "unsigned waiver counts as no waiver: {violations:?}"
        );
    }

    #[test]
    fn quality_orphan_touches_and_155_shape_red() {
        // 155 形狀：verdict 類宣告、執行型自訂條件、未宣告矩陣與 touches → 必紅（matrix + orphan + touches）。
        let format = quality_format("verdict");
        let violations = decide_quality("verdict", &format, &[], false);
        assert!(
            violations.contains(&Violation::MatrixMissing {
                stage: "verdict".into()
            }),
            "{violations:?}"
        );
        assert!(
            violations.contains(&Violation::OrphanCondition {
                condition: "c-orphan".into()
            }),
            "{violations:?}"
        );
        assert!(
            violations.contains(&Violation::TouchesUndeclared {
                stage: "verdict".into()
            }),
            "{violations:?}"
        );
        let uncovered = decide_quality("verdict", &format, &["docs/".into()], false);
        assert!(
            uncovered.contains(&Violation::TouchesUncovered {
                prefix: "docs/".into()
            }),
            "{uncovered:?}"
        );
        let declared = decide_quality("verdict", &format, &[], true);
        assert!(
            !declared
                .iter()
                .any(|v| matches!(v, Violation::TouchesUndeclared { .. })),
            "{declared:?}"
        );
    }

    #[test]
    fn lane_assignment_and_intersection() {
        assert_eq!(
            assign_lane(&[]),
            "main",
            "undeclared touches conservatively take the main lane"
        );
        assert_eq!(assign_lane(&["src/engine/prove.rs".into()]), "main");
        assert_eq!(assign_lane(&["src/mcp.rs".into()]), "main");
        assert_eq!(assign_lane(&["Cargo.toml".into()]), "main");
        assert_eq!(assign_lane(&["src/a.rs".into()]), "src");
        assert_eq!(
            assign_lane(&["docs/x.md".into(), "src/a.rs".into()]),
            "docs",
            "lane key is the smallest touches prefix's first component"
        );
        assert!(
            touches_intersect(&["src/a/".into()], &["src/b/".into()]),
            "same parent dir intersects"
        );
        assert!(
            touches_intersect(&["src/".into()], &["src/engine/".into()]),
            "prefix contains intersects"
        );
        assert!(
            !touches_intersect(&["src/a/".into()], &["docs/b/".into()]),
            "independent trees do not intersect"
        );
    }

    #[test]
    fn evidence_floor_ratio_gate() {
        let format = quality_format("impl");
        let mut quality = Quality::default();
        quality.passed.insert("c1".into());
        quality.evidence.insert(
            "c1".into(),
            EvidenceStamp {
                origin: "visible".into(),
                capture: true,
                ..Default::default()
            },
        );
        assert!(
            evidence_floor("s1", &format.conditions, &quality, 0.5).is_none(),
            "1/2 meets 0.5"
        );
        let refusal =
            evidence_floor("s1", &format.conditions, &quality, 0.75).expect("1/2 below 0.75");
        assert!(
            refusal.render().contains("未達下限"),
            "{}",
            refusal.render()
        );
        assert!(
            evidence_floor("s1", &format.conditions, &quality, 0.0).is_none(),
            "floor 0 disables"
        );
    }

    #[test]
    fn verdict_residual_gate_cases() {
        let mut format = quality_format("verdict");
        format.matrix = vec![MatrixCell {
            id: "m1".into(),
            env: "ci".into(),
            scenario: "happy".into(),
            expect: "pass".into(),
            condition: None,
        }];
        format.verify_envs = vec![EnvDecl {
            cwd_rel: "elsewhere".into(),
            engine_dir_rel: "engine2".into(),
            binary: "just".into(),
        }];
        format.conditions = vec![ConditionDef {
            id: "c-res".into(),
            kind: ConditionKind::Manual {
                why: "殘餘風險對照 m1 矩陣格的未覆蓋面".into(),
            },
        }];
        assert!(
            decide_verdict_residual("verdict", &format).is_none(),
            "residual manual citing cell passes"
        );
        format.conditions = vec![ConditionDef {
            id: "c-res".into(),
            kind: ConditionKind::Manual {
                why: "殘餘風險手述".into(),
            },
        }];
        let refusal = decide_verdict_residual("verdict", &format)
            .expect("manual without cell citation refuses");
        assert!(
            refusal.render().contains("殘餘矩陣節門"),
            "{}",
            refusal.render()
        );
    }

    #[test]
    fn manual_only_stage_is_refused_for_missing_execution() {
        let format = StageFormat {
            conditions: vec![ConditionDef {
                id: "c-manual".into(),
                kind: ConditionKind::Manual {
                    why: "需要人看".into(),
                },
            }],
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
                ConditionDef {
                    id: "c-manual".into(),
                    kind: ConditionKind::Manual {
                        why: "需要人看".into(),
                    },
                },
                ConditionDef {
                    id: "c-absent".into(),
                    kind: ConditionKind::Absence {
                        pattern: "TODO".into(),
                        paths: vec!["src".into()],
                    },
                },
            ],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(
            !violations
                .iter()
                .any(|v| matches!(v, Violation::NoExecutionCondition { .. })),
            "absence is executed evidence (in-process scan runs): {violations:?}"
        );
    }

    #[test]
    fn weak_stage_reports_every_violation() {
        let format = StageFormat {
            conditions: vec![
                ConditionDef {
                    id: "c-doc".into(),
                    kind: ConditionKind::Measure {
                        metric: "docs".into(),
                        run: "rg -c 'TODO' README.md".into(),
                        direction: Direction::LowerBetter,
                        bound: 0,
                    },
                },
                ConditionDef {
                    id: "c-manual".into(),
                    kind: ConditionKind::Manual { why: "".into() },
                },
            ],
            deliverables: vec![Deliverable {
                path: "README.md".into(),
                conditions: vec!["c-doc".into(), "c-missing".into()],
            }],
            change_defs: vec![ChangeDef {
                title: "改文件".into(),
                conditions: vec!["c-manual".into()],
            }],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        let rendered: Vec<String> = violations.iter().map(|v| v.render()).collect();
        assert!(
            rendered.iter().any(|r| r.contains("數文件行數")),
            "{rendered:?}"
        );
        assert!(
            rendered.iter().any(|r| r.contains("禁止作證據")),
            "{rendered:?}"
        );
        assert!(
            rendered
                .iter()
                .any(|r| r.contains("不存在的條件 c-missing")),
            "{rendered:?}"
        );
        assert!(
            rendered
                .iter()
                .any(|r| r.contains("人工條件 c-manual 沒寫為什麼")),
            "{rendered:?}"
        );
        assert_eq!(
            violations
                .iter()
                .filter(|v| matches!(v, Violation::NoExecutionCondition { .. }))
                .count(),
            3
        );
        assert!(
            violations.contains(&Violation::NoExecutionCondition { owner: "s1".into() }),
            "stage-level rule names the stage: {violations:?}"
        );
    }

    #[test]
    fn duplicate_and_empty_checks_are_caught() {
        let format = StageFormat {
            conditions: vec![
                example("dup"),
                ConditionDef {
                    id: "dup".into(),
                    kind: ConditionKind::Example { run: " ".into() },
                },
            ],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(violations.contains(&Violation::DuplicateCondition {
            condition: "dup".into()
        }));
        assert!(violations.contains(&Violation::EmptyCheck {
            condition: "dup".into()
        }));
    }

    #[test]
    fn ratchet_rejects_regression_and_loss() {
        let mut dirs = BTreeMap::new();
        dirs.insert("ir".to_string(), Direction::LowerBetter);
        dirs.insert("mutants-killed".to_string(), Direction::HigherBetter);
        let old = Quality {
            passed: ["a".into(), "b".into()].into_iter().collect(),
            proofs: ["p1".into()].into_iter().collect(),
            metrics: [("ir".into(), 100), ("mutants-killed".into(), 40)]
                .into_iter()
                .collect(),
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
        assert!(violations.contains(&RatchetViolation::RegressedMetric {
            metric: "ir".into(),
            old: 100,
            new: 120
        }));
        assert!(violations.contains(&RatchetViolation::MissingMetric {
            metric: "mutants-killed".into()
        }));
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
            metrics: [
                ("ir".into(), 10),
                ("mutants-killed".into(), 40),
                ("mystery".into(), 3),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let second = Quality {
            passed: ["a".into(), "b".into()].into_iter().collect(),
            proofs: ["p2".into()].into_iter().collect(),
            metrics: [
                ("ir".into(), 5),
                ("mutants-killed".into(), 35),
                ("mystery".into(), 9),
                ("extra".into(), 1),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let joined = ratchet_join(&first, &second, &dirs);
        assert_eq!(
            joined.passed,
            ["a".to_string(), "b".to_string()].into_iter().collect()
        );
        assert_eq!(
            joined.proofs,
            ["p1".to_string(), "p2".to_string()].into_iter().collect()
        );
        assert_eq!(joined.metrics.get("ir"), Some(&5));
        assert_eq!(joined.metrics.get("mutants-killed"), Some(&40));
        assert_eq!(
            joined.metrics.get("mystery"),
            Some(&3),
            "unregistered direction keeps the established value"
        );
        assert_eq!(joined.metrics.get("extra"), Some(&1));
        assert!(joined.sig.is_empty());
        let third = Quality {
            passed: ["a".into(), "c".into()].into_iter().collect(),
            metrics: [
                ("ir".into(), 7),
                ("mutants-killed".into(), 50),
                ("mystery".into(), 3),
                ("extra".into(), 1),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let violations = ratchet_check(&joined, &third, &dirs);
        assert!(violations.contains(&RatchetViolation::LostPass { id: "b".into() }));
        assert!(violations.contains(&RatchetViolation::LostProof { id: "p1".into() }));
        assert!(violations.contains(&RatchetViolation::RegressedMetric {
            metric: "ir".into(),
            old: 5,
            new: 7
        }));
    }

    #[test]
    fn condition_serde_roundtrip_all_kinds() {
        let cases = vec![
            example("a"),
            ConditionDef {
                id: "b".into(),
                kind: ConditionKind::Property {
                    test: "t.rs".into(),
                    runs: 10,
                    seed: 7,
                },
            },
            ConditionDef {
                id: "c".into(),
                kind: ConditionKind::Invariant {
                    spec: "s.qnt".into(),
                },
            },
            ConditionDef {
                id: "d".into(),
                kind: ConditionKind::Trace {
                    spec: "d.qnt".into(),
                },
            },
            ConditionDef {
                id: "e".into(),
                kind: ConditionKind::Measure {
                    metric: "ir".into(),
                    run: "divan".into(),
                    direction: Direction::LowerBetter,
                    bound: 100,
                },
            },
            ConditionDef {
                id: "f".into(),
                kind: ConditionKind::Absence {
                    pattern: "TODO".into(),
                    paths: vec!["src".into()],
                },
            },
            ConditionDef {
                id: "g".into(),
                kind: ConditionKind::Manual {
                    why: "需要人看".into(),
                },
            },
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
            (
                ConditionDef {
                    id: "a".into(),
                    kind: ConditionKind::Invariant { spec: " ".into() },
                },
                "a",
            ),
            (
                ConditionDef {
                    id: "b".into(),
                    kind: ConditionKind::Trace {
                        spec: String::new(),
                    },
                },
                "b",
            ),
            (
                ConditionDef {
                    id: "c".into(),
                    kind: ConditionKind::Property {
                        test: "t.rs".into(),
                        runs: 0,
                        seed: 1,
                    },
                },
                "c",
            ),
            (
                ConditionDef {
                    id: "d".into(),
                    kind: ConditionKind::Measure {
                        metric: "".into(),
                        run: "divan".into(),
                        direction: Direction::LowerBetter,
                        bound: 0,
                    },
                },
                "d",
            ),
            (
                ConditionDef {
                    id: "e".into(),
                    kind: ConditionKind::Absence {
                        pattern: "TODO".into(),
                        paths: vec![],
                    },
                },
                "e",
            ),
            (
                ConditionDef {
                    id: "f".into(),
                    kind: ConditionKind::Absence {
                        pattern: " ".into(),
                        paths: vec!["src".into()],
                    },
                },
                "f",
            ),
        ];
        for (cond, id) in cases {
            let format = StageFormat {
                conditions: vec![cond],
                ..Default::default()
            };
            let violations = decide_stage("s1", &format);
            assert!(
                violations.contains(&Violation::EmptyCheck {
                    condition: id.to_string()
                }),
                "{id}: {violations:?}"
            );
        }
    }

    #[test]
    fn doc_count_variants_are_caught_and_plain_grep_is_not() {
        for run in [
            "rg -c 'TODO' README.md",
            "grep -c TODO docs/x.md",
            "rg --count TODO a.md",
            "rg -nc TODO a.md",
        ] {
            let format = StageFormat {
                conditions: vec![ConditionDef {
                    id: "m".into(),
                    kind: ConditionKind::Measure {
                        metric: "docs".into(),
                        run: run.into(),
                        direction: Direction::LowerBetter,
                        bound: 0,
                    },
                }],
                ..Default::default()
            };
            assert!(
                decide_stage("s1", &format).contains(&Violation::DocCountMeasure {
                    condition: "m".into()
                }),
                "{run}"
            );
        }
        let format = StageFormat {
            conditions: vec![ConditionDef {
                id: "m".into(),
                kind: ConditionKind::Measure {
                    metric: "todos".into(),
                    run: "rg -n TODO src/main.rs".into(),
                    direction: Direction::LowerBetter,
                    bound: 3,
                },
            }],
            deliverables: vec![Deliverable {
                path: "src/main.rs".into(),
                conditions: vec!["m".into()],
            }],
            ..Default::default()
        };
        assert!(
            decide_stage("s1", &format).is_empty(),
            "counting source hits is an execution measure, not doc count"
        );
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
        let old = Quality {
            metrics: [("mystery".into(), 5)].into_iter().collect(),
            ..Default::default()
        };
        let violations = ratchet_check(&old, &old, &BTreeMap::new());
        assert!(violations.contains(&RatchetViolation::UnregisteredMetric {
            metric: "mystery".into()
        }));
    }

    #[test]
    fn purify_directory_prefix_fence() {
        let touched: BTreeSet<String> = [
            "src/a.rs".into(),
            "src/deep/b.rs".into(),
            "docs/c.md".into(),
        ]
        .into_iter()
        .collect();
        let allowed: BTreeSet<String> = ["src/".into(), "docs/c.md".into()].into_iter().collect();
        assert!(purify(&touched, &allowed).is_ok());
        let over: BTreeSet<String> = ["srcx/a.rs".into()].into_iter().collect();
        assert_eq!(
            purify(&over, &allowed).unwrap_err(),
            vec!["srcx/a.rs".to_string()]
        );
    }

    #[test]
    fn runs_out_of_range_is_caught() {
        let format = StageFormat {
            conditions: vec![ConditionDef {
                id: "c-prop".into(),
                kind: ConditionKind::Property {
                    test: "cargo test".into(),
                    runs: 1000,
                    seed: 1,
                },
            }],
            deliverables: vec![Deliverable {
                path: "src/lib.rs".into(),
                conditions: vec!["c-prop".into()],
            }],
            ..Default::default()
        };
        let violations = decide_stage("s1", &format);
        assert!(
            violations.contains(&Violation::RunsOutOfRange {
                condition: "c-prop".into(),
                runs: 1000
            }),
            "{violations:?}"
        );
        assert_eq!(
            violations[0].render(),
            "條件 c-prop 的 runs=1000 超過上限 100，證明迴圈不許無界"
        );
    }

    #[test]
    fn research_refs_lint_epoch_and_waiver() {
        let base = |epoch: u64, kind: &str| StageFormat {
            conditions: vec![ConditionDef {
                id: "c1".into(),
                kind: ConditionKind::Example { run: "true".into() },
            }],
            deliverables: vec![Deliverable {
                path: "src/lib.rs".into(),
                conditions: vec!["c1".into()],
            }],
            stage_kind: Some(kind.into()),
            quality_epoch: epoch,
            ..Default::default()
        };
        let has = |f: &StageFormat, stage: &str| {
            decide_stage(stage, f)
                .iter()
                .any(|v| matches!(v, Violation::ResearchRefsMissing { .. }))
        };
        assert!(
            has(&base(1, "tech"), "tech"),
            "tech epoch1 without refs violates"
        );
        assert!(
            has(&base(1, "impl"), "impl"),
            "impl epoch1 without refs violates"
        );
        assert!(!has(&base(0, "tech"), "tech"), "epoch0 grandfathered");
        assert!(
            !has(&base(1, "verdict"), "verdict"),
            "verdict kind not linted"
        );
        let mut filled = base(1, "impl");
        filled.research_refs = vec!["https://example.com/spec".into()];
        assert!(!has(&filled, "impl"), "one ref passes");
        let mut waived = base(1, "impl");
        waived.waivers = vec![Waiver {
            id: "w1".into(),
            scope: "research".into(),
            reason: "internal only".into(),
            signed_by: "alice".into(),
            at: String::new(),
        }];
        assert!(!has(&waived, "impl"), "research waiver passes");
    }

    #[test]
    fn purify_lists_every_overreach() {
        let touched: BTreeSet<String> = ["src/a.rs".into(), "etc/passwd".into()]
            .into_iter()
            .collect();
        let allowed: BTreeSet<String> = ["src/a.rs".into()].into_iter().collect();
        assert_eq!(
            purify(&touched, &allowed).unwrap_err(),
            vec!["etc/passwd".to_string()]
        );
        let ok: BTreeSet<String> = ["src/a.rs".into()].into_iter().collect();
        assert_eq!(purify(&ok, &allowed).unwrap(), vec!["src/a.rs".to_string()]);
    }

    fn expansion_fixture() -> ExpansionInput {
        let mut processes: BTreeMap<SystemLine, Vec<String>> = BTreeMap::new();
        processes.insert(SystemLine::Plan, vec!["echo plan".into()]);
        processes.insert(SystemLine::Engine, vec!["cargo test".into()]);
        processes.insert(SystemLine::Course, vec!["echo course".into()]);
        processes.insert(SystemLine::Fullstack, vec!["echo full".into()]);
        processes.insert(SystemLine::Art, vec!["echo art".into()]);
        ExpansionInput {
            order: OrderSpec {
                id: "179".into(),
                topic: "expand".into(),
                acceptance: vec![
                    CoveredItem {
                        id: "AC-01".into(),
                        item: "core".into(),
                    },
                    CoveredItem {
                        id: "AC-02".into(),
                        item: "docs".into(),
                    },
                ],
                appetite: "2027-01-01".into(),
                constraints: vec!["c1".into()],
                guarantees: vec!["g1".into()],
                items: vec![
                    OrderItem {
                        id: "core".into(),
                        after: vec![],
                        systems: vec![SystemLine::Engine, SystemLine::Course],
                    },
                    OrderItem {
                        id: "docs".into(),
                        after: vec!["core".into()],
                        systems: vec![SystemLine::Plan],
                    },
                ],
                level: 2,
                nodes: vec!["n1".into()],
                out_of_scope: vec!["oos".into()],
                said: vec!["aaaa0001".into()],
                line: "feature".into(),
                param_floor: ParamFloor {
                    importance: 3,
                    urgency: 2,
                    priority: Some(PriorityClass::P1),
                },
            },
            processes,
            allowed_touches: vec!["src/".into()],
        }
    }

    #[test]
    fn plan_order_golden_shape() {
        let input = expansion_fixture();
        let tree = plan_order(&input).expect("plan");
        let names: Vec<&str> = tree.stages.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "tech",
                "core-engine",
                "core-course",
                "core-fixed",
                "docs-plan",
                "docs-fixed",
                "final-review",
                "settle"
            ]
        );
        let by_name = |n: &str| {
            tree.stages
                .iter()
                .find(|s| s.name == n)
                .expect("stage")
                .clone()
        };
        assert_eq!(by_name("core-engine").needs, vec!["tech"]);
        assert_eq!(by_name("core-course").needs, vec!["core-engine"]);
        assert_eq!(by_name("core-fixed").needs, vec!["core-course"]);
        assert_eq!(
            by_name("docs-plan").needs,
            vec!["tech", "core-fixed"],
            "after resolves to item last piece"
        );
        assert_eq!(by_name("final-review").needs.len(), 6);
        assert_eq!(by_name("settle").needs, vec!["final-review"]);
        assert_eq!(by_name("core-fixed").steps, vec!["look"]);
        let sorted = topo_order(&tree.stages).expect("topo");
        assert_eq!(
            sorted.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            names
        );
    }

    #[test]
    fn plan_order_processes_missing_and_coverage() {
        let mut input = expansion_fixture();
        input.processes.remove(&SystemLine::Engine);
        assert!(matches!(
            plan_order(&input),
            Err(crate::model::Refusal::ProcessesMissing { .. })
        ));
        let mut input = expansion_fixture();
        input.order.acceptance.clear();
        assert!(matches!(
            coverage(&input.order),
            Err(crate::model::Refusal::ExpansionConflict { .. })
        ));
        let mut input = expansion_fixture();
        input.order.items[1].after = vec!["ghost".into()];
        assert!(matches!(
            coverage(&input.order),
            Err(crate::model::Refusal::ExpansionConflict { .. })
        ));
        let mut input = expansion_fixture();
        input.order.acceptance[0].item = "ghost".into();
        assert!(matches!(
            coverage(&input.order),
            Err(crate::model::Refusal::ExpansionConflict { .. })
        ));
    }

    #[test]
    fn weaker_each_check_bites() {
        let input = expansion_fixture();
        let tree = plan_order(&input).expect("plan");
        let stage = &tree.stages[1];
        assert!(
            weaker(
                &input.order,
                stage,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .is_empty(),
            "well-formed stage passes"
        );
        let mut bad = stage.clone();
        bad.inherited.said.clear();
        assert!(
            weaker(
                &input.order,
                &bad,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .iter()
            .any(|r| r.starts_with("W1")),
            "W1 bites"
        );
        let mut bad = stage.clone();
        bad.inherited.level = 1;
        assert!(
            weaker(
                &input.order,
                &bad,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .iter()
            .any(|r| r.starts_with("W4")),
            "W4 bites"
        );
        let mut bad = stage.clone();
        bad.inherited.appetite = "2028-01-01".into();
        assert!(
            weaker(
                &input.order,
                &bad,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .iter()
            .any(|r| r.starts_with("W5")),
            "W5 bites"
        );
        let mut bad = stage.clone();
        bad.importance = 1;
        assert!(
            weaker(
                &input.order,
                &bad,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .iter()
            .any(|r| r.starts_with("W8")),
            "W8 bites"
        );
        let mut bad = stage.clone();
        bad.steps.clear();
        assert!(
            weaker(
                &input.order,
                &bad,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .iter()
            .any(|r| r.starts_with("W9")),
            "W9 bites"
        );
        let mut bad = stage.clone();
        bad.touches = vec!["etc/passwd".into()];
        assert!(
            weaker(
                &input.order,
                &bad,
                &input.order.param_floor,
                &input.allowed_touches
            )
            .iter()
            .any(|r| r.starts_with("W10")),
            "W10 bites"
        );
    }

    #[test]
    fn spawn_expand_adds_item_and_guards_closing() {
        let input = expansion_fixture();
        let tree = plan_order(&input).expect("plan");
        let existing: Vec<(PlannedStage, crate::transitions::TaskState)> = tree
            .stages
            .iter()
            .map(|s| (s.clone(), crate::transitions::TaskState::Ready))
            .collect();
        let mut input2 = expansion_fixture();
        input2.order.items.push(OrderItem {
            id: "extra".into(),
            after: vec!["docs".into()],
            systems: vec![SystemLine::Art],
        });
        input2.order.acceptance.push(CoveredItem {
            id: "AC-03".into(),
            item: "extra".into(),
        });
        let grown = spawn_expand(&input2, &existing, "extra").expect("spawn");
        let names: Vec<&str> = grown.stages.iter().map(|s| s.name.as_str()).collect();
        assert!(
            names.contains(&"extra-art") && names.contains(&"extra-fixed"),
            "new item pieces added: {names:?}"
        );
        assert_eq!(
            names.iter().filter(|n| **n == "final-review").count(),
            1,
            "closing recomputed once"
        );
        let mut taken = existing.clone();
        for (s, st) in taken.iter_mut() {
            if s.name == "final-review" {
                *st = crate::transitions::TaskState::Taken;
            }
        }
        assert!(
            matches!(
                spawn_expand(&input2, &taken, "extra"),
                Err(crate::model::Refusal::ExpansionConflict { .. })
            ),
            "in-flight closing refuses spawn"
        );
    }

    #[test]
    fn topo_order_rejects_cycle() {
        let mut stages = vec![
            PlannedStage {
                name: "a".into(),
                needs: vec!["b".into()],
                ..Default::default()
            },
            PlannedStage {
                name: "b".into(),
                needs: vec!["a".into()],
                ..Default::default()
            },
        ];
        assert!(matches!(
            topo_order(&stages),
            Err(crate::model::Refusal::ExpansionConflict { .. })
        ));
        stages[1].needs = vec!["179:impl".into()];
        assert!(
            topo_order(&stages).is_ok(),
            "cross-order needs ignored by tree graph"
        );
    }
}

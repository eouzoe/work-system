use crate::transitions::{TaskState, legal_from};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const MAX_ATTEMPTS: u32 = 3;

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

fn is_default_priority(value: &crate::orderdef::PriorityClass) -> bool {
    *value == crate::orderdef::PriorityClass::P1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub at: String,
    pub attempt: u32,
    pub by: String,
    pub kind: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRecord {
    pub member: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pubkey_fp: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub revoked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub attempt: u32,
    pub changes: Vec<String>,
    pub events: Vec<Event>,
    pub id: String,
    pub line: String,
    pub needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "orderLine")]
    pub order_line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "orderTitle")]
    pub order_title: Option<String>,
    pub outcome: String,
    pub owner: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner_pubkey_fp: String,
    pub round: u32,
    pub run: String,
    pub state: TaskState,
    #[serde(default)]
    pub conditions: Vec<crate::orderdef::ConditionDef>,
    #[serde(default)]
    pub deliverables: Vec<crate::orderdef::Deliverable>,
    #[serde(default, alias = "changeDefs")]
    pub change_defs: Vec<crate::orderdef::ChangeDef>,
    #[serde(default)]
    pub said: Vec<String>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metric_dirs: BTreeMap<String, crate::orderdef::Direction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matrix: Vec<crate::orderdef::MatrixCell>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waivers: Vec<crate::orderdef::Waiver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_execution: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify_envs: Vec<crate::orderdef::EnvDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feedback_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub touches_undeclared: bool,
    #[serde(default, skip_serializing_if = "is_default_priority")]
    pub priority: crate::orderdef::PriorityClass,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub ready_since_seq: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub p0_pending: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lane_id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub lane_conflict: bool,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub quality_epoch: u64,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_zero_u8")]
    pub importance: u8,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_zero_u8")]
    pub urgency: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cost: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flaky: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub expedite: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub freeze: bool,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub boost_expiry_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boost_from: Option<crate::orderdef::PriorityClass>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub propositions: Vec<crate::orderdef::PropositionDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orchestra_roles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resource_needs: Vec<String>,
    /// 263 MVP: contract bound at plan (journal-replayed via wire).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mvp_contract: Option<crate::contract::mvp::MvpContract>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mvp_digest: String,
}

impl Task {
    pub fn new(id: &str) -> Self {
        Task {
            attempt: 0,
            changes: Vec::new(),
            events: Vec::new(),
            id: id.to_string(),
            line: String::new(),
            needs: Vec::new(),
            order_line: None,
            order_title: None,
            outcome: String::new(),
            owner: String::new(),
            owner_pubkey_fp: String::new(),
            round: 0,
            run: String::new(),
            state: TaskState::Blocked,
            conditions: Vec::new(),
            deliverables: Vec::new(),
            change_defs: Vec::new(),
            said: Vec::new(),
            touches: Vec::new(),
            quality: None,
            prev_quality: None,
            best_quality: None,
            metric_dirs: BTreeMap::new(),
            stage_kind: None,
            matrix: Vec::new(),
            waivers: Vec::new(),
            min_execution: None,
            verify_envs: Vec::new(),
            feedback_refs: Vec::new(),
            touches_undeclared: false,
            priority: crate::orderdef::PriorityClass::P1,
            ready_since_seq: 0,
            p0_pending: false,
            lane_id: String::new(),
            lane_conflict: false,
            quality_epoch: 0,
            importance: 0,
            urgency: 0,
            cost: String::new(),
            flaky: false,
            expedite: false,
            freeze: false,
            boost_expiry_seq: 0,
            boost_from: None,
            propositions: Vec::new(),
            orchestra_roles: Vec::new(),
            resource_needs: Vec::new(),
            mvp_contract: None,
            mvp_digest: String::new(),
        }
    }
    pub fn tries(&self) -> u32 {
        self.attempt.saturating_sub(self.round)
    }
    fn logged(&mut self, at: &str, by: &str, kind: &str, note: &str) {
        let attempt = self.attempt;
        self.events.push(Event {
            at: at.to_string(),
            attempt,
            by: by.to_string(),
            kind: kind.to_string(),
            note: note.to_string(),
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    StateMismatch {
        id: String,
        state: String,
        suffix: String,
    },
    FencedOwner {
        id: String,
        owner: String,
        session: String,
    },
    FencedAttempt {
        id: String,
        attempt: u32,
        given: u32,
    },
    RunMissing {
        id: String,
    },
    NoChanges {
        id: String,
    },
    RepairCauseMissing {
        id: String,
    },
    RetractState {
        stage: String,
        state: String,
    },
    RetractDependents {
        stage: String,
        dependents: String,
    },
    StageMissing {
        stage: String,
    },
    DuplicateStage {
        stage: String,
    },
    NeedsMissing {
        missing: String,
    },
    FingerprintMismatch {
        incoming: String,
        stamped: String,
    },
    UnknownCommand {
        kind: String,
    },
    UnprovenChange {
        id: String,
        change: String,
    },
    IntentRejected {
        stage: String,
    },
    IntentHeld {
        stage: String,
    },
    IntentUndo {
        stage: String,
    },
    FormatInvalid {
        stage: String,
        reasons: String,
    },
    SaidUnclassified {
        stage: String,
        said: String,
    },
    RatchetRefused {
        stage: String,
        reasons: String,
    },
    SelfAccept {
        stage: String,
        session: String,
    },
    SignatureFailed {
        stage: String,
    },
    MissingSignature {
        stage: String,
    },
    EvidenceSignature {
        stage: String,
    },
    EvidenceFloor {
        stage: String,
        got: String,
        floor: f64,
    },
    VerdictResidual {
        stage: String,
        reasons: String,
    },
    PriorityBoostRefused {
        stage: String,
        reason: String,
    },
    ContractUnfulfilled {
        stage: String,
        paths: String,
    },
    ExpediteSeatFull {
        stage: String,
    },
    MainPaused {
        stage: String,
    },
    RoleRefused {
        stage: String,
        action: String,
    },
    UnshapedNode {
        node: String,
        order: String,
    },
    ProcessesMissing {
        line: String,
    },
    ExpansionConflict {
        stage: String,
        reason: String,
    },
}

impl Refusal {
    pub fn render(&self) -> String {
        match self {
            Refusal::StateMismatch { id, state, suffix } => {
                format!("{id} 現在是 {state}，{suffix}")
            }
            Refusal::FencedOwner { id, owner, session } => {
                let who = if owner.is_empty() {
                    "沒有人".to_string()
                } else {
                    owner.clone()
                };
                format!("{id} 派給的是 {who}，不是 {session}")
            }
            Refusal::FencedAttempt { id, attempt, given } => {
                format!("{id} 現在是第 {attempt} 次，你拿的是第 {given} 次，已經收回改派")
            }
            Refusal::RunMissing { id } => format!("{id} 沒寫 run，交不了"),
            Refusal::NoChanges { id } => format!("{id} 還沒有任何通過驗證的變更，交不了"),
            Refusal::RepairCauseMissing { .. } => "修復要寫查到的原因與改了什麼".to_string(),
            Refusal::DuplicateStage { stage } => format!("{stage} 已經存在"),
            Refusal::FingerprintMismatch { incoming, stamped } => {
                format!("訂單指紋不符：這張單已開成「{stamped}」，不接受併入「{incoming}」的段")
            }
            Refusal::NeedsMissing { missing } => format!("等的段不存在：{missing}"),
            Refusal::StageMissing { stage } => format!("沒有 {stage} 這一段"),
            Refusal::RetractState { stage, state } => {
                format!("{stage} 現在是 {state}，進行中或已結案的段不能收回：先退回或等結案")
            }
            Refusal::RetractDependents { stage, dependents } => {
                format!("還有段在等 {stage}（{dependents}）：先處理依賴")
            }
            Refusal::UnknownCommand { kind } => format!("未知命令：{kind}"),
            Refusal::FormatInvalid { stage, reasons } => format!("{stage} 格式不合格：{reasons}"),
            Refusal::SaidUnclassified { stage, said } => {
                format!("{stage} 引用的 said:{said} 還沒分類，先到意圖那一側分類再建這一格")
            }
            Refusal::RatchetRefused { stage, reasons } => {
                format!("{stage} 品質棘輪不通過：{reasons}")
            }
            Refusal::SelfAccept { stage, session } => {
                format!("{stage} 是 {session} 自己做的，不能自己驗收，請換一個會話來驗")
            }
            Refusal::SignatureFailed { stage } => {
                format!("{stage} 簽名驗證失敗：送出者沒有持有註冊會話的私鑰，命令已拒絕")
            }
            Refusal::MissingSignature { stage } => {
                format!("{stage} 缺少簽名：必須由持有私鑰的會話簽署，命令已拒絕")
            }
            Refusal::EvidenceSignature { stage } => {
                format!("{stage} 品質證據簽名不符，拒絕驗收")
            }
            Refusal::EvidenceFloor { stage, got, floor } => {
                format!("{stage} 行為級證據 {got} 未達下限 {floor}，拒絕入帳")
            }
            Refusal::VerdictResidual { stage, reasons } => {
                format!("{stage} verdict 殘餘矩陣節門未過：{reasons}")
            }
            Refusal::PriorityBoostRefused { stage, reason } => {
                format!("{stage} 優先級升級被拒：{reason}")
            }
            Refusal::ContractUnfulfilled { stage, paths } => {
                format!(
                    "{stage} contract-first 未履約：實際觸及內核路徑 {paths} 但無 formal deliverable 或聯署豁免，拒絕入帳"
                )
            }
            Refusal::ExpediteSeatFull { stage } => {
                format!("{stage} expedite 席位已滿（同時至多一段加急進行中），拒絕接單")
            }
            Refusal::MainPaused { stage } => {
                format!("{stage} 主線暫停中（expedite 任務進行中），本段暫不准入")
            }
            Refusal::RoleRefused { stage, action } => {
                format!("{stage} 沒有權限執行 {action}（授權矩陣拒絕）")
            }
            Refusal::UnshapedNode { node, order } => {
                format!("節點 {node} 未形成（unshaped）：無指向 {order} 的 ordered 歷史，拒絕展開")
            }
            Refusal::ProcessesMissing { line } => {
                format!("流程線 {line} 缺 steps，拒絕展開")
            }
            Refusal::ExpansionConflict { stage, reason } => {
                format!("{stage} 展開衝突：{reason}")
            }
            Refusal::UnprovenChange { id, change } => {
                format!("{id} 變更 {change} 未經證明就不能交")
            }
            Refusal::IntentRejected { stage } => {
                format!("{stage} 的派工意圖被拒（合法性或憑證不符）")
            }
            Refusal::IntentHeld { stage } => format!("{stage} 的派工意圖被保留，等待再確認"),
            Refusal::IntentUndo { stage } => format!("{stage} 已有異常發生，需先復原再派工"),
        }
    }
}

pub type Outcome = Result<(), Refusal>;

fn mismatch(task: &Task, suffix: &str) -> Refusal {
    Refusal::StateMismatch {
        id: task.id.clone(),
        state: task.state.as_str().to_string(),
        suffix: suffix.to_string(),
    }
}

fn legal(task: &Task, command: &str, suffix: &str) -> Outcome {
    if legal_from(command).contains(&task.state) {
        Ok(())
    } else {
        Err(mismatch(task, suffix))
    }
}

fn fenced(task: &Task, session: &str, attempt: u32) -> Outcome {
    if task.owner != session {
        return Err(Refusal::FencedOwner {
            id: task.id.clone(),
            owner: task.owner.clone(),
            session: session.to_string(),
        });
    }
    if task.attempt != attempt {
        return Err(Refusal::FencedAttempt {
            id: task.id.clone(),
            attempt: task.attempt,
            given: attempt,
        });
    }
    Ok(())
}

pub fn refresh(task: &mut Task, done: &HashSet<String>) {
    let free = task.needs.iter().all(|n| done.contains(n));
    if task.state == TaskState::Blocked && free {
        task.state = TaskState::Ready;
    } else if matches!(
        task.state,
        TaskState::Ready | TaskState::Offered | TaskState::Taken
    ) && !free
    {
        task.owner = String::new();
        task.owner_pubkey_fp = String::new();
        task.state = TaskState::Blocked;
    }
}

pub fn offer(task: &mut Task, session: &str, at: &str) -> Outcome {
    legal(task, "OfferStage", "不能派")?;
    task.attempt += 1;
    task.owner = session.to_string();
    task.owner_pubkey_fp = String::new();
    task.state = TaskState::Offered;
    task.logged(at, "plan", "offer", session);
    Ok(())
}

pub fn take(task: &mut Task, session: &str, attempt: u32, at: &str) -> Outcome {
    legal(task, "TakeStage", "不能接")?;
    fenced(task, session, attempt)?;
    task.state = TaskState::Taken;
    task.logged(at, session, "take", "");
    Ok(())
}

pub fn commit(task: &mut Task, session: &str, attempt: u32, at: &str, change: &str) -> Outcome {
    legal(task, "CommitChange", "不能提交變更")?;
    fenced(task, session, attempt)?;
    task.changes.push(change.to_string());
    task.logged(at, session, "commit", change);
    Ok(())
}

pub fn hand_in(
    task: &mut Task,
    session: &str,
    attempt: u32,
    at: &str,
    changes: &[String],
) -> Outcome {
    legal(task, "HandIn", "不能交")?;
    if task.line != "him" && task.run.trim().is_empty() {
        return Err(Refusal::RunMissing {
            id: task.id.clone(),
        });
    }
    if task.changes.is_empty() || changes.is_empty() {
        return Err(Refusal::NoChanges {
            id: task.id.clone(),
        });
    }
    for change in changes {
        if !task.changes.contains(change) {
            return Err(Refusal::UnprovenChange {
                id: task.id.clone(),
                change: change.clone(),
            });
        }
    }
    fenced(task, session, attempt)?;
    task.state = TaskState::HandedIn;
    task.logged(at, session, "done", &changes.join(","));
    Ok(())
}

pub fn accept(task: &mut Task, at: &str) -> Outcome {
    legal(task, "AcceptStage", "不能驗收")?;
    task.owner = String::new();
    task.owner_pubkey_fp = String::new();
    task.state = TaskState::Merging;
    task.logged(at, "plan", "accept", "");
    Ok(())
}

pub fn merge(task: &mut Task, at: &str, commit: &str) -> Outcome {
    legal(task, "MergeStage", "不能合併")?;
    task.state = TaskState::Done;
    task.logged(at, "plan", "merge", commit);
    Ok(())
}

pub fn archive(task: &mut Task, at: &str) -> Outcome {
    legal(task, "ArchiveStage", "不能歸檔")?;
    task.state = TaskState::Archived;
    task.logged(at, "plan", "archive", "");
    Ok(())
}

fn give_back(
    task: &mut Task,
    at: &str,
    by: &str,
    kind: &str,
    reason: &str,
    drop_last_change: bool,
) {
    if drop_last_change {
        task.changes.pop();
    }
    task.owner = String::new();
    task.owner_pubkey_fp = String::new();
    if task.tries() >= MAX_ATTEMPTS {
        task.state = TaskState::Escalated;
        let note = format!(
            "{}；這一輪試了 {} 次，通知統籌規劃查原因、修好再放回",
            reason,
            task.tries()
        );
        task.logged(at, by, kind, &note);
    } else {
        task.state = TaskState::Ready;
        task.logged(at, by, kind, reason);
    }
}

pub fn reject(task: &mut Task, at: &str, reason: &str) -> Outcome {
    legal(task, "RejectStage", "不能退回")?;
    give_back(task, at, "plan", "reject", reason, true);
    Ok(())
}

pub fn merge_fail(task: &mut Task, at: &str, reason: &str) -> Outcome {
    legal(task, "FailMerge", "沒有在合併")?;
    give_back(task, at, "plan", "merge-fail", reason, true);
    Ok(())
}

pub fn repair(task: &mut Task, at: &str, cause: &str) -> Outcome {
    legal(task, "RepairStage", "沒有升級，不用修復")?;
    if cause.trim().is_empty() {
        return Err(Refusal::RepairCauseMissing {
            id: task.id.clone(),
        });
    }
    task.round = task.attempt;
    task.state = TaskState::Ready;
    task.logged(at, "plan", "repair", cause);
    Ok(())
}

pub fn release(task: &mut Task, session: &str, attempt: u32, at: &str, reason: &str) -> Outcome {
    legal(task, "ReleaseStage", "不能退件")?;
    // offered 狀態的取消（release 語意）：尚未 take、無段憑證可言，改以指派憑證驗證——
    // 受派者（owner）或派單者（"plan"）持目前 attempt 即可取消，不合者拒絕。
    let offered_cancel =
        task.state == TaskState::Offered && (session == task.owner || session == "plan");
    if offered_cancel {
        if task.attempt != attempt {
            return Err(Refusal::FencedAttempt {
                id: task.id.clone(),
                attempt: task.attempt,
                given: attempt,
            });
        }
    } else {
        fenced(task, session, attempt)?;
    }
    give_back(task, at, session, "release", reason, false);
    Ok(())
}

pub fn expire(task: &mut Task, at: &str, reason: &str) -> Outcome {
    legal(task, "ExpireStage", "沒有東西可以收回")?;
    give_back(task, at, "plan", "expire", reason, false);
    Ok(())
}

pub fn retract_refusal(task: &Task, dependents: &[String]) -> Option<Refusal> {
    if !legal_from("RetractStage").contains(&task.state) {
        return Some(Refusal::RetractState {
            stage: task.id.clone(),
            state: task.state.as_str().to_string(),
        });
    }
    if !dependents.is_empty() {
        return Some(Refusal::RetractDependents {
            stage: task.id.clone(),
            dependents: dependents.join("、"),
        });
    }
    None
}

pub fn retract(task: &mut Task, dependents: &[String], at: &str) -> Outcome {
    if let Some(r) = retract_refusal(task, dependents) {
        return Err(r);
    }
    task.owner = String::new();
    let note = dependents.join("、");
    task.logged(at, "plan", "retract", &note);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_renders_human_sentences() {
        assert_eq!(
            Refusal::StateMismatch {
                id: "s1".into(),
                state: "ready".into(),
                suffix: "不能派".into()
            }
            .render(),
            "s1 現在是 ready，不能派"
        );
        assert_eq!(
            Refusal::FencedOwner {
                id: "s1".into(),
                owner: "".into(),
                session: "sess-2".into()
            }
            .render(),
            "s1 派給的是 沒有人，不是 sess-2"
        );
        assert_eq!(
            Refusal::FencedAttempt {
                id: "s1".into(),
                attempt: 3,
                given: 1
            }
            .render(),
            "s1 現在是第 3 次，你拿的是第 1 次，已經收回改派"
        );
        assert_eq!(
            Refusal::UnknownCommand {
                kind: "Bogus".into()
            }
            .render(),
            "未知命令：Bogus"
        );
        assert_eq!(
            Refusal::RetractDependents {
                stage: "s1".into(),
                dependents: "s2".into()
            }
            .render(),
            "還有段在等 s1（s2）：先處理依賴"
        );
    }

    #[test]
    fn refusal_sentences_match_predecessor_golden() {
        let cases: Vec<(Refusal, &str)> = vec![
            (
                Refusal::RunMissing { id: "s1".into() },
                "s1 沒寫 run，交不了",
            ),
            (
                Refusal::NoChanges { id: "s1".into() },
                "s1 還沒有任何通過驗證的變更，交不了",
            ),
            (
                Refusal::RepairCauseMissing { id: "s1".into() },
                "修復要寫查到的原因與改了什麼",
            ),
            (
                Refusal::DuplicateStage { stage: "s1".into() },
                "s1 已經存在",
            ),
            (
                Refusal::FingerprintMismatch {
                    incoming: "新單".into(),
                    stamped: "舊單".into(),
                },
                "訂單指紋不符：這張單已開成「舊單」，不接受併入「新單」的段",
            ),
            (
                Refusal::NeedsMissing {
                    missing: "s0".into(),
                },
                "等的段不存在：s0",
            ),
            (
                Refusal::StageMissing { stage: "s9".into() },
                "沒有 s9 這一段",
            ),
            (
                Refusal::RetractState {
                    stage: "s1".into(),
                    state: "taken".into(),
                },
                "s1 現在是 taken，進行中或已結案的段不能收回：先退回或等結案",
            ),
        ];
        for (refusal, expected) in cases {
            assert_eq!(refusal.render(), expected);
        }
    }
}

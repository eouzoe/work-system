use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WireInput {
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "orderTitle"
    )]
    pub order_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "orderLine")]
    pub order_line: Option<String>,
    #[serde(default)]
    pub conditions: Vec<crate::orderdef::ConditionDef>,
    #[serde(default)]
    pub deliverables: Vec<crate::orderdef::Deliverable>,
    #[serde(default, rename = "changeDefs")]
    pub change_defs: Vec<crate::orderdef::ChangeDef>,
    #[serde(default)]
    pub said: Vec<String>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default)]
    pub matrix: Vec<crate::orderdef::MatrixCell>,
    #[serde(default)]
    pub waivers: Vec<crate::orderdef::Waiver>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "stageKind")]
    pub stage_kind: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "minExecution"
    )]
    pub min_execution: Option<f64>,
    #[serde(default, rename = "verifyEnvs")]
    pub verify_envs: Vec<crate::orderdef::EnvDecl>,
    #[serde(default, rename = "feedbackRefs")]
    pub feedback_refs: Vec<String>,
    #[serde(default, rename = "touchesUndeclared")]
    pub touches_undeclared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "priority")]
    pub priority: Option<crate::orderdef::PriorityClass>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "qualityEpoch"
    )]
    pub quality_epoch: Option<u64>,
    #[serde(
        default,
        rename = "intentEvent",
        skip_serializing_if = "Option::is_none"
    )]
    pub intent_event: Option<crate::intent::Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<crate::orderdef::Quality>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pubkey: String,
    #[serde(default, skip_serializing_if = "String::is_empty", rename = "pubkeyFp")]
    pub pubkey_fp: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sealed_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commitment: String,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_zero_u8")]
    pub importance: u8,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_zero_u8")]
    pub urgency: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cost: String,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_false")]
    pub flaky: bool,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_false")]
    pub expedite: bool,
    #[serde(default, skip_serializing_if = "crate::orderdef::is_false")]
    pub freeze: bool,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub expiry_seq: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub propositions: Vec<crate::orderdef::PropositionDecl>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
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
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        rename = "researchRefs"
    )]
    pub research_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub member: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<crate::orderdef::OrderSpec>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "mvpContract"
    )]
    pub mvp_contract: Option<crate::contract::mvp::MvpContract>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default)]
pub struct PlanCmd {
    pub stage: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub line: String,
    pub run: String,
    pub outcome: String,
    pub needs: Vec<String>,
    pub order_title: Option<String>,
    pub order_line: Option<String>,
    pub conditions: Vec<crate::orderdef::ConditionDef>,
    pub deliverables: Vec<crate::orderdef::Deliverable>,
    pub change_defs: Vec<crate::orderdef::ChangeDef>,
    pub said: Vec<String>,
    pub touches: Vec<String>,
    pub matrix: Vec<crate::orderdef::MatrixCell>,
    pub waivers: Vec<crate::orderdef::Waiver>,
    pub stage_kind: Option<String>,
    pub min_execution: Option<f64>,
    pub verify_envs: Vec<crate::orderdef::EnvDecl>,
    pub feedback_refs: Vec<String>,
    pub touches_undeclared: bool,
    pub priority: Option<crate::orderdef::PriorityClass>,
    pub quality_epoch: Option<u64>,
    pub importance: u8,
    pub urgency: u8,
    pub cost: String,
    pub flaky: bool,
    pub expedite: bool,
    pub freeze: bool,
    pub propositions: Vec<crate::orderdef::PropositionDecl>,
    pub orchestra_roles: Vec<String>,
    pub resource_needs: Vec<String>,
    pub research_refs: Vec<String>,
    pub mvp_contract: Option<crate::contract::mvp::MvpContract>,
}

#[derive(Clone, Debug, Default)]
pub struct MemberRegisteredCmd {
    pub member: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub pubkey_fp: String,
    pub roles: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MemberRevokedCmd {
    pub member: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct MemberRoleAssignedCmd {
    pub member: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub roles: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct OrderDeclaredCmd {
    pub spec: crate::orderdef::OrderSpec,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug)]
pub struct PriorityBoostCmd {
    pub stage: String,
    pub to_class: crate::orderdef::PriorityClass,
    pub said: Vec<String>,
    pub reason: String,
    pub expiry_seq: u64,
    pub session: String,
    pub pubkey: String,
}

#[derive(Clone, Debug)]
pub struct IntentCmd {
    pub event: Box<crate::intent::Event>,
}

#[derive(Clone, Debug, Default)]
pub struct OfferCmd {
    pub stage: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub intent: Option<crate::router::AnomalyInput>,
}

#[derive(Clone, Debug, Default)]
pub struct TakeCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub pubkey: String,
    pub sig: String,
    pub role: String,
    pub workspace: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CommitCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub change: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct RefreshCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct SealCommitCmd {
    pub stage: String,
    pub id: String,
    pub commitment: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug)]
pub struct Proven<T>(T);

impl<T> Proven<T> {
    pub(crate) fn from_proof(value: T) -> Self {
        Self(value)
    }

    pub fn value(&self) -> &T {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Prove,
    Settle,
    Idle,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Prove => "prove",
            Step::Settle => "settle",
            Step::Idle => "idle",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HandInCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub changes: Vec<Proven<String>>,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct AcceptCmd {
    pub stage: String,
    pub session: String,
    pub pubkey: String,
    pub sig: String,
    pub sealed: Vec<crate::orderdef::SealedReveal>,
}

#[derive(Clone, Debug, Default)]
pub struct MergeCmd {
    pub stage: String,
    pub commit: String,
}

#[derive(Clone, Debug, Default)]
pub struct ArchiveCmd {
    pub stage: String,
}

#[derive(Clone, Debug, Default)]
pub struct RejectCmd {
    pub stage: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct RepairCmd {
    pub stage: String,
    pub cause: String,
}

#[derive(Clone, Debug, Default)]
pub struct ReleaseCmd {
    pub stage: String,
    pub session: String,
    pub attempt: u32,
    pub reason: String,
    pub pubkey: String,
    pub sig: String,
}

#[derive(Clone, Debug, Default)]
pub struct ExpireCmd {
    pub stage: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct FailMergeCmd {
    pub stage: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct RetractCmd {
    pub stage: String,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Command {
    Plan(PlanCmd),
    Offer(OfferCmd),
    Take(TakeCmd),
    Commit(CommitCmd),
    HandIn(HandInCmd),
    Accept(AcceptCmd),
    Merge(MergeCmd),
    Archive(ArchiveCmd),
    Reject(RejectCmd),
    Repair(RepairCmd),
    Release(ReleaseCmd),
    Refresh(RefreshCmd),
    SealCommit(SealCommitCmd),
    Expire(ExpireCmd),
    FailMerge(FailMergeCmd),
    Retract(RetractCmd),
    PriorityBoost(PriorityBoostCmd),
    MemberRegistered(MemberRegisteredCmd),
    MemberRevoked(MemberRevokedCmd),
    MemberRoleAssigned(MemberRoleAssignedCmd),
    OrderDeclared(OrderDeclaredCmd),
    Intent(IntentCmd),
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
            Command::Refresh(_) => "RefreshCredential",
            Command::SealCommit(_) => "SealCondition",
            Command::Expire(_) => "ExpireStage",
            Command::FailMerge(_) => "FailMerge",
            Command::Retract(_) => "RetractStage",
            Command::PriorityBoost(_) => "PriorityBoost",
            Command::MemberRegistered(_) => "MemberRegistered",
            Command::MemberRevoked(_) => "MemberRevoked",
            Command::MemberRoleAssigned(_) => "MemberRoleAssigned",
            Command::OrderDeclared(_) => "OrderDeclared",
            Command::Intent(_) => "IntentEvent",
        }
    }
    pub fn stage(&self) -> &str {
        match self {
            Command::Plan(c) => &c.stage,
            Command::Offer(c) => &c.stage,
            Command::Take(c) => &c.stage,
            Command::Commit(c) => &c.stage,
            Command::HandIn(c) => &c.stage,
            Command::Accept(c) => &c.stage,
            Command::Merge(c) => &c.stage,
            Command::Archive(c) => &c.stage,
            Command::Reject(c) => &c.stage,
            Command::Repair(c) => &c.stage,
            Command::Release(c) => &c.stage,
            Command::Refresh(c) => &c.stage,
            Command::SealCommit(c) => &c.stage,
            Command::Expire(c) => &c.stage,
            Command::FailMerge(c) => &c.stage,
            Command::Retract(c) => &c.stage,
            Command::PriorityBoost(c) => &c.stage,
            Command::MemberRegistered(c) => &c.member,
            Command::MemberRevoked(c) => &c.member,
            Command::MemberRoleAssigned(c) => &c.member,
            Command::OrderDeclared(c) => &c.spec.id,
            Command::Intent(_) => "",
        }
    }

    pub fn gated_fields(&self) -> Option<(&str, &str, u32, &str)> {
        match self {
            Command::Commit(c) => Some((&c.stage, &c.session, c.attempt, &c.change)),
            Command::HandIn(c) => Some((
                &c.stage,
                &c.session,
                c.attempt,
                c.changes.first().map(|p| p.value().as_str()).unwrap_or(""),
            )),
            Command::Release(c) => Some((&c.stage, &c.session, c.attempt, "")),
            Command::Refresh(c) => Some((&c.stage, &c.session, c.attempt, "")),
            _ => None,
        }
    }

    pub fn to_wire(&self) -> WireInput {
        let mut wire = WireInput {
            stage: self.stage().to_string(),
            ..Default::default()
        };
        match self {
            Command::Plan(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
                wire.line = c.line.clone();
                wire.run = c.run.clone();
                wire.outcome = c.outcome.clone();
                wire.needs = c.needs.clone();
                wire.order_title = c.order_title.clone();
                wire.order_line = c.order_line.clone();
                wire.conditions = c.conditions.clone();
                wire.deliverables = c.deliverables.clone();
                wire.change_defs = c.change_defs.clone();
                wire.said = c.said.clone();
                wire.touches = c.touches.clone();
                wire.matrix = c.matrix.clone();
                wire.waivers = c.waivers.clone();
                wire.stage_kind = c.stage_kind.clone();
                wire.min_execution = c.min_execution;
                wire.verify_envs = c.verify_envs.clone();
                wire.feedback_refs = c.feedback_refs.clone();
                wire.touches_undeclared = c.touches_undeclared;
                wire.priority = c.priority;
                wire.quality_epoch = c.quality_epoch;
                wire.importance = c.importance;
                wire.urgency = c.urgency;
                wire.cost = c.cost.clone();
                wire.flaky = c.flaky;
                wire.expedite = c.expedite;
                wire.freeze = c.freeze;
                wire.propositions = c.propositions.clone();
                wire.orchestra_roles = c.orchestra_roles.clone();
                wire.resource_needs = c.resource_needs.clone();
                wire.research_refs = c.research_refs.clone();
                wire.mvp_contract = c.mvp_contract.clone();
            }
            Command::Intent(c) => wire.intent_event = Some((*c.event).clone()),
            Command::Accept(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::Offer(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::Take(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.pubkey = c.pubkey.clone();
                wire.role = c.role.clone();
                wire.workspace = c.workspace.clone();
            }
            Command::Refresh(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.pubkey = c.pubkey.clone();
            }
            Command::SealCommit(c) => {
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
                wire.sealed_id = c.id.clone();
                wire.commitment = c.commitment.clone();
            }
            Command::Commit(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.change = c.change.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::HandIn(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.pubkey = c.pubkey.clone();
                wire.change = c
                    .changes
                    .iter()
                    .map(|p| p.value().clone())
                    .collect::<Vec<_>>()
                    .join(",");
            }
            Command::Merge(c) => wire.commit = c.commit.clone(),
            Command::Reject(c) => wire.reason = c.reason.clone(),
            Command::Repair(c) => wire.cause = c.cause.clone(),
            Command::Release(c) => {
                wire.session = c.session.clone();
                wire.attempt = c.attempt;
                wire.reason = c.reason.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::Expire(c) => wire.reason = c.reason.clone(),
            Command::PriorityBoost(c) => {
                wire.priority = Some(c.to_class);
                wire.said = c.said.clone();
                wire.reason = c.reason.clone();
                wire.expiry_seq = c.expiry_seq;
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::MemberRegistered(c) => {
                wire.member = c.member.clone();
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
                wire.pubkey_fp = c.pubkey_fp.clone();
                wire.roles = c.roles.clone();
            }
            Command::MemberRevoked(c) => {
                wire.member = c.member.clone();
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::MemberRoleAssigned(c) => {
                wire.member = c.member.clone();
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
                wire.roles = c.roles.clone();
            }
            Command::OrderDeclared(c) => {
                wire.spec = Some(c.spec.clone());
                wire.session = c.session.clone();
                wire.pubkey = c.pubkey.clone();
            }
            Command::FailMerge(c) => wire.reason = c.reason.clone(),
            _ => {}
        }
        wire
    }

    pub fn from_kind_str(kind: &str, wire: WireInput) -> Option<Command> {
        Some(match kind {
            "PlanStage" => Command::Plan(PlanCmd {
                stage: wire.stage,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
                line: wire.line,
                run: wire.run,
                outcome: wire.outcome,
                needs: wire.needs,
                order_title: wire.order_title,
                order_line: wire.order_line,
                conditions: wire.conditions,
                deliverables: wire.deliverables,
                change_defs: wire.change_defs,
                said: wire.said,
                touches: wire.touches,
                matrix: wire.matrix,
                waivers: wire.waivers,
                stage_kind: wire.stage_kind,
                min_execution: wire.min_execution,
                verify_envs: wire.verify_envs,
                feedback_refs: wire.feedback_refs,
                touches_undeclared: wire.touches_undeclared,
                priority: wire.priority,
                quality_epoch: wire.quality_epoch,
                importance: wire.importance,
                urgency: wire.urgency,
                cost: wire.cost,
                flaky: wire.flaky,
                expedite: wire.expedite,
                freeze: wire.freeze,
                propositions: wire.propositions,
                orchestra_roles: wire.orchestra_roles,
                resource_needs: wire.resource_needs,
                research_refs: wire.research_refs,
                mvp_contract: wire.mvp_contract,
            }),
            "IntentEvent" => Command::Intent(IntentCmd {
                event: Box::new(wire.intent_event?),
            }),
            "OfferStage" => Command::Offer(OfferCmd {
                stage: wire.stage,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
                intent: None,
            }),
            "TakeStage" => Command::Take(TakeCmd {
                role: wire.role,
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                pubkey: wire.pubkey,
                sig: String::new(),
                workspace: wire.workspace,
            }),
            "CommitChange" => Command::Commit(CommitCmd {
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                change: wire.change,
                pubkey: wire.pubkey,
                sig: String::new(),
            }),
            "RefreshCredential" => Command::Refresh(RefreshCmd {
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                pubkey: wire.pubkey,
                sig: String::new(),
            }),
            "HandIn" => Command::HandIn(HandInCmd {
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                pubkey: wire.pubkey,
                sig: String::new(),
                changes: if wire.change.is_empty() {
                    Vec::new()
                } else {
                    wire.change
                        .split(',')
                        .map(|s| Proven::from_proof(s.to_string()))
                        .collect()
                },
            }),
            "AcceptStage" => Command::Accept(AcceptCmd {
                stage: wire.stage,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
                sealed: Vec::new(),
            }),
            "SealCondition" => Command::SealCommit(SealCommitCmd {
                stage: wire.stage,
                id: wire.sealed_id,
                commitment: wire.commitment,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
            }),
            "MergeStage" => Command::Merge(MergeCmd {
                stage: wire.stage,
                commit: wire.commit,
            }),
            "ArchiveStage" => Command::Archive(ArchiveCmd { stage: wire.stage }),
            "RejectStage" => Command::Reject(RejectCmd {
                stage: wire.stage,
                reason: wire.reason,
            }),
            "RepairStage" => Command::Repair(RepairCmd {
                stage: wire.stage,
                cause: wire.cause,
            }),
            "ReleaseStage" => Command::Release(ReleaseCmd {
                stage: wire.stage,
                session: wire.session,
                attempt: wire.attempt,
                reason: wire.reason,
                pubkey: wire.pubkey,
                sig: String::new(),
            }),
            "ExpireStage" => Command::Expire(ExpireCmd {
                stage: wire.stage,
                reason: wire.reason,
            }),
            "FailMerge" => Command::FailMerge(FailMergeCmd {
                stage: wire.stage,
                reason: wire.reason,
            }),
            "RetractStage" => Command::Retract(RetractCmd { stage: wire.stage }),
            "PriorityBoost" => Command::PriorityBoost(PriorityBoostCmd {
                stage: wire.stage,
                to_class: wire.priority.unwrap_or_default(),
                said: wire.said,
                reason: wire.reason,
                expiry_seq: wire.expiry_seq,
                session: wire.session,
                pubkey: wire.pubkey,
            }),
            "MemberRegistered" => Command::MemberRegistered(MemberRegisteredCmd {
                member: wire.member,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
                pubkey_fp: wire.pubkey_fp,
                roles: wire.roles,
            }),
            "MemberRevoked" => Command::MemberRevoked(MemberRevokedCmd {
                member: wire.member,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
            }),
            "MemberRoleAssigned" => Command::MemberRoleAssigned(MemberRoleAssignedCmd {
                member: wire.member,
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
                roles: wire.roles,
            }),
            "OrderDeclared" => Command::OrderDeclared(OrderDeclaredCmd {
                spec: wire.spec.unwrap_or_default(),
                session: wire.session,
                pubkey: wire.pubkey,
                sig: String::new(),
            }),
            _ => return None,
        })
    }
}

pub struct Job {
    pub command_id: String,
    pub command: Command,
    pub order: String,
}

impl<T: Serialize> Serialize for Proven<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.0.serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_merge_wire_roundtrip_preserves_reason_and_stage() {
        let cmd = Command::FailMerge(FailMergeCmd {
            stage: "s1".into(),
            reason: "合併衝突：src/lib.rs".into(),
        });
        assert_eq!(cmd.kind(), "FailMerge");
        let wire = cmd.to_wire();
        assert_eq!(wire.stage, "s1");
        assert_eq!(
            wire.reason, "合併衝突：src/lib.rs",
            "FailMerge 的 reason 必須進 wire，重放時才不遺失"
        );
        let back = Command::from_kind_str(cmd.kind(), wire).expect("FailMerge kind 必須能重建");
        match back {
            Command::FailMerge(c) => {
                assert_eq!(c.stage, "s1");
                assert_eq!(c.reason, "合併衝突：src/lib.rs");
            }
            other => panic!("expected FailMerge, got {}", other.kind()),
        }
    }

    #[test]
    fn intent_event_kind_str_roundtrip() {
        let event = crate::intent::Event::Classified {
            at: "2026-12-13T00:00:00.000Z".into(),
            by: "test".into(),
            reading: "讀法".into(),
            said: "aaaa0001".into(),
            verdict: crate::intent::Verdict::Links { items: vec![] },
            session: None,
        };
        let cmd = Command::Intent(IntentCmd {
            event: Box::new(event.clone()),
        });
        assert_eq!(cmd.kind(), "IntentEvent");
        let wire = cmd.to_wire();
        assert_eq!(wire.intent_event, Some(event.clone()));
        let back = Command::from_kind_str("IntentEvent", wire)
            .expect("IntentEvent kind 必須能重建，v1 重放與 CLI 路徑靠它");
        match back {
            Command::Intent(c) => assert_eq!(*c.event, event),
            other => panic!("expected Intent, got {}", other.kind()),
        }
        let missing = Command::from_kind_str("IntentEvent", WireInput::default());
        assert!(
            missing.is_none(),
            "IntentEvent 缺 intent_event 時不可偽造重建"
        );
    }

    #[test]
    fn gated_fields_exact_tuples() {
        let commit = Command::Commit(CommitCmd {
            stage: "s1".into(),
            session: "alice".into(),
            attempt: 2,
            change: "ch-1".into(),
            pubkey: "pk".into(),
            sig: "sg".into(),
        });
        assert_eq!(commit.gated_fields(), Some(("s1", "alice", 2, "ch-1")));
        let handin = Command::HandIn(HandInCmd {
            stage: "s2".into(),
            session: "bob".into(),
            attempt: 3,
            changes: vec![Proven::from_proof("p1".to_string())],
            pubkey: "pk2".into(),
            sig: "sg2".into(),
        });
        assert_eq!(handin.gated_fields(), Some(("s2", "bob", 3, "p1")));
        let release = Command::Release(ReleaseCmd {
            stage: "s3".into(),
            session: "carol".into(),
            attempt: 1,
            reason: "r".into(),
            pubkey: "pk3".into(),
            sig: "sg3".into(),
        });
        assert_eq!(release.gated_fields(), Some(("s3", "carol", 1, "")));
        let refresh = Command::Refresh(RefreshCmd {
            stage: "s4".into(),
            session: "dan".into(),
            attempt: 5,
            pubkey: "pk4".into(),
            sig: "sg4".into(),
        });
        assert_eq!(refresh.gated_fields(), Some(("s4", "dan", 5, "")));
    }

    #[test]
    fn accept_wire_roundtrip_preserves_session_pubkey() {
        let accept = Command::Accept(AcceptCmd {
            stage: "s1".into(),
            session: "judge".into(),
            pubkey: "pk-judge".into(),
            sig: "sg".into(),
            sealed: Vec::new(),
        });
        let wire = accept.to_wire();
        assert_eq!(wire.session, "judge");
        assert_eq!(wire.pubkey, "pk-judge");
        let back =
            Command::from_kind_str("AcceptStage", wire).expect("AcceptStage kind 必須能重建");
        match back {
            Command::Accept(c) => {
                assert_eq!(c.session, "judge");
                assert_eq!(c.pubkey, "pk-judge");
                assert_eq!(c.stage, "s1");
            }
            other => panic!("expected Accept, got {}", other.kind()),
        }
    }
}

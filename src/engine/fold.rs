use super::*;

#[derive(Clone, Debug)]
pub(crate) struct DedupEntry {
    pub(crate) outcome: Option<String>,
    pub(crate) stage: Option<String>,
}

pub(crate) struct OrderState {
    pub(crate) dedup: HashMap<String, DedupEntry>,
    pub(crate) dependents: HashMap<String, HashSet<String>>,
    pub(crate) settled_ids: HashSet<String>,
    pub(crate) stamp_line: Option<String>,
    pub(crate) stamp_priority: Option<crate::orderdef::PriorityClass>,
    pub(crate) stamp_title: Option<String>,
    pub(crate) stages: BTreeMap<String, Task>,
    pub(crate) version: u64,
    pub(crate) snapshot: Option<std::sync::Arc<BTreeMap<String, Task>>>,
    pub(crate) snapshot_version: u64,
    pub(crate) spec: Option<crate::orderdef::OrderSpec>,
}

impl OrderState {
    pub(crate) fn new() -> Self {
        OrderState {
            dedup: HashMap::new(),
            dependents: HashMap::new(),
            settled_ids: HashSet::new(),
            stamp_line: None,
            stamp_priority: None,
            stamp_title: None,
            stages: BTreeMap::new(),
            version: 0,
            snapshot: None,
            snapshot_version: 0,
            spec: None,
        }
    }
    pub(crate) fn rebuild_indexes(&mut self) {
        if self.stamp_priority.is_none() {
            self.stamp_priority = self.stages.values().next().map(|t| t.priority);
        }
        self.stamp_title = self.stages.values().find_map(|t| t.order_title.clone());
        self.stamp_line = self.stages.values().find_map(|t| t.order_line.clone());
        self.settled_ids = self
            .stages
            .values()
            .filter(|t| t.state.is_settled())
            .map(|t| t.id.clone())
            .collect();
        self.dependents = HashMap::new();
        for task in self.stages.values() {
            for need in &task.needs {
                self.dependents
                    .entry(need.clone())
                    .or_default()
                    .insert(task.id.clone());
            }
        }
    }
}

impl Engine {
    pub fn order_spec(&self, order: &str) -> Option<crate::orderdef::OrderSpec> {
        self.orders.get(order).and_then(|s| s.spec.clone())
    }

    pub(crate) fn stage_format_from_plan(p: &PlanCmd) -> crate::orderdef::StageFormat {
        crate::orderdef::StageFormat {
            conditions: p.conditions.clone(),
            deliverables: p.deliverables.clone(),
            change_defs: p.change_defs.clone(),
            matrix: p.matrix.clone(),
            waivers: p.waivers.clone(),
            stage_kind: p.stage_kind.clone(),
            priority: p.priority,
            min_execution: p.min_execution,
            verify_envs: p.verify_envs.clone(),
            feedback_refs: p.feedback_refs.clone(),
            quality_epoch: p.quality_epoch.unwrap_or(0),
            importance: p.importance,
            urgency: p.urgency,
            cost: p.cost.clone(),
            flaky: p.flaky,
            expedite: p.expedite,
            freeze: p.freeze,
            propositions: p.propositions.clone(),
            orchestra_roles: p.orchestra_roles.clone(),
            resource_needs: p.resource_needs.clone(),
            research_refs: p.research_refs.clone(),
        }
    }

    pub(crate) fn settle_inplace(state: &mut OrderState, id: &str) {
        let settled = state.stages[id].state.is_settled();
        if settled {
            state.settled_ids.insert(id.to_string());
        } else {
            state.settled_ids.remove(id);
        }
        let deps: Vec<String> = state
            .dependents
            .get(id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        for dep_id in deps {
            if dep_id == id {
                continue;
            }
            let settled_ref = &state.settled_ids;
            if let Some(dep) = state.stages.get_mut(&dep_id) {
                refresh(dep, settled_ref);
            }
        }
    }

    pub(crate) fn apply_fold(
        state: &mut OrderState,
        command: &Command,
        at: &str,
        seq: u64,
    ) -> Result<(), Refusal> {
        let stage = command.stage().to_string();
        macro_rules! move_task {
            ($f:expr) => {{
                {
                    let task =
                        state
                            .stages
                            .get_mut(&stage)
                            .ok_or_else(|| Refusal::StageMissing {
                                stage: stage.clone(),
                            })?;
                    $f(task)?;
                }
                Self::settle_inplace(state, &stage);
                Ok(())
            }};
        }
        match command {
            Command::Plan(p) => {
                if state.stages.contains_key(&stage) {
                    return Err(Refusal::DuplicateStage {
                        stage: stage.clone(),
                    });
                }
                if let (Some(in_title), Some(st)) = (&p.order_title, &state.stamp_title)
                    && in_title != st
                {
                    return Err(Refusal::FingerprintMismatch {
                        incoming: in_title.clone(),
                        stamped: st.clone(),
                    });
                }
                if let (Some(in_line), Some(sl)) = (&p.order_line, &state.stamp_line)
                    && in_line != sl
                {
                    return Err(Refusal::FingerprintMismatch {
                        incoming: in_line.clone(),
                        stamped: sl.clone(),
                    });
                }
                let missing: Vec<String> = p
                    .needs
                    .iter()
                    .filter(|n| !state.stages.contains_key(*n))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    return Err(Refusal::NeedsMissing {
                        missing: missing.join("、"),
                    });
                }
                let format = Self::stage_format_from_plan(p);
                let violations = crate::orderdef::decide_stage(&stage, &format);
                if !violations.is_empty() {
                    return Err(Refusal::FormatInvalid {
                        stage: stage.clone(),
                        reasons: violations
                            .iter()
                            .map(|v| v.render())
                            .collect::<Vec<_>>()
                            .join("；"),
                    });
                }
                let mut task = Task::new(&stage);
                task.conditions = p.conditions.clone();
                task.deliverables = p.deliverables.clone();
                task.change_defs = p.change_defs.clone();
                task.said = p.said.clone();
                task.touches = p.touches.clone();
                task.stage_kind = p.stage_kind.clone();
                task.matrix = p.matrix.clone();
                task.waivers = p.waivers.clone();
                task.min_execution = p.min_execution;
                task.verify_envs = p.verify_envs.clone();
                task.feedback_refs = p.feedback_refs.clone();
                task.touches_undeclared = p.touches_undeclared;
                if p.priority.is_some() && state.stamp_priority.is_none() {
                    state.stamp_priority = p.priority;
                }
                task.priority = p.priority.or(state.stamp_priority).unwrap_or_default();
                task.importance = p.importance;
                task.urgency = p.urgency;
                task.cost = p.cost.clone();
                task.flaky = p.flaky;
                task.expedite = p.expedite;
                task.freeze = p.freeze;
                task.propositions = p.propositions.clone();
                task.orchestra_roles = p.orchestra_roles.clone();
                task.resource_needs = p.resource_needs.clone();
                task.mvp_contract = p.mvp_contract.clone();
                task.mvp_digest = match &p.mvp_contract {
                    Some(c) => crate::contract::mvp::contract_digest(c),
                    None => String::new(),
                };
                task.lane_id = crate::orderdef::assign_lane(&p.touches);
                task.quality_epoch = p.quality_epoch.unwrap_or(0);
                task.line = p.line.clone();
                task.run = p.run.clone();
                task.outcome = p.outcome.clone();
                task.needs = p.needs.clone();
                task.order_title = p.order_title.clone().or_else(|| state.stamp_title.clone());
                task.order_line = p.order_line.clone().or_else(|| state.stamp_line.clone());
                refresh(&mut task, &state.settled_ids);
                if task.state.is_settled() {
                    state.settled_ids.insert(stage.clone());
                }
                if state.stamp_title.is_none() {
                    state.stamp_title = p.order_title.clone();
                }
                if state.stamp_line.is_none() {
                    state.stamp_line = p.order_line.clone();
                }
                for need in &p.needs {
                    state
                        .dependents
                        .entry(need.clone())
                        .or_default()
                        .insert(stage.clone());
                }
                state.stages.insert(stage, task);
                Ok(())
            }
            Command::Offer(c) => {
                let fp = c.pubkey.clone();
                move_task!(|t: &mut Task| offer(t, &c.session, at))?;
                if !fp.is_empty()
                    && let Some(t) = state.stages.get_mut(&stage)
                {
                    t.owner_pubkey_fp = fp;
                }
                Ok(())
            }
            Command::Take(c) => {
                let fp = c.pubkey.clone();
                move_task!(|t: &mut Task| take(t, &c.session, c.attempt, at))?;
                if !fp.is_empty()
                    && let Some(t) = state.stages.get_mut(&stage)
                {
                    t.owner_pubkey_fp = fp;
                }
                Ok(())
            }
            Command::Refresh(_) => Ok(()),
            Command::SealCommit(_) => Ok(()),
            Command::Commit(c) => {
                move_task!(|t: &mut Task| commit(t, &c.session, c.attempt, at, &c.change))
            }
            Command::HandIn(c) => {
                let proven: Vec<String> = c.changes.iter().map(|p| p.value().clone()).collect();
                move_task!(|t: &mut Task| hand_in(t, &c.session, c.attempt, at, &proven))
            }
            Command::Accept(_) => move_task!(|t: &mut Task| accept(t, at)),
            Command::Merge(c) => move_task!(|t: &mut Task| merge(t, at, &c.commit)),
            Command::Archive(_) => move_task!(|t: &mut Task| archive(t, at)),
            Command::Reject(c) => move_task!(|t: &mut Task| reject(t, at, &c.reason)),
            Command::Repair(c) => move_task!(|t: &mut Task| repair(t, at, &c.cause)),
            Command::Release(c) => {
                move_task!(|t: &mut Task| release(t, &c.session, c.attempt, at, &c.reason))
            }
            Command::Expire(c) => move_task!(|t: &mut Task| expire(t, at, &c.reason)),
            Command::FailMerge(c) => move_task!(|t: &mut Task| merge_fail(t, at, &c.reason)),
            Command::PriorityBoost(c) => move_task!(|t: &mut Task| {
                if t.state != crate::transitions::TaskState::Ready {
                    return Err(Refusal::StateMismatch {
                        id: t.id.clone(),
                        state: t.state.as_str().to_string(),
                        suffix: "優先級升級只適用 ready 段（不搶佔運行中段）".to_string(),
                    });
                }
                let expired = crate::orderdef::boost_expired(t.boost_expiry_seq, seq);
                let current = if expired {
                    t.boost_from.unwrap_or(t.priority)
                } else {
                    t.priority
                };
                if c.to_class.index() >= current.index() {
                    return Err(Refusal::PriorityBoostRefused {
                        stage: t.id.clone(),
                        reason: "目標類未高於現行有效類（降級請走 release/重 plan）".to_string(),
                    });
                }
                if t.boost_from.is_none() || expired {
                    t.boost_from = Some(current);
                }
                t.priority = c.to_class;
                t.boost_expiry_seq = c.expiry_seq;
                Ok(())
            }),
            Command::MemberRegistered(_)
            | Command::MemberRevoked(_)
            | Command::MemberRoleAssigned(_)
            | Command::OrderDeclared(_) => Ok(()),
            Command::Intent(_) => Err(Refusal::UnknownCommand {
                kind: "IntentEvent".to_string(),
            }),
            Command::Retract(_) => {
                let task =
                    state
                        .stages
                        .get(&stage)
                        .cloned()
                        .ok_or_else(|| Refusal::StageMissing {
                            stage: stage.clone(),
                        })?;
                let dependents: Vec<String> = state
                    .stages
                    .values()
                    .filter(|t| t.id != stage && t.needs.contains(&stage))
                    .map(|t| t.id.clone())
                    .collect();
                if let Some(r) = retract_refusal(&task, &dependents) {
                    return Err(r);
                }
                state.settled_ids.remove(&stage);
                for need in &task.needs.clone() {
                    if let Some(set) = state.dependents.get_mut(need) {
                        set.remove(&stage);
                    }
                }
                let affected: Vec<String> = state
                    .dependents
                    .get(&stage)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                state.dependents.remove(&stage);
                state.stages.remove(&stage);
                for dep_id in affected {
                    let settled_ref = &state.settled_ids;
                    if let Some(dep) = state.stages.get_mut(&dep_id) {
                        refresh(dep, settled_ref);
                    }
                }
                Ok(())
            }
        }
    }
}

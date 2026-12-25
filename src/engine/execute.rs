use super::*;

impl Engine {
    pub(crate) fn execute_job(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if let Some(e) = &self.broken {
            return Err(e.clone());
        }
        let at = now_iso();
        if let Command::Intent(c) = &job.command {
            let mut event = (*c.event).clone();
            match &mut event {
                crate::intent::Event::Advanced { at: t, .. }
                | crate::intent::Event::Classified { at: t, .. }
                | crate::intent::Event::Needs { at: t, .. }
                | crate::intent::Event::DispositionSet { at: t, .. } => {
                    if t.is_empty() {
                        *t = at.clone();
                    }
                }
            }
            if let Err(refusal) = crate::intent::decide(&self.intent, &event) {
                return Ok(Some(refusal.render()));
            }
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "intent".to_string(),
                order: String::new(),
                kind: "IntentEvent".to_string(),
                command_id: job.command_id.clone(),
                at: at.clone(),
                input: None,
                outcome: Some("ok".to_string()),
                stage: String::new(),
                digest: String::new(),
                payload: None,
                intent_event: Some(event.clone()),
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(
                serde_json::to_string(&line)
                    .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
            );
            self.since_checkpoint += 1;
            crate::intent::evolve(&mut self.intent, &event);
            return Ok(None);
        }
        if let Some(reason) = self.verify_command_signature(job)? {
            return Ok(Some(reason));
        }
        if matches!(
            job.command,
            Command::MemberRegistered(_)
                | Command::MemberRevoked(_)
                | Command::MemberRoleAssigned(_)
        ) {
            if let Some(reason) = self.gate_roster_command(job)? {
                return Ok(Some(reason));
            }
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "roster".to_string(),
                order: String::new(),
                kind: job.command.kind().to_string(),
                command_id: job.command_id.clone(),
                at: at.clone(),
                input: Some(job.command.to_wire()),
                outcome: Some("ok".to_string()),
                stage: job.command.stage().to_string(),
                digest: String::new(),
                payload: None,
                intent_event: None,
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(
                serde_json::to_string(&line)
                    .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
            );
            self.since_checkpoint += 1;
            self.apply_roster(&job.command);
            return Ok(None);
        }
        if let Command::OrderDeclared(c) = &job.command {
            if c.spec.id.is_empty() || c.spec.id != job.order {
                let refusal = Refusal::FormatInvalid {
                    stage: c.spec.id.clone(),
                    reasons: "OrderSpec.id 須非空且與 job order 一致".to_string(),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
            if let Some(stamped) = self.order_state(&job.order).spec.clone()
                && stamped != c.spec
            {
                let refusal = Refusal::FingerprintMismatch {
                    incoming: crate::orderdef::spec_fingerprint(&c.spec),
                    stamped: crate::orderdef::spec_fingerprint(&stamped),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "order_declared".to_string(),
                order: job.order.clone(),
                kind: job.command.kind().to_string(),
                command_id: job.command_id.clone(),
                at: at.clone(),
                input: Some(job.command.to_wire()),
                outcome: Some("ok".to_string()),
                stage: String::new(),
                digest: String::new(),
                payload: None,
                intent_event: None,
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(
                serde_json::to_string(&line)
                    .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
            );
            self.since_checkpoint += 1;
            let state = self.order_state(&job.order);
            state.spec = Some(c.spec.clone());
            state.version += 1;
            return Ok(None);
        }
        let gated = matches!(
            job.command,
            Command::Commit(_) | Command::HandIn(_) | Command::Release(_) | Command::Refresh(_)
        );
        {
            let state = self.order_state(&job.order);
            if let Some(prev) = state.dedup.get(&job.command_id) {
                return Ok(prev.outcome.clone());
            }
        }
        if let Command::SealCommit(c) = &job.command {
            let valid_commitment =
                c.commitment.len() == 64 && c.commitment.bytes().all(|b| b.is_ascii_hexdigit());
            if c.id.trim().is_empty() || !valid_commitment || c.session.is_empty() {
                let refusal = Refusal::FormatInvalid {
                    stage: c.stage.clone(),
                    reasons: "密封承諾格式不符".to_string(),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
            let judge_fp = self
                .sessions
                .get(&c.session)
                .cloned()
                .unwrap_or_else(|| c.pubkey.clone());
            self.next_seq();
            let mut line = journal_line_sparse(
                2,
                self.seq,
                &self.last_hash.clone(),
                "sealed_commit",
                &job.order,
                &c.id,
                &judge_fp,
                "",
                &c.stage,
                &c.commitment,
            )?;
            line.hash = record_hash(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(
                serde_json::to_string(&line)
                    .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
            );
            self.since_checkpoint += 1;
            self.sealed.insert(
                (job.order.clone(), c.stage.clone(), c.id.clone()),
                crate::orderdef::SealedCommit {
                    id: c.id.clone(),
                    commitment: c.commitment.clone(),
                    judge_fp,
                    executed: false,
                },
            );
            let state = self.order_state(&job.order);
            state.dedup.insert(
                job.command_id.clone(),
                DedupEntry {
                    outcome: None,
                    stage: Some(c.stage.clone()),
                },
            );
            return Ok(None);
        }
        if let Some(reason) = self.gate_capability(job, &at)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_offer_intent(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_plan_said(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_priority_boost(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_expedite_take(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_roster_board(job)? {
            return Ok(Some(reason));
        }
        if let Command::Take(c) = &job.command {
            let board = self.board(&job.order);
            if let Some(t) = board.get(&c.stage)
                && !t.orchestra_roles.is_empty()
                && !t.orchestra_roles.iter().any(|r| r == &c.role)
            {
                let refusal = Refusal::FormatInvalid {
                    stage: c.stage.clone(),
                    reasons: format!(
                        "orchestra 角色未宣告（宣告角色：{}），請以宣告角色接單",
                        t.orchestra_roles.join(",")
                    ),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
        }
        if let Some(reason) = self.gate_plan_quality(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_accept_and_archive(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_mvp_plan(job)? {
            return Ok(Some(reason));
        }
        if let Some(reason) = self.gate_mvp_bound(job)? {
            return Ok(Some(reason));
        }
        let mut take_baseline: Option<BTreeMap<String, crate::snapshot::ManifestEntry>> = None;
        let mut take_root_override: Option<PathBuf> = None;
        let mut stale_baseline_seq: Option<u64> = None;
        if matches!(job.command, Command::Take(_)) {
            let take_stage_name = job.command.stage().to_string();
            if let Command::Take(c) = &job.command {
                let root = match c.workspace.as_deref() {
                    Some(ws) => {
                        let trimmed = ws.trim();
                        let path = PathBuf::from(trimmed);
                        if trimmed.is_empty() || !path.is_absolute() {
                            let reason =
                                format!("段 {take_stage_name} workspace 必須是絕對路徑：{ws:?}");
                            let state = self.order_state(&job.order);
                            state.dedup.insert(
                                job.command_id.clone(),
                                DedupEntry {
                                    outcome: Some(reason.clone()),
                                    stage: Some(job.command.stage().to_string()),
                                },
                            );
                            return Ok(Some(reason));
                        }
                        path
                    }
                    None => self.workspace_root(),
                };
                take_root_override = Some(root);
            }
            let (touches, stage_state): (Vec<String>, Option<crate::transitions::TaskState>) = {
                let board = self.board(&job.order);
                match board.get(&take_stage_name) {
                    Some(t) => (t.touches.clone(), Some(t.state)),
                    None => (Vec::new(), None),
                }
            };
            {
                let board = self.board(&job.order);
                if let Some(t) = board.get(&take_stage_name)
                    && t.quality_epoch >= 1
                    && crate::orderdef::effective_stage_kind(
                        &take_stage_name,
                        &crate::orderdef::StageFormat {
                            stage_kind: t.stage_kind.clone(),
                            ..Default::default()
                        },
                    )
                    .is_some()
                    && crate::orderdef::kernel_touches(&t.touches)
                    && !crate::orderdef::has_formal_deliverable(&t.deliverables)
                    && !crate::orderdef::waiver_covers(&t.waivers, "contract")
                {
                    let reason = format!(
                        "段 {take_stage_name} contract-first 拒絕接單：內核路徑 {} 無 formal deliverable 且無 contract 聯署豁免",
                        t.touches.join(",")
                    );
                    let state = self.order_state(&job.order);
                    state.dedup.insert(
                        job.command_id.clone(),
                        DedupEntry {
                            outcome: Some(reason.clone()),
                            stage: Some(job.command.stage().to_string()),
                        },
                    );
                    return Ok(Some(reason));
                }
            }
            {
                let board = self.board(&job.order);
                let taker = match &job.command {
                    Command::Take(c) => c.session.clone(),
                    _ => String::new(),
                };
                let verdict_kind = |stage_name: &str, kind: &Option<String>| {
                    crate::orderdef::effective_stage_kind(
                        stage_name,
                        &crate::orderdef::StageFormat {
                            stage_kind: kind.clone(),
                            ..Default::default()
                        },
                    )
                    .as_deref()
                        == Some("verdict")
                };
                let is_verdict = board
                    .get(&take_stage_name)
                    .map(|t| verdict_kind(&take_stage_name, &t.stage_kind))
                    .unwrap_or(false);
                if is_verdict && !taker.is_empty() {
                    let impl_authors: Vec<String> = board
                        .values()
                        .filter(|o| o.id != take_stage_name)
                        .filter(|o| {
                            crate::orderdef::effective_stage_kind(
                                &o.id,
                                &crate::orderdef::StageFormat {
                                    stage_kind: o.stage_kind.clone(),
                                    ..Default::default()
                                },
                            )
                            .as_deref()
                                == Some("impl")
                        })
                        .filter_map(|o| {
                            self.capabilities
                                .get(&format!("{}:{}", job.order, o.id))
                                .map(|c| c.payload.session.clone())
                        })
                        .collect();
                    if impl_authors.iter().any(|a| a == &taker) {
                        let reason = format!(
                            "段 {take_stage_name} verdict 執行者不得為 impl 作者（裁判換人）：{taker}"
                        );
                        let state = self.order_state(&job.order);
                        state.dedup.insert(
                            job.command_id.clone(),
                            DedupEntry {
                                outcome: Some(reason.clone()),
                                stage: Some(job.command.stage().to_string()),
                            },
                        );
                        return Ok(Some(reason));
                    }
                }
            }
            if !touches.is_empty() {
                let root = take_root_override
                    .clone()
                    .unwrap_or_else(|| self.workspace_root());
                match crate::snapshot::scan_fenced(&root, &BTreeMap::new(), &self.dir.join("blobs"))
                {
                    Ok(outcome) => {
                        if let Some(existing) = self
                            .baselines
                            .get(&(job.order.clone(), take_stage_name.clone()))
                        {
                            if stage_state == Some(crate::transitions::TaskState::Taken) {
                                // 基線屬進行中 taken：越權變更仍拒絕（fail-closed 不鬆動）。
                                let diff = crate::snapshot::touched(existing, &outcome.manifest);
                                let allowed: std::collections::BTreeSet<String> =
                                    touches.iter().cloned().collect();
                                if let Err(over) = crate::orderdef::purify(&diff, &allowed) {
                                    let reason = format!(
                                        "段 {take_stage_name} 淨化基線覆寫拒絕：未處理的越權變更 {}（基線不覆寫）",
                                        over.join("、")
                                    );
                                    let state = self.order_state(&job.order);
                                    state.dedup.insert(
                                        job.command_id.clone(),
                                        DedupEntry {
                                            outcome: Some(reason.clone()),
                                            stage: Some(job.command.stage().to_string()),
                                        },
                                    );
                                    return Ok(Some(reason));
                                }
                            } else {
                                // 基線屬已結束 attempt 的殘留（段不在 taken）：不拒絕，
                                // 稍後以 baseline_replaced 事件顯式取代（防 wedge 兜底）。
                                stale_baseline_seq = Some(
                                    self.baseline_seqs
                                        .get(&(job.order.clone(), take_stage_name.clone()))
                                        .copied()
                                        .unwrap_or(0),
                                );
                            }
                        }
                        take_baseline = Some(outcome.manifest);
                    }
                    Err(e) => {
                        let reason = format!(
                            "段 {take_stage_name} 淨化基線掃描失敗：{e}，拒絕接單（圍欄基線缺席不繼續）"
                        );
                        let state = self.order_state(&job.order);
                        state.dedup.insert(
                            job.command_id.clone(),
                            DedupEntry {
                                outcome: Some(reason.clone()),
                                stage: Some(job.command.stage().to_string()),
                            },
                        );
                        return Ok(Some(reason));
                    }
                }
            }
        }
        let pre_ready_state = self
            .orders
            .get(&job.order)
            .and_then(|s| s.stages.get(job.command.stage()))
            .map(|t| t.state);
        let fold_result = {
            let fold_seq = self.seq;
            let state = self.order_state(&job.order);
            Self::apply_fold(state, &job.command, &at, fold_seq)
        };
        if let Err(refusal) = fold_result {
            let rendered = refusal.render();
            let state = self.order_state(&job.order);
            state.dedup.insert(
                job.command_id.clone(),
                DedupEntry {
                    outcome: Some(rendered.clone()),
                    stage: Some(job.command.stage().to_string()),
                },
            );
            self.maybe_gate_debt(&job.order.clone(), &refusal);
            return Ok(Some(rendered));
        }
        {
            let stage_name = job.command.stage().to_string();
            let now_ready = self
                .orders
                .get(&job.order)
                .and_then(|s| s.stages.get(&stage_name))
                .map(|t| t.state)
                == Some(crate::transitions::TaskState::Ready);
            if now_ready
                && pre_ready_state != Some(crate::transitions::TaskState::Ready)
                && let Some(state) = self.orders.get_mut(&job.order)
                && let Some(task) = state.stages.get_mut(&stage_name)
            {
                task.ready_since_seq = self.seq + 1;
            }
        }
        if let Command::Plan(pc) = &job.command {
            let saids = pc.said.clone();
            self.mark_said_ordered(&saids);
            // 祖父戳記：live 路徑一律戳當前 QUALITY_EPOCH（歷史 journal 重放不經此處保持 0）。
            if let Some(state) = self.orders.get_mut(&job.order)
                && let Some(task) = state.stages.get_mut(&pc.stage)
            {
                task.quality_epoch = crate::orderdef::QUALITY_EPOCH;
            }
        }
        if matches!(job.command, Command::Release(_)) {
            // 基線隨憑證生滅：release 離開 taken（含 offered 取消）即作廢基線，
            // 下一次 take 重新快照，不留舊 attempt 殘留（防 wedge）。
            let release_stage = job.command.stage().to_string();
            self.baselines
                .remove(&(job.order.clone(), release_stage.clone()));
            self.baseline_seqs
                .remove(&(job.order.clone(), release_stage.clone()));
            self.baseline_roots
                .remove(&(job.order.clone(), release_stage));
        }
        if matches!(job.command, Command::Take(_) | Command::Refresh(_)) {
            let take_stage = job.command.stage().to_string();
            let (take_session, take_attempt, take_pubkey) = match &job.command {
                Command::Take(c) => (c.session.clone(), c.attempt, c.pubkey.clone()),
                Command::Refresh(c) => (c.session.clone(), c.attempt, c.pubkey.clone()),
                _ => unreachable!("mint block runs only for Take and Refresh"),
            };
            let take_fp = self
                .sessions
                .get(&take_session)
                .cloned()
                .unwrap_or(take_pubkey);
            if let Some(old_baseline_seq) = stale_baseline_seq {
                self.next_seq();
                let mut replaced = JournalLine {
                    v: 3,
                    seq: self.seq,
                    prev: self.last_hash.clone(),
                    hash: String::new(),
                    typ: "baseline_replaced".to_string(),
                    order: job.order.clone(),
                    kind: "stale_baseline".to_string(),
                    command_id: job.command_id.clone(),
                    at: at.clone(),
                    input: None,
                    outcome: Some(format!(
                        "舊基線 seq {old_baseline_seq} 由本段 take 取代：段不在 taken 狀態，舊基線屬已結束 attempt"
                    )),
                    stage: take_stage.clone(),
                    digest: old_baseline_seq.to_string(),
                    payload: None,
                    intent_event: None,
                    quality: None,
                    epoch: self.epoch,
                };
                replaced.hash = self.hash_for(&replaced);
                self.last_hash = replaced.hash.clone();
                self.pending.push(
                    serde_json::to_string(&replaced)
                        .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
                );
                self.since_checkpoint += 1;
            }
            let mut minted = self.mint_capability(
                &job.order,
                &take_stage,
                &take_session,
                take_attempt,
                &at,
                &take_fp,
            );
            if matches!(job.command, Command::Refresh(_)) {
                minted
                    .consumed
                    .insert(format!("RefreshCredential:{}", job.command_id));
            }
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "credential".to_string(),
                order: job.order.clone(),
                kind: String::new(),
                command_id: String::new(),
                at: String::new(),
                input: None,
                outcome: None,
                stage: take_stage.clone(),
                digest: minted.digest.clone(),
                payload: Some(minted.payload.clone()),
                intent_event: None,
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            self.pending.push(
                serde_json::to_string(&line)
                    .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
            );
            self.since_checkpoint += 1;
            self.capabilities
                .insert(format!("{}:{}", job.order, take_stage.clone()), minted);
            if let Command::Take(c) = &job.command
                && c.workspace.is_some()
            {
                let root = take_root_override
                    .clone()
                    .unwrap_or_else(|| self.workspace_root());
                self.baseline_roots
                    .insert((job.order.clone(), take_stage.clone()), root);
            }
            if let Some(manifest) = take_baseline {
                self.baselines
                    .insert((job.order.clone(), take_stage.clone()), manifest);
                self.baseline_seqs
                    .insert((job.order.clone(), take_stage.clone()), self.seq);
            }
        }
        if matches!(job.command, Command::Take(_)) {
            let take_stage_name = job.command.stage().to_string();
            let take_order = job.order.clone();
            self.register_lane_conflict(&take_order, &take_stage_name);
        }
        self.next_seq();
        let mut wire_input = job.command.to_wire();
        if matches!(job.command, Command::Plan(_)) {
            wire_input.quality_epoch = Some(crate::orderdef::QUALITY_EPOCH);
        }
        let mut line = JournalLine {
            v: 3,
            seq: self.seq,
            prev: self.last_hash.clone(),
            hash: String::new(),
            typ: "command".to_string(),
            order: job.order.clone(),
            kind: job.command.kind().to_string(),
            command_id: job.command_id.clone(),
            at: at.clone(),
            input: Some(wire_input),
            outcome: Some("ok".to_string()),
            stage: String::new(),
            digest: String::new(),
            payload: None,
            intent_event: None,
            quality: None,
            epoch: self.epoch,
        };
        line.hash = self.hash_for(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(
            serde_json::to_string(&line)
                .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
        );
        self.since_checkpoint += 1;
        if gated {
            let (gstage, gchanges): (&str, Vec<String>) = match &job.command {
                Command::Commit(c) => (&c.stage, vec![c.change.clone()]),
                Command::HandIn(c) => (
                    &c.stage,
                    c.changes.iter().map(|p| p.value().clone()).collect(),
                ),
                Command::Release(_) => (job.command.stage(), vec![String::new()]),
                _ => (job.command.stage(), Vec::new()),
            };
            let key = format!("{}:{}", job.order, gstage);
            if let Some(cap) = self.capabilities.get_mut(&key) {
                for gc in gchanges {
                    cap.consumed
                        .insert(format!("{}:{}", job.command.kind(), gc));
                }
            }
        }
        if matches!(job.command, Command::PriorityBoost(_)) {
            let boost_stage = job.command.stage().to_string();
            let boost_order = job.order.clone();
            self.apply_p0_quota(&boost_order, &boost_stage);
        }
        if matches!(
            job.command,
            Command::Archive(_) | Command::Release(_) | Command::Expire(_)
        ) {
            self.promote_pending_p0();
        }
        if matches!(job.command, Command::Archive(_)) {
            let archived_stage = job.command.stage().to_string();
            let outcome_text = self
                .board(&job.order)
                .get(&archived_stage)
                .map(|t| t.outcome.clone())
                .unwrap_or_default();
            self.settle_gate_debts_referenced(&outcome_text);
            let state = self.order_state(&job.order);
            state.dedup.retain(|_, e| {
                !(e.outcome.is_some() && e.stage.as_deref() == Some(archived_stage.as_str()))
            });
        }
        let state = self.order_state(&job.order);
        state.version += 1;
        state.dedup.insert(
            job.command_id.clone(),
            DedupEntry {
                outcome: None,
                stage: Some(job.command.stage().to_string()),
            },
        );
        Ok(None)
    }

    pub(crate) fn maybe_gate_debt(&mut self, order: &str, refusal: &Refusal) {
        let (fingerprint, stage_name) = match refusal {
            Refusal::SaidUnclassified { stage, said } => {
                (format!("said-unclassified:{said}"), stage.clone())
            }
            Refusal::FormatInvalid { stage, .. } => ("format-invalid".to_string(), stage.clone()),
            Refusal::SelfAccept { stage, .. } => ("self-accept".to_string(), stage.clone()),
            Refusal::NeedsMissing { .. } => ("needs-missing".to_string(), String::new()),
            _ => return,
        };
        if self
            .gate_debts
            .iter()
            .any(|d| d.order == order && d.fingerprint == fingerprint && !d.settled)
        {
            return;
        }
        self.next_seq();
        let id = format!("debt-{}-{fingerprint}", self.seq);
        let mut line = JournalLine {
            v: 3,
            seq: self.seq,
            prev: self.last_hash.clone(),
            hash: String::new(),
            typ: "gate_debt".to_string(),
            order: order.to_string(),
            kind: fingerprint.clone(),
            command_id: String::new(),
            at: now_iso(),
            input: None,
            outcome: Some(refusal.render()),
            stage: stage_name,
            digest: id.clone(),
            payload: None,
            intent_event: None,
            quality: None,
            epoch: self.epoch,
        };
        line.hash = self.hash_for(&line);
        self.last_hash = line.hash.clone();
        if let Ok(text) = serde_json::to_string(&line) {
            self.pending.push(text);
            self.since_checkpoint += 1;
        }
        self.gate_debts.push(crate::orderdef::GateDebt {
            id,
            order: order.to_string(),
            fingerprint,
            seq: self.seq,
            reason: refusal.render(),
            settled: false,
        });
    }

    pub(crate) fn settle_gate_debts_referenced(&mut self, outcome: &str) {
        let targets: Vec<String> = self
            .gate_debts
            .iter()
            .filter(|d| !d.settled && outcome.contains(&d.id))
            .map(|d| d.id.clone())
            .collect();
        for id in targets {
            let Some(idx) = self
                .gate_debts
                .iter()
                .position(|d| d.id == id && !d.settled)
            else {
                continue;
            };
            let debt_order = self.gate_debts[idx].order.clone();
            self.gate_debts[idx].settled = true;
            self.next_seq();
            let mut line = JournalLine {
                v: 3,
                seq: self.seq,
                prev: self.last_hash.clone(),
                hash: String::new(),
                typ: "gate_debt_settled".to_string(),
                order: debt_order,
                kind: String::new(),
                command_id: String::new(),
                at: now_iso(),
                input: None,
                outcome: Some("settled by verdict outcome reference".to_string()),
                stage: String::new(),
                digest: id.clone(),
                payload: None,
                intent_event: None,
                quality: None,
                epoch: self.epoch,
            };
            line.hash = self.hash_for(&line);
            self.last_hash = line.hash.clone();
            if let Ok(text) = serde_json::to_string(&line) {
                self.pending.push(text);
                self.since_checkpoint += 1;
            }
        }
    }

    pub(crate) fn mark_said_ordered(&mut self, saids: &[String]) {
        for said in saids {
            let Some(nodes) = self.intent.classified.get(said).cloned() else {
                continue;
            };
            for nid in nodes {
                if let Some(node) = self.intent.nodes.get_mut(&nid) {
                    node.disposition = Some(crate::intent::Disposition::Ordered);
                    node.disposition_reason = None;
                }
            }
        }
    }

    fn active_p0_count(&self) -> usize {
        self.orders
            .values()
            .flat_map(|s| s.stages.values())
            .filter(|t| {
                t.priority == crate::orderdef::PriorityClass::P0
                    && !t.p0_pending
                    && !t.state.is_settled()
            })
            .count()
    }

    pub(crate) fn apply_p0_quota(&mut self, order: &str, stage: &str) {
        let is_p0 = self
            .orders
            .get(order)
            .and_then(|s| s.stages.get(stage))
            .map(|t| t.priority == crate::orderdef::PriorityClass::P0 && !t.p0_pending)
            .unwrap_or(false);
        if !is_p0 || self.active_p0_count() <= crate::orderdef::P0_ACTIVE_QUOTA {
            return;
        }
        if let Some(state) = self.orders.get_mut(order) {
            if let Some(task) = state.stages.get_mut(stage) {
                task.priority = crate::orderdef::PriorityClass::P1;
                task.p0_pending = true;
            }
            state.version += 1;
        }
    }

    pub(crate) fn promote_pending_p0(&mut self) {
        loop {
            if self.active_p0_count() >= crate::orderdef::P0_ACTIVE_QUOTA {
                break;
            }
            let candidate = self
                .orders
                .iter()
                .flat_map(|(oid, s)| {
                    s.stages
                        .values()
                        .filter(|t| t.p0_pending && !t.state.is_settled())
                        .map(move |t| (t.ready_since_seq, oid.clone(), t.id.clone()))
                })
                .min();
            let Some((_, oid, sid)) = candidate else {
                break;
            };
            if let Some(state) = self.orders.get_mut(&oid)
                && let Some(task) = state.stages.get_mut(&sid)
            {
                task.priority = crate::orderdef::PriorityClass::P0;
                task.p0_pending = false;
                state.version += 1;
            } else {
                break;
            }
        }
    }

    pub(crate) fn register_lane_conflict(&mut self, order: &str, stage: &str) {
        let Some(my_touches) = self
            .orders
            .get(order)
            .and_then(|s| s.stages.get(stage))
            .map(|t| t.touches.clone())
        else {
            return;
        };
        let conflict = self.orders.iter().any(|(oid, s)| {
            s.stages.values().any(|t| {
                !(oid == order && t.id == stage)
                    && t.state == crate::transitions::TaskState::Taken
                    && crate::orderdef::touches_intersect(&my_touches, &t.touches)
            })
        });
        if conflict
            && let Some(state) = self.orders.get_mut(order)
            && let Some(task) = state.stages.get_mut(stage)
        {
            task.lane_conflict = true;
        }
    }

    pub fn apply_intent(
        &mut self,
        event: crate::intent::Event,
    ) -> Result<Option<String>, KernelError> {
        self.send(Job {
            command_id: Self::next_command_id(),
            command: Command::Intent(IntentCmd {
                event: Box::new(event),
            }),
            order: String::new(),
        })
    }

    pub fn intent_state(&self) -> crate::intent::State {
        self.intent.clone()
    }

    pub fn mint_proven(&self, change: String) -> Proven<String> {
        Proven::from_proof(change)
    }

    pub fn done_stage(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        let (session, attempt, change, saids) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => {
                    let Some(change) = t.changes.last().cloned() else {
                        return Ok(Some(
                            Refusal::NoChanges {
                                id: stage.to_string(),
                            }
                            .render(),
                        ));
                    };
                    (t.owner.clone(), t.attempt, change, t.said.clone())
                }
                None => {
                    return Ok(Some(
                        Refusal::StageMissing {
                            stage: stage.to_string(),
                        }
                        .render(),
                    ));
                }
            }
        };
        // §3e 首列缺口：work_done 不得繞過 said gate 直接交件。
        for said in &saids {
            if !self.intent.classified.contains_key(said) {
                return Ok(Some(
                    Refusal::SaidUnclassified {
                        stage: stage.to_string(),
                        said: said.clone(),
                    }
                    .render(),
                ));
            }
        }
        let command_id = Self::next_command_id();
        let mut command = Command::HandIn(HandInCmd {
            stage: stage.to_string(),
            session: session.clone(),
            attempt,
            changes: vec![Proven::from_proof(change)],
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(&session, &command_id, order, &mut command);
        self.send(Job {
            command_id,
            command,
            order: order.to_string(),
        })
    }

    pub fn settle(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.settle_as(order, stage, "")
    }

    pub fn settle_as(
        &mut self,
        order: &str,
        stage: &str,
        session: &str,
    ) -> Result<Option<String>, KernelError> {
        use crate::transitions::TaskState;
        if session.is_empty() {
            return Ok(Some(
                Refusal::MissingSignature {
                    stage: stage.to_string(),
                }
                .render(),
            ));
        }
        let Some(seed) = self.session_seed(session) else {
            return Ok(Some(
                Refusal::MissingSignature {
                    stage: stage.to_string(),
                }
                .render(),
            ));
        };
        let fp = ed25519_pubkey_hex_from_seed(&seed);
        match self.sessions.get(session) {
            Some(registered) if registered != &fp => {
                return Ok(Some(
                    Refusal::SignatureFailed {
                        stage: stage.to_string(),
                    }
                    .render(),
                ));
            }
            Some(_) => {}
            None => self.register_session(session, &fp)?,
        }
        let steps: [(TaskState, Command); 3] = [
            (
                TaskState::HandedIn,
                Command::Accept(AcceptCmd {
                    stage: stage.to_string(),
                    session: session.to_string(),
                    pubkey: String::new(),
                    sig: String::new(),
                    sealed: Vec::new(),
                }),
            ),
            (
                TaskState::Merging,
                Command::Merge(MergeCmd {
                    stage: stage.to_string(),
                    commit: "engine-merge".to_string(),
                }),
            ),
            (
                TaskState::Done,
                Command::Archive(ArchiveCmd {
                    stage: stage.to_string(),
                }),
            ),
        ];
        for (needed, mut cmd) in steps {
            let current = self.board(order).get(stage).map(|t| t.state);
            if current == Some(needed) {
                let command_id = Self::next_command_id();
                if matches!(cmd, Command::Accept(_)) {
                    self.sign_with_session_seed(session, &command_id, order, &mut cmd);
                }
                let reply = self.send(Job {
                    command_id,
                    command: cmd,
                    order: order.to_string(),
                })?;
                if reply.is_some() {
                    return Ok(reply);
                }
            }
        }
        match self.board(order).get(stage).map(|t| t.state) {
            Some(TaskState::Archived) => Ok(None),
            Some(other) => Ok(Some(format!(
                "{stage} 現在是 {}，還不能歸檔",
                other.as_str()
            ))),
            None => Ok(Some(
                Refusal::StageMissing {
                    stage: stage.to_string(),
                }
                .render(),
            )),
        }
    }

    pub fn settle_all(&mut self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        let done = self.done_stage(order, stage)?;
        if done.is_some() {
            return Ok(done);
        }
        self.settle(order, stage)
    }

    pub fn release_stage(
        &mut self,
        order: &str,
        stage: &str,
        session: &str,
        reason: &str,
    ) -> Result<Option<String>, KernelError> {
        let attempt = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => t.attempt,
                None => {
                    return Ok(Some(
                        Refusal::StageMissing {
                            stage: stage.to_string(),
                        }
                        .render(),
                    ));
                }
            }
        };
        let command_id = Self::next_command_id();
        let mut command = Command::Release(ReleaseCmd {
            stage: stage.to_string(),
            session: session.to_string(),
            attempt,
            reason: reason.to_string(),
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(session, &command_id, order, &mut command);
        self.send(Job {
            command_id,
            command,
            order: order.to_string(),
        })
    }

    pub fn next_step(&mut self, order: &str, stage: &str) -> Option<Step> {
        use crate::transitions::TaskState;
        let board = self.board(order);
        let task = board.get(stage)?;
        Some(match task.state {
            TaskState::Taken => {
                if task.run.trim().is_empty() && task.line != "him" {
                    Step::Idle
                } else {
                    Step::Prove
                }
            }
            TaskState::HandedIn | TaskState::Merging | TaskState::Done => Step::Settle,
            _ => Step::Idle,
        })
    }

    pub fn ready_lines(&mut self, line: &str) -> Vec<String> {
        let mut rows: Vec<crate::orderdef::ReadyRow> = Vec::new();
        for order in self.order_ids() {
            let board = self.board(&order);
            let param_rows: Vec<crate::orderdef::ParamRow> = board
                .values()
                .map(|t| {
                    (
                        t.id.clone(),
                        t.needs.clone(),
                        t.importance,
                        t.urgency,
                        t.flaky,
                    )
                })
                .collect();
            let params = crate::orderdef::effective_params(&param_rows);
            for t in board.values() {
                if t.state.as_str() == "ready" && (line.is_empty() || t.line == line) {
                    let (ei, eu, blocking) = params.get(&t.id).copied().unwrap_or((2, 2, 0));
                    let age_windows = if t.ready_since_seq > 0 && self.seq > t.ready_since_seq {
                        (self.seq - t.ready_since_seq) / crate::orderdef::AGE_WINDOW_SEQ
                    } else {
                        0
                    };
                    let score = crate::orderdef::task_score(ei, eu, blocking, age_windows);
                    let seat_rank =
                        if self.effective_priority(t) == crate::orderdef::PriorityClass::P0 {
                            0
                        } else {
                            1
                        };
                    let suffix =
                        if t.importance != 0 || t.urgency != 0 || t.flaky || t.expedite || t.freeze
                        {
                            let mut s = format!(" I{ei} U{eu} b{blocking} score={score}");
                            if t.expedite {
                                s.push_str(" expedite");
                            }
                            if t.freeze {
                                s.push_str(" freeze");
                            }
                            s
                        } else {
                            String::new()
                        };
                    rows.push(crate::orderdef::ReadyRow {
                        seat_rank,
                        score,
                        ready_since_seq: t.ready_since_seq,
                        order: order.clone(),
                        stage: t.id.clone(),
                        text: format!("{order}:{} ready{suffix}", t.id),
                    });
                }
            }
        }
        crate::orderdef::sort_ready_rows(&mut rows);
        rows.iter().map(|r| r.text.clone()).collect()
    }

    pub(crate) fn effective_declared(&self, task: &Task) -> crate::orderdef::PriorityClass {
        if crate::orderdef::boost_expired(task.boost_expiry_seq, self.seq) {
            task.boost_from.unwrap_or(task.priority)
        } else {
            task.priority
        }
    }

    pub(crate) fn effective_priority(&self, task: &Task) -> crate::orderdef::PriorityClass {
        crate::orderdef::effective_priority(
            self.effective_declared(task),
            task.ready_since_seq,
            self.seq,
        )
    }

    pub fn stats(&self) -> (u64, usize, usize, String) {
        let stages = self.orders.values().map(|s| s.stages.len()).sum();
        let mut err = self.prove_error.clone().unwrap_or_default();
        let drops = self.proof_feedback_drops();
        if drops > 0 {
            err = if err.is_empty() {
                format!("proof-feedback-drops={drops}")
            } else {
                format!("{err} proof-feedback-drops={drops}")
            };
        }
        let degraded = self.landlock_degrades();
        if degraded > 0 {
            err = if err.is_empty() {
                format!("landlock-degraded={degraded}")
            } else {
                format!("{err} landlock-degraded={degraded}")
            };
        }
        if self.jobs_done > 0 {
            let drain = format!(
                "drain_n={} drain_t_ms={} jobs_done={} queue_peak={}",
                self.drain_n, self.drain_window_ms, self.jobs_done, self.queue_peak
            );
            err = if err.is_empty() {
                drain
            } else {
                format!("{err} {drain}")
            };
        }
        let exempt = self
            .orders
            .values()
            .flat_map(|s| s.stages.values())
            .filter(|t| t.quality_epoch == 0 && !t.state.is_settled())
            .filter(|t| {
                let probe = crate::orderdef::StageFormat {
                    stage_kind: t.stage_kind.clone(),
                    ..Default::default()
                };
                crate::orderdef::effective_stage_kind(&t.id.clone(), &probe).is_some()
            })
            .count();
        if exempt > 0 {
            let note = format!("quality-exempt={exempt}");
            err = if err.is_empty() {
                note
            } else {
                format!("{err} {note}")
            };
        }
        let expedite_active = self
            .orders
            .values()
            .flat_map(|s| s.stages.values())
            .any(|t| t.expedite && !t.state.is_settled());
        if expedite_active {
            let note = "expedite_active=1 main_paused=1";
            err = if err.is_empty() {
                note.to_string()
            } else {
                format!("{err} {note}")
            };
        }
        if self.anon_plan_offer > 0 {
            let note = format!("anon-plan-offer={}", self.anon_plan_offer);
            err = if err.is_empty() {
                note
            } else {
                format!("{err} {note}")
            };
        }
        let mut taken_resources: Vec<String> = self
            .orders
            .values()
            .flat_map(|s| s.stages.values())
            .filter(|t| t.state == crate::transitions::TaskState::Taken)
            .flat_map(|t| t.resource_needs.iter().cloned())
            .collect();
        taken_resources.sort();
        taken_resources.dedup();
        if !taken_resources.is_empty() {
            let note = format!("resources={}", taken_resources.join(","));
            err = if err.is_empty() {
                note
            } else {
                format!("{err} {note}")
            };
        }
        (self.seq, self.orders.len(), stages, err)
    }

    pub fn order_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.orders.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn board(&mut self, order: &str) -> std::sync::Arc<BTreeMap<String, Task>> {
        let state = self.order_state(order);
        if state.snapshot_version == state.version
            && let Some(snap) = &state.snapshot
        {
            return snap.clone();
        }
        let snap = std::sync::Arc::new(state.stages.clone());
        state.snapshot = Some(snap.clone());
        state.snapshot_version = state.version;
        snap
    }

    fn gate_plan_quality(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        // live-only：新制只管新 plan，fold 重放歷史 journal 不經此閘（168 §4.3）。
        let Command::Plan(p) = &job.command else {
            return Ok(None);
        };
        let mut format = Self::stage_format_from_plan(p);
        format.quality_epoch = crate::orderdef::QUALITY_EPOCH;
        let stage = job.command.stage().to_string();
        let mut violations =
            crate::orderdef::decide_quality(&stage, &format, &p.touches, p.touches_undeclared);
        violations.extend(crate::orderdef::decide_stage(&stage, &format));
        if crate::orderdef::effective_stage_kind(&stage, &format).as_deref() == Some("impl")
            && crate::orderdef::kernel_touches(&p.touches)
            && !crate::orderdef::has_formal_deliverable(&p.deliverables)
            && !crate::orderdef::waiver_covers(&p.waivers, "contract")
        {
            violations.push(crate::orderdef::Violation::ContractMissing {
                stage: stage.clone(),
            });
        }
        if violations.is_empty() {
            return Ok(None);
        }
        let refusal = Refusal::FormatInvalid {
            stage: stage.clone(),
            reasons: violations
                .iter()
                .map(|v| v.render())
                .collect::<Vec<_>>()
                .join("；"),
        };
        let rendered = refusal.render();
        let state = self.order_state(&job.order);
        state.dedup.insert(
            job.command_id.clone(),
            DedupEntry {
                outcome: Some(rendered.clone()),
                stage: Some(stage),
            },
        );
        self.maybe_gate_debt(&job.order.clone(), &refusal);
        Ok(Some(rendered))
    }

    fn gate_expedite_take(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        let Command::Take(c) = &job.command else {
            return Ok(None);
        };
        let (is_expedite, is_freeze) = {
            let board = self.board(&job.order);
            let Some(t) = board.get(&c.stage) else {
                return Ok(None);
            };
            let probe = crate::orderdef::StageFormat {
                stage_kind: t.stage_kind.clone(),
                ..Default::default()
            };
            let freeze = t.freeze
                || crate::orderdef::effective_stage_kind(&c.stage, &probe).as_deref()
                    == Some("freeze");
            (t.expedite, freeze)
        };
        let mut expedite_active = false;
        let mut seat_taken: usize = 0;
        for oid in self.order_ids() {
            for t in self.board(&oid).values() {
                if t.expedite && !t.state.is_settled() {
                    expedite_active = true;
                    let self_task = oid == job.order && t.id == c.stage;
                    if !self_task && matches!(t.state, crate::transitions::TaskState::Taken) {
                        seat_taken += 1;
                    }
                }
            }
        }
        let refusal = if is_expedite && !crate::orderdef::expedite_seat_free(seat_taken) {
            Some(Refusal::ExpediteSeatFull {
                stage: c.stage.clone(),
            })
        } else if !crate::orderdef::admission_allows(is_expedite, is_freeze, expedite_active) {
            Some(Refusal::MainPaused {
                stage: c.stage.clone(),
            })
        } else {
            None
        };
        if let Some(refusal) = refusal {
            let rendered = refusal.render();
            let state = self.order_state(&job.order);
            state.dedup.insert(
                job.command_id.clone(),
                DedupEntry {
                    outcome: Some(rendered.clone()),
                    stage: Some(job.command.stage().to_string()),
                },
            );
            self.maybe_gate_debt(&job.order.clone(), &refusal);
            return Ok(Some(rendered));
        }
        Ok(None)
    }

    fn gate_priority_boost(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        let Command::PriorityBoost(c) = &job.command else {
            return Ok(None);
        };
        let stage = c.stage.clone();
        let refuse = |engine: &mut Engine, job: &Job, refusal: Refusal| {
            let rendered = refusal.render();
            let state = engine.order_state(&job.order);
            state.dedup.insert(
                job.command_id.clone(),
                DedupEntry {
                    outcome: Some(rendered.clone()),
                    stage: Some(job.command.stage().to_string()),
                },
            );
            Ok(Some(rendered))
        };
        if c.said.is_empty() {
            let refusal = Refusal::PriorityBoostRefused {
                stage: stage.clone(),
                reason: "缺少 said 留痕（升級必須引用已分類原話）".to_string(),
            };
            return refuse(self, job, refusal);
        }
        for said in &c.said {
            if !self.intent.classified.contains_key(said) {
                let refusal = Refusal::SaidUnclassified {
                    stage: stage.clone(),
                    said: said.clone(),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                self.maybe_gate_debt(&job.order.clone(), &refusal);
                return Ok(Some(rendered));
            }
        }
        if c.reason.trim().is_empty() {
            let refusal = Refusal::PriorityBoostRefused {
                stage: stage.clone(),
                reason: "缺少升級理由".to_string(),
            };
            return refuse(self, job, refusal);
        }
        if c.expiry_seq > 0 && c.expiry_seq <= self.seq {
            let refusal = Refusal::PriorityBoostRefused {
                stage: stage.clone(),
                reason: "expiry 已過（須為未來 seq 或 0 表示不過期）".to_string(),
            };
            return refuse(self, job, refusal);
        }
        let (state_name, current) = {
            let board = self.board(&job.order);
            match board.get(&stage) {
                Some(t) => {
                    let declared = if crate::orderdef::boost_expired(t.boost_expiry_seq, self.seq) {
                        t.boost_from.unwrap_or(t.priority)
                    } else {
                        t.priority
                    };
                    (Some(t.state), declared)
                }
                None => (None, crate::orderdef::PriorityClass::P1),
            }
        };
        let Some(state_name) = state_name else {
            let refusal = Refusal::StageMissing {
                stage: stage.clone(),
            };
            return refuse(self, job, refusal);
        };
        if state_name != crate::transitions::TaskState::Ready {
            let refusal = Refusal::PriorityBoostRefused {
                stage: stage.clone(),
                reason: format!("段現在是 {}，不搶佔運行中段", state_name.as_str()),
            };
            return refuse(self, job, refusal);
        }
        if c.to_class.index() >= current.index() {
            let refusal = Refusal::PriorityBoostRefused {
                stage: stage.clone(),
                reason: "目標類未高於現行有效類".to_string(),
            };
            return refuse(self, job, refusal);
        }
        Ok(None)
    }

    fn gate_capability(&mut self, job: &Job, at: &str) -> Result<Option<String>, KernelError> {
        let gated = matches!(
            job.command,
            Command::Commit(_) | Command::HandIn(_) | Command::Release(_) | Command::Refresh(_)
        );
        if gated {
            // offered 狀態的 release 是取消 offer：尚未 take、無段憑證，跳過憑證檢查，
            // 由 model::release 以指派憑證（受派者 owner / 派單者 "plan" + attempt）把關。
            if matches!(job.command, Command::Release(_)) {
                let release_stage = job.command.stage().to_string();
                let offered = matches!(
                    self.board(&job.order).get(&release_stage).map(|t| t.state),
                    Some(crate::transitions::TaskState::Offered)
                );
                if offered {
                    return Ok(None);
                }
            }
            let checks: Vec<(&str, &str, u32, &str)> = match &job.command {
                Command::Commit(c) => vec![(&c.stage, &c.session, c.attempt, &c.change)],
                Command::HandIn(c) => c
                    .changes
                    .iter()
                    .map(|p| {
                        (
                            c.stage.as_str(),
                            c.session.as_str(),
                            c.attempt,
                            p.value().as_str(),
                        )
                    })
                    .collect(),
                Command::Release(c) => vec![(&c.stage, &c.session, c.attempt, "")],
                Command::Refresh(c) => {
                    vec![(&c.stage, &c.session, c.attempt, job.command_id.as_str())]
                }
                _ => Vec::new(),
            };
            for (gstage, gsession, gattempt, gchange) in checks {
                let caller_fp = self.sessions.get(gsession).cloned().unwrap_or_default();
                if let Some(reason) = self.capability_refusal(
                    &job.order,
                    gstage,
                    gsession,
                    gattempt,
                    job.command.kind(),
                    gchange,
                    at,
                    &caller_fp,
                ) {
                    let state = self.order_state(&job.order);
                    state.dedup.insert(
                        job.command_id.clone(),
                        DedupEntry {
                            outcome: Some(reason.clone()),
                            stage: Some(job.command.stage().to_string()),
                        },
                    );
                    return Ok(Some(reason));
                }
            }
        }
        Ok(None)
    }

    fn gate_offer_intent(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if let Command::Offer(c) = &job.command
            && let Some(intent) = &c.intent
        {
            use crate::router::Route;
            let refused = match crate::router::route_anomaly(intent) {
                Route::Proceed | Route::ProceedAssumed => None,
                Route::Reject => Some(Refusal::IntentRejected {
                    stage: c.stage.clone(),
                }),
                Route::HoldAsk => Some(Refusal::IntentHeld {
                    stage: c.stage.clone(),
                }),
                Route::Undo => Some(Refusal::IntentUndo {
                    stage: c.stage.clone(),
                }),
            };
            if let Some(refusal) = refused {
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
        }
        Ok(None)
    }

    fn gate_plan_said(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if let Command::Plan(p) = &job.command {
            for said in &p.said {
                if !self.intent.classified.contains_key(said) {
                    let refusal = Refusal::SaidUnclassified {
                        stage: p.stage.clone(),
                        said: said.clone(),
                    };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(
                        job.command_id.clone(),
                        DedupEntry {
                            outcome: Some(rendered.clone()),
                            stage: Some(job.command.stage().to_string()),
                        },
                    );
                    self.maybe_gate_debt(&job.order.clone(), &refusal);
                    return Ok(Some(rendered));
                }
            }
        }
        Ok(None)
    }

    /// 263 MVP plan gate: a contract-bound plan must pass the strict
    /// MVP check (resolvable sources against the intent ledger,
    /// confirmed intent, no placeholders) before any stage is built.
    fn gate_mvp_plan(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if let Command::Plan(p) = &job.command
            && let Some(c) = &p.mvp_contract
        {
            let known: std::collections::BTreeSet<String> = self
                .intent
                .classified
                .keys()
                .cloned()
                .chain(self.intent.nodes.keys().cloned())
                .collect();
            let base = self.workspace_root();
            let resolver = crate::contract::mvp::default_resolver(&known, &base);
            if let Err(errs) = crate::contract::mvp::check_mvp(c, &resolver) {
                let refusal = Refusal::FormatInvalid {
                    stage: p.stage.clone(),
                    reasons: errs
                        .iter()
                        .map(|e| e.render())
                        .collect::<Vec<_>>()
                        .join("；"),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
        }
        Ok(None)
    }

    /// 263 MVP mount gate: contract-bound stages may only hand in,
    /// accept, merge, or archive behind a verdict ACCEPT recorded as
    /// journaled runner evidence. Non-bound stages are unaffected.
    fn gate_mvp_bound(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if !matches!(
            job.command,
            Command::HandIn(_) | Command::Accept(_) | Command::Merge(_) | Command::Archive(_)
        ) {
            return Ok(None);
        }
        let stage = job.command.stage().to_string();
        let refusal = {
            let board = self.board(&job.order);
            match board.get(&stage) {
                Some(t) if t.mvp_contract.is_some() => {
                    let checked = crate::contract::mvp::CheckedMvpContract {
                        contract: t.mvp_contract.clone().unwrap(),
                        digest: t.mvp_digest.clone(),
                    };
                    let evidence = t.quality.as_ref().and_then(|q| q.mvp_evidence.clone());
                    match evidence {
                        Some(ev) => match crate::contract::mvp::verdict_mvp(&checked, &ev) {
                            crate::contract::mvp::MvpVerdict::Accept => None,
                            crate::contract::mvp::MvpVerdict::Reject { reasons } => {
                                Some(Refusal::FormatInvalid {
                                    stage: stage.clone(),
                                    reasons: format!(
                                        "MVP verdict 未 ACCEPT：{}",
                                        reasons
                                            .iter()
                                            .map(|r| r.render())
                                            .collect::<Vec<_>>()
                                            .join("；")
                                    ),
                                })
                            }
                        },
                        None => Some(Refusal::FormatInvalid {
                            stage: stage.clone(),
                            reasons: "MVP verdict 未 ACCEPT：尚無 runner 證據（EVIDENCE_MISSING）"
                                .to_string(),
                        }),
                    }
                }
                _ => None,
            }
        };
        if let Some(refusal) = refusal {
            let rendered = refusal.render();
            let state = self.order_state(&job.order);
            state.dedup.insert(
                job.command_id.clone(),
                DedupEntry {
                    outcome: Some(rendered.clone()),
                    stage: Some(job.command.stage().to_string()),
                },
            );
            return Ok(Some(rendered));
        }
        Ok(None)
    }

    fn gate_accept_and_archive(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        if let Command::Accept(c) = &job.command {
            let accepter_fp = self
                .sessions
                .get(&c.session)
                .cloned()
                .unwrap_or_else(|| c.pubkey.clone());
            let (owner, owner_fp) = self
                .board(&job.order)
                .get(&c.stage)
                .map(|t| (t.owner.clone(), t.owner_pubkey_fp.clone()))
                .unwrap_or_default();
            let self_accept =
                (!owner_fp.is_empty() && !accepter_fp.is_empty() && owner_fp == accepter_fp)
                    || (owner_fp.is_empty() && !c.session.is_empty() && owner == c.session);
            if self_accept {
                let refusal = Refusal::SelfAccept {
                    stage: c.stage.clone(),
                    session: c.session.clone(),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                self.maybe_gate_debt(&job.order.clone(), &refusal);
                return Ok(Some(rendered));
            }
        }
        if let Command::Accept(c) = &job.command {
            let accepter_fp = self
                .sessions
                .get(&c.session)
                .cloned()
                .unwrap_or_else(|| c.pubkey.clone());
            if let Some(reason) =
                self.execute_sealed(&job.order, &c.stage, &accepter_fp, &c.sealed)?
            {
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(reason.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(reason));
            }
        }
        if matches!(job.command, Command::Accept(_)) {
            let stage = job.command.stage().to_string();
            let (prev, current, best, conditions, registry, stage_kind_s, quality_epoch_s) = {
                let board = self.board(&job.order);
                match board.get(&stage) {
                    Some(t) => (
                        t.prev_quality.clone(),
                        t.quality.clone(),
                        t.best_quality.clone(),
                        t.conditions.clone(),
                        t.metric_dirs.clone(),
                        t.stage_kind.clone(),
                        t.quality_epoch,
                    ),
                    None => (None, None, None, Vec::new(), BTreeMap::new(), None, 0),
                }
            };
            if let Some(cur_q) = &current
                && !cur_q.sig.is_empty()
                && !self.quality_sig_valid(&job.order, &stage, cur_q.seq, cur_q)
            {
                let refusal = Refusal::EvidenceSignature {
                    stage: stage.clone(),
                };
                let rendered = refusal.render();
                let state = self.order_state(&job.order);
                state.dedup.insert(
                    job.command_id.clone(),
                    DedupEntry {
                        outcome: Some(rendered.clone()),
                        stage: Some(job.command.stage().to_string()),
                    },
                );
                return Ok(Some(rendered));
            }
            if let Some(cur_q) = &current {
                let dirs = Self::ratchet_dirs(&conditions, &registry, None);
                let mut baseline = crate::orderdef::Quality::default();
                for base in [&best, &prev, &current].into_iter().flatten() {
                    baseline = crate::orderdef::ratchet_join(&baseline, base, &dirs);
                }
                let violations = crate::orderdef::ratchet_check(&baseline, cur_q, &dirs);
                if !violations.is_empty() {
                    let refusal = Refusal::RatchetRefused {
                        stage: stage.clone(),
                        reasons: violations
                            .iter()
                            .map(|v| v.render())
                            .collect::<Vec<_>>()
                            .join("；"),
                    };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(
                        job.command_id.clone(),
                        DedupEntry {
                            outcome: Some(rendered.clone()),
                            stage: Some(job.command.stage().to_string()),
                        },
                    );
                    return Ok(Some(rendered));
                }
                let probe = crate::orderdef::StageFormat {
                    stage_kind: stage_kind_s.clone(),
                    quality_epoch: quality_epoch_s,
                    ..Default::default()
                };
                let seal_head = Self::git_head_sha(&self.stage_workspace_root(&job.order, &stage));
                let seal_reasons =
                    crate::orderdef::seal_v2_refusals(&stage, &probe, cur_q, &seal_head);
                if !seal_reasons.is_empty() {
                    let refusal = Refusal::VerdictResidual {
                        stage: stage.clone(),
                        reasons: seal_reasons.join("；"),
                    };
                    let rendered = refusal.render();
                    let state = self.order_state(&job.order);
                    state.dedup.insert(
                        job.command_id.clone(),
                        DedupEntry {
                            outcome: Some(rendered.clone()),
                            stage: Some(job.command.stage().to_string()),
                        },
                    );
                    return Ok(Some(rendered));
                }
            }
        }
        if matches!(job.command, Command::Archive(_)) {
            let archive_stage = job.command.stage().to_string();
            let board = self.board(&job.order);
            if let Some(t) = board.get(&archive_stage) {
                let is_verdict = crate::orderdef::effective_stage_kind(
                    &archive_stage,
                    &crate::orderdef::StageFormat {
                        stage_kind: t.stage_kind.clone(),
                        ..Default::default()
                    },
                )
                .as_deref()
                    == Some("verdict");
                if is_verdict && t.quality_epoch >= 1 && t.feedback_refs.is_empty() {
                    let reason = format!(
                        "段 {archive_stage} archive 缺回饋宣告：verdict 段須以 feedback_refs 宣告衍生單或 none 理由"
                    );
                    let state = self.order_state(&job.order);
                    state.dedup.insert(
                        job.command_id.clone(),
                        DedupEntry {
                            outcome: Some(reason.clone()),
                            stage: Some(job.command.stage().to_string()),
                        },
                    );
                    return Ok(Some(reason));
                }
            }
        }
        if matches!(job.command, Command::Archive(_))
            && let Some(reason) = self.verify_replay(&job.order)?
        {
            let state = self.order_state(&job.order);
            state.dedup.insert(
                job.command_id.clone(),
                DedupEntry {
                    outcome: Some(reason.clone()),
                    stage: Some(job.command.stage().to_string()),
                },
            );
            return Ok(Some(reason));
        }
        Ok(None)
    }
}

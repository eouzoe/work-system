use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CapabilityPayload {
    pub attempt: u32,
    #[serde(default)]
    pub epoch: u64,
    #[serde(rename = "expiresAt")]
    pub expires_at: u64,
    pub nonce: String,
    pub order: String,
    #[serde(default)]
    pub pubkey_fp: String,
    pub session: String,
    pub stage: String,
    #[serde(default)]
    pub v: u32,
}

#[derive(Clone, Debug)]
pub struct Capability {
    pub consumed: HashSet<String>,
    pub digest: String,
    pub payload: CapabilityPayload,
    pub deadline: Option<std::time::Instant>,
}

fn command_auth_fields(command: &Command) -> Option<(&str, &str, &str)> {
    match command {
        Command::Plan(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Offer(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Take(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Refresh(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Commit(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::HandIn(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Accept(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::Release(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::SealCommit(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::MemberRegistered(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::MemberRevoked(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::MemberRoleAssigned(c) => Some((&c.session, &c.pubkey, &c.sig)),
        Command::OrderDeclared(c) => Some((&c.session, &c.pubkey, &c.sig)),
        _ => None,
    }
}

impl Engine {
    pub(crate) fn mint_capability(
        &self,
        order: &str,
        stage: &str,
        session: &str,
        attempt: u32,
        at: &str,
        pubkey_fp: &str,
    ) -> Capability {
        let nonce = {
            let mut nb = [0u8; 16];
            getrandom::fill(&mut nb).expect("getrandom nonce");
            hex_encode(&nb)
        };
        if pubkey_fp.is_empty() {
            let payload = CapabilityPayload {
                attempt,
                epoch: 0,
                expires_at: parse_iso_ms(at) + 7 * 24 * 60 * 60 * 1000,
                nonce,
                order: order.to_string(),
                pubkey_fp: String::new(),
                session: session.to_string(),
                stage: stage.to_string(),
                v: 0,
            };
            let digest = self.capability_digest(&payload);
            return Capability {
                consumed: HashSet::new(),
                digest,
                payload,
                deadline: Some(
                    std::time::Instant::now() + std::time::Duration::from_secs(7 * 24 * 60 * 60),
                ),
            };
        }
        let payload = CapabilityPayload {
            attempt,
            epoch: self.credential_epoch,
            expires_at: parse_iso_ms(at) + 4 * 60 * 60 * 1000,
            nonce,
            order: order.to_string(),
            pubkey_fp: pubkey_fp.to_string(),
            session: session.to_string(),
            stage: stage.to_string(),
            v: 2,
        };
        let digest = self.credential_signature(&payload).unwrap_or_default();
        Capability {
            consumed: HashSet::new(),
            digest,
            payload,
            deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(4 * 60 * 60)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mint_credential_for_test(
        &self,
        order: &str,
        stage: &str,
        session: &str,
        attempt: u32,
        pubkey_fp: &str,
        expires_at_ms: u64,
        mono_expired: bool,
    ) -> Capability {
        let mut cap = self.mint_capability(
            order,
            stage,
            session,
            attempt,
            "1970-01-01T00:00:00.000Z",
            pubkey_fp,
        );
        cap.payload.expires_at = expires_at_ms;
        cap.digest = if cap.payload.v == 2 {
            self.credential_signature(&cap.payload).unwrap_or_default()
        } else {
            self.capability_digest(&cap.payload)
        };
        cap.deadline = if mono_expired {
            Some(std::time::Instant::now())
        } else {
            None
        };
        cap
    }

    pub(crate) fn credential_signature(&self, payload: &CapabilityPayload) -> Option<String> {
        use ed25519_dalek::Signer;
        let key = engine_signing_key(&self.secret_bytes)?;
        Some(hex_encode(
            &key.sign(&crypto::credential_signing_bytes(payload))
                .to_bytes(),
        ))
    }

    pub(crate) fn credential_sig_valid(&self, payload: &CapabilityPayload, digest: &str) -> bool {
        if payload.v == 2 {
            let Some(key) = engine_signing_key(&self.secret_bytes) else {
                return false;
            };
            let pubkey = hex_encode(&key.verifying_key().to_bytes());
            return ed25519_verify_hex(&pubkey, &crypto::credential_signing_bytes(payload), digest);
        }
        ct_eq(
            self.capability_digest(payload).as_bytes(),
            digest.as_bytes(),
        )
    }

    pub(crate) fn capability_digest(&self, payload: &CapabilityPayload) -> String {
        hmac_sha256_hex(
            &self.secret_bytes,
            &crypto::capability_digest_bytes(payload),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capability_refusal(
        &self,
        order: &str,
        stage: &str,
        session: &str,
        attempt: u32,
        kind: &str,
        change: &str,
        at: &str,
        caller_fp: &str,
    ) -> Option<String> {
        let key = format!("{}:{}", order, stage);
        let cap = match self.capabilities.get(&key) {
            Some(cap) => cap,
            None => {
                return Some(format!(
                    "段 {order}/{stage} 沒有憑證：先 take 拿下這一段，憑證會在拿的時候簽發"
                ));
            }
        };
        let p = &cap.payload;
        if !self.credential_sig_valid(p, &cap.digest) {
            return Some(format!(
                "段 {order}/{stage} 的憑證驗證失敗（簽名不符），重拿這一段"
            ));
        }
        if p.v == 2 && p.epoch != self.credential_epoch {
            return Some(format!(
                "段 {order}/{stage} 的憑證已失效（epoch 不符），重拿這一段"
            ));
        }
        if p.order != order || p.stage != stage || p.attempt != attempt || p.session != session {
            return Some(format!(
                "段憑證不屬於此會話（憑證是 {} 第 {} 次拿 {}/{} 時簽發的）",
                p.session, p.attempt, p.order, p.stage
            ));
        }
        if p.v == 2
            && (!caller_fp.is_empty() || !p.pubkey_fp.is_empty())
            && p.pubkey_fp != caller_fp
        {
            return Some(format!(
                "段憑證不屬於此會話（憑證是 {} 第 {} 次拿 {}/{} 時簽發的）",
                p.session, p.attempt, p.order, p.stage
            ));
        }
        if kind == "ReleaseStage" {
            return None;
        }
        let wall_expired = p.expires_at <= parse_iso_ms(at);
        let mono_expired = cap
            .deadline
            .map(|d| std::time::Instant::now() >= d)
            .unwrap_or(false);
        if wall_expired || mono_expired {
            return Some("段憑證已過期，重拿這一段".to_string());
        }
        if cap.consumed.contains(&format!("{}:{}", kind, change)) {
            return Some(format!("段憑證已用過（{kind}），不能重複送，重拿這一段"));
        }
        None
    }

    pub fn register_session_signer(&mut self, session: &str, seed: [u8; 32]) {
        self.session_signers.insert(session.to_string(), seed);
    }

    pub fn session_seed(&self, session: &str) -> Option<[u8; 32]> {
        self.session_signers
            .get(session)
            .copied()
            .or_else(|| derive_session_seed(&self.secret_bytes, session))
    }

    pub(crate) fn sign_with_session_seed(
        &self,
        session: &str,
        command_id: &str,
        order: &str,
        command: &mut Command,
    ) {
        // 僅對已知會話（已註冊或已登記 signer）簽章：session_seed 的 derive 兜底不可用於
        // 內部命令，否則 prove 內部簽章會把裸會話意外登記，後續未簽章命令被 MissingSignature 拒絕。
        if (self.sessions.contains_key(session) || self.session_signers.contains_key(session))
            && let Some(seed) = self.session_seed(session)
        {
            apply_command_signature(&seed, command_id, order, command);
        }
    }

    pub(crate) fn register_session(
        &mut self,
        session: &str,
        pubkey: &str,
    ) -> Result<(), KernelError> {
        if session.is_empty()
            || pubkey.is_empty()
            || self.sessions.get(session).map(|v| v.as_str()) == Some(pubkey)
        {
            return Ok(());
        }
        if self.sessions.contains_key(session) {
            return Err(KernelError::Io(IoFailure::message(format!(
                "session {session} already registered with a different pubkey"
            ))));
        }
        self.next_seq();
        let mut line = journal_line_sparse(
            2,
            self.seq,
            &self.last_hash.clone(),
            "session_registered",
            session,
            "",
            "",
            "",
            "",
            pubkey,
        )?;
        line.hash = record_hash(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(
            serde_json::to_string(&line)
                .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
        );
        self.since_checkpoint += 1;
        self.sessions
            .insert(session.to_string(), pubkey.to_string());
        Ok(())
    }

    pub(crate) fn verify_command_signature(
        &mut self,
        job: &Job,
    ) -> Result<Option<String>, KernelError> {
        let Some((session, carried_pubkey, sig)) = command_auth_fields(&job.command) else {
            return Ok(None);
        };
        let stage = job.command.stage().to_string();
        let session = session.to_string();
        let carried_pubkey = carried_pubkey.to_string();
        let sig = sig.to_string();
        if matches!(job.command, Command::Accept(_) | Command::SealCommit(_))
            && (sig.is_empty() || session.is_empty())
        {
            let refusal = Refusal::MissingSignature { stage };
            let rendered = refusal.render();
            return Ok(Some(rendered));
        }
        if matches!(job.command, Command::Plan(_) | Command::Offer(_))
            && sig.is_empty()
            && carried_pubkey.is_empty()
        {
            return Ok(None);
        }
        if session.is_empty() && carried_pubkey.is_empty() && sig.is_empty() {
            return Ok(None);
        }
        let registered = self.sessions.get(&session).cloned();
        if sig.is_empty() {
            if registered.is_some() || !carried_pubkey.is_empty() {
                let refusal = Refusal::MissingSignature { stage };
                let rendered = refusal.render();
                return Ok(Some(rendered));
            }
            return Ok(None);
        }
        let candidate = registered.clone().unwrap_or_else(|| carried_pubkey.clone());
        if candidate.is_empty()
            || !ed25519_verify_hex(
                &candidate,
                &command_signing_bytes(&job.command_id, &job.order, &job.command),
                &sig,
            )
        {
            let refusal = Refusal::SignatureFailed { stage };
            let rendered = refusal.render();
            return Ok(Some(rendered));
        }
        if registered.is_none() {
            // offered 狀態的 release（取消 offer）尚無段憑證，不走憑證綁定註冊規則，
            // 改以指派憑證（owner/plan + attempt，見 model::release）驗證。
            let offered_release = matches!(job.command, Command::Release(_))
                && matches!(
                    self.board(&job.order).get(&stage).map(|t| t.state),
                    Some(crate::transitions::TaskState::Offered)
                );
            let capability_bound = matches!(
                job.command,
                Command::Commit(_) | Command::HandIn(_) | Command::Release(_) | Command::Refresh(_)
            ) && !offered_release;
            let registrable = match &job.command {
                Command::Plan(_) | Command::Offer(_) => false,
                Command::Commit(_)
                | Command::HandIn(_)
                | Command::Release(_)
                | Command::Refresh(_) => {
                    let key = format!("{}:{}", job.order, stage);
                    offered_release
                        || matches!(self.capabilities.get(&key), Some(cap) if cap.payload.v == 2 && cap.payload.pubkey_fp == candidate)
                }
                _ => true,
            };
            if capability_bound && !registrable {
                let refusal = Refusal::SignatureFailed { stage };
                let rendered = refusal.render();
                return Ok(Some(rendered));
            }
            if registrable {
                self.register_session(&session, &candidate)?;
            }
        }
        Ok(None)
    }

    pub(crate) fn quality_signature(
        &self,
        order: &str,
        stage: &str,
        seq: u64,
        quality: &crate::orderdef::Quality,
    ) -> Option<String> {
        use ed25519_dalek::Signer;
        let key = engine_signing_key(&self.secret_bytes)?;
        Some(hex_encode(
            &key.sign(&crypto::quality_signing_bytes(order, stage, seq, quality))
                .to_bytes(),
        ))
    }

    pub(crate) fn quality_sig_valid(
        &self,
        order: &str,
        stage: &str,
        seq: u64,
        quality: &crate::orderdef::Quality,
    ) -> bool {
        if quality.sig.is_empty() {
            return true;
        }
        let Some(key) = engine_signing_key(&self.secret_bytes) else {
            return false;
        };
        let pubkey = hex_encode(&key.verifying_key().to_bytes());
        ed25519_verify_hex(
            &pubkey,
            &crypto::quality_signing_bytes(order, stage, seq, quality),
            &quality.sig,
        )
    }

    pub(crate) fn genesis_admin_fp(&self) -> String {
        match engine_signing_key(&self.secret_bytes) {
            Some(key) => hex_encode(&key.verifying_key().to_bytes()),
            None => String::new(),
        }
    }

    fn actor_member(&self, session: &str, carried_fp: &str) -> Option<crate::model::MemberRecord> {
        // carried pubkey（已驗簽時的行為者指紋）優先於 registry：Offer 的 session 是受派者而非行為者。
        let fp = if !carried_fp.is_empty() {
            carried_fp.to_string()
        } else {
            self.sessions.get(session).cloned().unwrap_or_default()
        };
        if fp.is_empty() {
            return None;
        }
        self.roster
            .values()
            .find(|m| !m.revoked && m.pubkey_fp == fp)
            .cloned()
    }

    fn actor_is_admin(&self, session: &str, carried_fp: &str) -> bool {
        let fp = if !carried_fp.is_empty() {
            carried_fp.to_string()
        } else {
            self.sessions.get(session).cloned().unwrap_or_default()
        };
        (!fp.is_empty() && fp == self.genesis_admin_fp())
            || self
                .actor_member(session, carried_fp)
                .is_some_and(|m| m.roles.iter().any(|r| r == "admin"))
    }

    pub(crate) fn apply_roster(&mut self, command: &Command) {
        match command {
            Command::MemberRegistered(c) => {
                self.roster.insert(
                    c.member.clone(),
                    crate::model::MemberRecord {
                        member: c.member.clone(),
                        pubkey_fp: c.pubkey_fp.clone(),
                        roles: c.roles.clone(),
                        revoked: false,
                    },
                );
            }
            Command::MemberRevoked(c) => {
                if let Some(m) = self.roster.get_mut(&c.member) {
                    m.revoked = true;
                }
                self.credential_epoch += 1;
            }
            Command::MemberRoleAssigned(c) => {
                if let Some(m) = self.roster.get_mut(&c.member) {
                    m.roles = c.roles.clone();
                }
            }
            _ => {}
        }
    }

    fn roster_refuse(
        &mut self,
        job: &Job,
        refusal: Refusal,
    ) -> Result<Option<String>, KernelError> {
        let rendered = refusal.render();
        let state = self.order_state(&job.order);
        state.dedup.insert(
            job.command_id.clone(),
            DedupEntry {
                outcome: Some(rendered.clone()),
                stage: Some(job.command.stage().to_string()),
            },
        );
        Ok(Some(rendered))
    }

    pub(crate) fn gate_roster_command(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        let (session, carried, member, roles, action) = match &job.command {
            Command::MemberRegistered(c) => (
                c.session.clone(),
                c.pubkey.clone(),
                c.member.clone(),
                Some(c.roles.clone()),
                "註冊成員",
            ),
            Command::MemberRevoked(c) => (
                c.session.clone(),
                c.pubkey.clone(),
                c.member.clone(),
                None,
                "撤銷成員",
            ),
            Command::MemberRoleAssigned(c) => (
                c.session.clone(),
                c.pubkey.clone(),
                c.member.clone(),
                Some(c.roles.clone()),
                "指派角色",
            ),
            _ => return Ok(None),
        };
        let known = ["admin", "planner", "engineer", "verifier"];
        if roles
            .as_ref()
            .is_some_and(|rs| rs.is_empty() || rs.iter().any(|r| !known.contains(&r.as_str())))
        {
            return self.roster_refuse(
                job,
                Refusal::FormatInvalid {
                    stage: member.clone(),
                    reasons: "角色須為 admin/planner/engineer/verifier 子集且非空".to_string(),
                },
            );
        }
        if matches!(job.command, Command::MemberRegistered(_)) {
            let c = match &job.command {
                Command::MemberRegistered(c) => c,
                _ => unreachable!(),
            };
            if member.is_empty() || c.pubkey_fp.is_empty() {
                return self.roster_refuse(
                    job,
                    Refusal::FormatInvalid {
                        stage: member.clone(),
                        reasons: "成員名與 pubkey_fp 必填".to_string(),
                    },
                );
            }
        }
        let authorized =
            if self.roster.is_empty() && matches!(job.command, Command::MemberRegistered(_)) {
                session == GENESIS_SESSION
            } else {
                self.actor_is_admin(&session, &carried)
            };
        if !authorized {
            return self.roster_refuse(
                job,
                Refusal::RoleRefused {
                    stage: member,
                    action: action.to_string(),
                },
            );
        }
        if !matches!(job.command, Command::MemberRegistered(_))
            && !self.roster.contains_key(&member)
        {
            return self.roster_refuse(
                job,
                Refusal::FormatInvalid {
                    stage: member,
                    reasons: "成員不存在".to_string(),
                },
            );
        }
        Ok(None)
    }

    pub(crate) fn gate_roster_board(&mut self, job: &Job) -> Result<Option<String>, KernelError> {
        let (stage, action, allowed): (String, &str, &[&str]) = match &job.command {
            Command::Plan(c) => (c.stage.clone(), "plan", &["admin", "planner"]),
            Command::Offer(c) => (c.stage.clone(), "offer", &["admin", "planner"]),
            Command::Take(c) => (c.stage.clone(), "take", &["admin", "engineer"]),
            Command::Accept(c) => (c.stage.clone(), "accept", &["admin", "verifier"]),
            Command::PriorityBoost(c) => (c.stage.clone(), "boost", &["admin", "planner"]),
            _ => return Ok(None),
        };
        if self.roster.is_empty() {
            if matches!(job.command, Command::Plan(_) | Command::Offer(_)) {
                self.anon_plan_offer += 1;
                if self.anon_plan_offer > crate::orderdef::ANON_PLAN_OFFER_LIMIT {
                    return self.roster_refuse(
                        job,
                        Refusal::RoleRefused {
                            stage,
                            action: "匿名 plan/offer（genesis 前限額已滿）".to_string(),
                        },
                    );
                }
            }
            return Ok(None);
        }
        let (session, carried) = roster_actor_fields(&job.command);
        let allowed_hit = self
            .actor_member(&session, &carried)
            .is_some_and(|m| m.roles.iter().any(|r| allowed.contains(&r.as_str())));
        if !allowed_hit {
            return self.roster_refuse(
                job,
                Refusal::RoleRefused {
                    stage,
                    action: action.to_string(),
                },
            );
        }
        Ok(None)
    }
}

pub(crate) const GENESIS_SESSION: &str = "genesis-admin";

fn roster_actor_fields(command: &Command) -> (String, String) {
    match command {
        Command::Plan(c) => (c.session.clone(), c.pubkey.clone()),
        Command::Offer(c) => (c.session.clone(), c.pubkey.clone()),
        Command::Take(c) => (c.session.clone(), c.pubkey.clone()),
        Command::Accept(c) => (c.session.clone(), c.pubkey.clone()),
        Command::PriorityBoost(c) => (c.session.clone(), c.pubkey.clone()),
        _ => (String::new(), String::new()),
    }
}

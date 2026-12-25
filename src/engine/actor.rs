use super::*;

pub struct EngineHandle {
    pub(crate) sender: std::sync::mpsc::SyncSender<Envelope>,
    pub(crate) join: Option<std::thread::JoinHandle<()>>,
}

pub(crate) const QUEUE_CAPACITY: usize = 1024;

/// 讀取面（call_blocking）佇列滿時的等待上限（165）：逾時回 QueueFull，不再無界忙等。
pub(crate) const CALL_BLOCKING_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[allow(clippy::large_enum_variant)]
pub(crate) enum SendOutcome {
    Sent,
    Full(Envelope),
    Disconnected,
}

pub(crate) fn classify_send(
    result: Result<(), std::sync::mpsc::TrySendError<Envelope>>,
) -> SendOutcome {
    match result {
        Ok(()) => SendOutcome::Sent,
        Err(std::sync::mpsc::TrySendError::Full(envelope)) => SendOutcome::Full(envelope),
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => SendOutcome::Disconnected,
    }
}

type JobReply = std::sync::mpsc::Sender<Result<Option<String>, KernelError>>;

fn flush_pending_jobs(core: &mut Engine, pending: &mut Vec<(Job, JobReply)>) {
    if pending.is_empty() {
        return;
    }
    let taken: Vec<(Job, JobReply)> = std::mem::take(pending);
    let (jobs, replies): (Vec<Job>, Vec<JobReply>) = taken.into_iter().unzip();
    let results = core.send_batch(jobs);
    core.jobs_done += results.len() as u64;
    for (reply, result) in replies.into_iter().zip(results) {
        let _ = reply.send(result);
    }
}

fn envelope_priority(core: &Engine, env: &Envelope) -> (String, u8) {
    fn declared_priority(command: &Command) -> Option<crate::orderdef::PriorityClass> {
        match command {
            Command::Plan(c) => c.priority,
            _ => None,
        }
    }
    let (order, stage, declared): (
        String,
        Option<String>,
        Option<crate::orderdef::PriorityClass>,
    ) = match env {
        Envelope::Job(job, _) => (
            job.order.clone(),
            Some(job.command.stage().to_string()),
            declared_priority(&job.command),
        ),
        Envelope::Batch(jobs, _) => jobs
            .first()
            .map(|j| {
                (
                    j.order.clone(),
                    Some(j.command.stage().to_string()),
                    declared_priority(&j.command),
                )
            })
            .unwrap_or_default(),
        Envelope::Board(order, _) => (order.clone(), None, None),
        Envelope::ProofDone { order, stage, .. } => (order.clone(), Some(stage.clone()), None),
        Envelope::DoneStage { order, stage, .. }
        | Envelope::Settle { order, stage, .. }
        | Envelope::SettleAll { order, stage, .. }
        | Envelope::ReleaseStage { order, stage, .. }
        | Envelope::ProveAndDone { order, stage, .. }
        | Envelope::ProveStep { order, stage, .. }
        | Envelope::NextStep { order, stage, .. } => (order.clone(), Some(stage.clone()), None),
        _ => (String::new(), None, None),
    };
    let prio = if let Some(declared) = declared {
        declared.index()
    } else {
        match &stage {
            Some(stage_id) => core
                .orders
                .get(&order)
                .and_then(|s| s.stages.get(stage_id))
                .map(|t| core.effective_priority(t).index())
                .unwrap_or(1),
            None => 1,
        }
    };
    (order, prio)
}

impl EngineHandle {
    pub fn open(dir: &Path, checkpoint_every: u64) -> Result<Self, KernelError> {
        Self::spawn(Engine::open(dir, checkpoint_every)?)
    }

    pub fn open_no_sync(dir: &Path, checkpoint_every: u64) -> Result<Self, KernelError> {
        Self::spawn(Engine::open_no_sync(dir, checkpoint_every)?)
    }

    fn spawn(mut core: Engine) -> Result<Self, KernelError> {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<Envelope>(QUEUE_CAPACITY);
        let feedback = sender.clone();
        let join = std::thread::Builder::new()
            .name("work-system-engine".to_string())
            .spawn(move || {
                let mut drain_n: usize = 16;
                let mut drain_window = std::time::Duration::from_millis(1);
                'outer: while let Ok(first) = receiver.recv() {
                    // group commit drain: 首筆 blocking recv 後 try_recv 收集至 N 上限或 T 窗口
                    let collect_start = std::time::Instant::now();
                    let mut batch: Vec<Envelope> = vec![first];
                    while batch.len() < drain_n {
                        match receiver.try_recv() {
                            Ok(env) => batch.push(env),
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                if collect_start.elapsed() >= drain_window {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_micros(100));
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                        }
                    }
                    if batch.len() >= drain_n {
                        drain_n = (drain_n * 2).min(256);
                        drain_window = (drain_window * 2).min(std::time::Duration::from_millis(8));
                    } else if batch.len() <= 2 {
                        drain_n = (drain_n / 2).max(16);
                        drain_window = (drain_window / 2).max(std::time::Duration::from_millis(1));
                    }
                    core.drain_n = drain_n;
                    core.drain_window_ms = drain_window.as_millis() as u64;
                    core.queue_peak = core.queue_peak.max(batch.len());
                    // 批內排序：(有效優先級, 同訂單首見序, 到達序)；同訂單同優先級保持到達序不倒置。
                    let mut first_seen: std::collections::HashMap<String, usize> =
                        std::collections::HashMap::new();
                    let mut keyed: Vec<(u8, usize, usize, Envelope)> =
                        Vec::with_capacity(batch.len());
                    for (idx, env) in batch.into_iter().enumerate() {
                        let (order_key, prio) = envelope_priority(&core, &env);
                        let first_idx = *first_seen.entry(order_key).or_insert(idx);
                        keyed.push((prio, first_idx, idx, env));
                    }
                    keyed.sort_by_key(|(prio, first_idx, idx, _)| (*prio, *first_idx, *idx));
                    let mut pending: Vec<(Job, JobReply)> = Vec::new();
                    for (_, _, _, env) in keyed {
                        match env {
                            Envelope::Job(job, reply) => pending.push((job, reply)),
                            Envelope::Batch(jobs, reply) => {
                                flush_pending_jobs(&mut core, &mut pending);
                                let n = jobs.len();
                                let _ = reply.send(core.send_batch(jobs));
                                core.jobs_done += n as u64;
                            }
                            Envelope::Close(reply) => {
                                flush_pending_jobs(&mut core, &mut pending);
                                let _ = reply.send(core.close());
                                break 'outer;
                            }
                            other => {
                                flush_pending_jobs(&mut core, &mut pending);
                                match other {
                                    Envelope::Board(order, reply) => {
                                        let _ = reply.send(core.board(&order));
                                    }
                                    Envelope::OrderSpec(order, reply) => {
                                        let _ = reply.send(core.order_spec(&order));
                                    }
                                    Envelope::Stats(reply) => {
                                        let _ = reply.send(core.stats());
                                    }
                                    Envelope::OrderIds(reply) => {
                                        let _ = reply.send(core.order_ids());
                                    }
                                    Envelope::Checkpoint(reply) => {
                                        let _ = reply.send(core.checkpoint());
                                    }
                                    Envelope::DoneStage {
                                        order,
                                        stage,
                                        reply,
                                    } => {
                                        let _ = reply.send(core.done_stage(&order, &stage));
                                    }
                                    Envelope::Settle {
                                        order,
                                        stage,
                                        session,
                                        reply,
                                    } => {
                                        let _ =
                                            reply.send(core.settle_as(&order, &stage, &session));
                                    }
                                    Envelope::SettleAll {
                                        order,
                                        stage,
                                        reply,
                                    } => {
                                        let _ = reply.send(core.settle_all(&order, &stage));
                                    }
                                    Envelope::ReleaseStage {
                                        order,
                                        stage,
                                        session,
                                        reason,
                                        reply,
                                    } => {
                                        let _ = reply.send(
                                            core.release_stage(&order, &stage, &session, &reason),
                                        );
                                    }
                                    Envelope::ProveAndDone {
                                        order,
                                        stage,
                                        reply,
                                    } => {
                                        let _ = reply.send(core.prove_and_done(&order, &stage));
                                    }
                                    Envelope::ReadyLines { line, reply } => {
                                        let _ = reply.send(core.ready_lines(&line));
                                    }
                                    Envelope::ProveStep {
                                        order,
                                        stage,
                                        reply,
                                    } => {
                                        let _ = reply.send(core.begin_prove(
                                            &order,
                                            &stage,
                                            feedback.clone(),
                                        ));
                                    }
                                    Envelope::ProofDone {
                                        order,
                                        stage,
                                        session,
                                        attempt,
                                        passed,
                                        quality,
                                        failure,
                                        failure_reason,
                                    } => {
                                        core.on_proof_done(
                                            &order,
                                            &stage,
                                            &session,
                                            attempt,
                                            ProofOutcome {
                                                passed,
                                                quality,
                                                failure,
                                                failure_reason,
                                            },
                                        );
                                    }
                                    Envelope::NextStep {
                                        order,
                                        stage,
                                        reply,
                                    } => {
                                        let _ = reply.send(core.next_step(&order, &stage));
                                    }
                                    Envelope::IntentState(reply) => {
                                        let _ = reply.send(core.intent_state());
                                    }
                                    Envelope::RegisterSigner {
                                        session,
                                        seed,
                                        reply,
                                    } => {
                                        core.register_session_signer(&session, seed);
                                        let _ = reply.send(());
                                    }
                                    Envelope::SessionSeed { session, reply } => {
                                        let _ = reply.send(core.session_seed(&session));
                                    }
                                    Envelope::SetProveTimeout(timeout) => {
                                        core.set_prove_timeout(timeout);
                                    }
                                    Envelope::Job(..)
                                    | Envelope::Batch(..)
                                    | Envelope::Close(_) => unreachable!("handled above"),
                                }
                            }
                        }
                    }
                    flush_pending_jobs(&mut core, &mut pending);
                }
            })
            .map_err(|e| KernelError::Io(IoFailure::from(e)))?;
        Ok(Self {
            sender,
            join: Some(join),
        })
    }

    fn call<T>(
        &self,
        make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope,
    ) -> Result<T, KernelError> {
        let (tx, rx) = std::sync::mpsc::channel();
        match classify_send(self.sender.try_send(make(tx))) {
            SendOutcome::Sent => {}
            SendOutcome::Full(_) => {
                return Err(KernelError::QueueFull(IoFailure::message(
                    "engine mailbox is full".to_string(),
                )));
            }
            SendOutcome::Disconnected => {
                return Err(KernelError::Broken(IoFailure::message(
                    "engine actor stopped".to_string(),
                )));
            }
        }
        rx.recv().map_err(|_| {
            KernelError::Broken(IoFailure::message("engine actor stopped".to_string()))
        })
    }

    fn call_blocking<T>(
        &self,
        make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope,
    ) -> Result<T, KernelError> {
        self.call_blocking_with_timeout(make, CALL_BLOCKING_TIMEOUT)
    }

    fn call_blocking_with_timeout<T>(
        &self,
        make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope,
        budget: std::time::Duration,
    ) -> Result<T, KernelError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut envelope = make(tx);
        let deadline = std::time::Instant::now() + budget;
        loop {
            match classify_send(self.sender.try_send(envelope)) {
                SendOutcome::Sent => break,
                SendOutcome::Full(returned) => {
                    envelope = returned;
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        return Err(KernelError::QueueFull(IoFailure::message(
                            "engine mailbox is full (read wait timed out)".to_string(),
                        )));
                    }
                    std::thread::sleep((deadline - now).min(std::time::Duration::from_millis(1)));
                }
                SendOutcome::Disconnected => {
                    return Err(KernelError::Broken(IoFailure::message(
                        "engine actor stopped".to_string(),
                    )));
                }
            }
        }
        rx.recv().map_err(|_| {
            KernelError::Broken(IoFailure::message("engine actor stopped".to_string()))
        })
    }

    pub fn send(&self, job: Job) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::Job(job, tx))?
    }

    pub fn apply_intent(&self, event: crate::intent::Event) -> Result<Option<String>, KernelError> {
        self.send(Job {
            command_id: Engine::next_command_id(),
            command: Command::Intent(IntentCmd {
                event: Box::new(event),
            }),
            order: String::new(),
        })
    }

    pub fn intent_state(&self) -> Result<crate::intent::State, KernelError> {
        self.call_blocking(Envelope::IntentState)
    }

    pub fn register_session_signer(
        &self,
        session: &str,
        seed: [u8; 32],
    ) -> Result<(), KernelError> {
        self.call(|tx| Envelope::RegisterSigner {
            session: session.to_string(),
            seed,
            reply: tx,
        })
    }

    pub fn session_seed(&self, session: &str) -> Result<Option<[u8; 32]>, KernelError> {
        self.call(|tx| Envelope::SessionSeed {
            session: session.to_string(),
            reply: tx,
        })
    }

    pub fn send_batch(&self, jobs: Vec<Job>) -> Vec<Result<Option<String>, KernelError>> {
        let count = jobs.len();
        match self.call(|tx| Envelope::Batch(jobs, tx)) {
            Ok(results) => results,
            Err(e) => (0..count).map(|_| Err(e.clone())).collect(),
        }
    }

    pub fn board(
        &self,
        order: &str,
    ) -> Result<std::sync::Arc<BTreeMap<String, Task>>, KernelError> {
        self.call_blocking(|tx| Envelope::Board(order.to_string(), tx))
    }

    pub fn order_spec(
        &self,
        order: &str,
    ) -> Result<Option<crate::orderdef::OrderSpec>, KernelError> {
        self.call_blocking(|tx| Envelope::OrderSpec(order.to_string(), tx))
    }

    pub fn stats(&self) -> Result<(u64, usize, usize, String), KernelError> {
        self.call_blocking(Envelope::Stats)
    }

    pub fn order_ids(&self) -> Result<Vec<String>, KernelError> {
        self.call_blocking(Envelope::OrderIds)
    }

    pub fn checkpoint(&self) -> Result<(), KernelError> {
        self.call(Envelope::Checkpoint)?
    }

    pub fn done_stage(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::DoneStage {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn settle(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.settle_as(order, stage, "")
    }

    pub fn settle_as(
        &self,
        order: &str,
        stage: &str,
        session: &str,
    ) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::Settle {
            order: order.to_string(),
            stage: stage.to_string(),
            session: session.to_string(),
            reply: tx,
        })?
    }

    pub fn settle_all(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::SettleAll {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn release_stage(
        &self,
        order: &str,
        stage: &str,
        session: &str,
        reason: &str,
    ) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ReleaseStage {
            order: order.to_string(),
            stage: stage.to_string(),
            session: session.to_string(),
            reason: reason.to_string(),
            reply: tx,
        })?
    }

    pub fn prove_and_done(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ProveAndDone {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn ready_lines(&self, line: &str) -> Result<Vec<String>, KernelError> {
        self.call_blocking(|tx| Envelope::ReadyLines {
            line: line.to_string(),
            reply: tx,
        })
    }

    pub fn set_prove_timeout(&self, timeout: std::time::Duration) -> Result<(), KernelError> {
        match classify_send(self.sender.try_send(Envelope::SetProveTimeout(timeout))) {
            SendOutcome::Sent => Ok(()),
            SendOutcome::Full(_) => Err(KernelError::QueueFull(IoFailure::message(
                "engine mailbox is full".to_string(),
            ))),
            SendOutcome::Disconnected => Err(KernelError::Broken(IoFailure::message(
                "engine actor stopped".to_string(),
            ))),
        }
    }

    pub fn prove_step(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ProveStep {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn next_step(&self, order: &str, stage: &str) -> Result<Option<Step>, KernelError> {
        self.call(|tx| Envelope::NextStep {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })
    }

    pub fn close(&mut self) -> Result<(), KernelError> {
        let result = self.call(Envelope::Close)?;
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disconnected_handle() -> EngineHandle {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(4);
        drop(rx);
        EngineHandle {
            sender: tx,
            join: None,
        }
    }

    #[test]
    fn read_path_returns_err_when_actor_gone_not_panic() {
        let h = disconnected_handle();
        assert!(
            matches!(h.board("900"), Err(KernelError::Broken(_))),
            "board must return Err, not panic"
        );
        assert!(matches!(h.stats(), Err(KernelError::Broken(_))));
        assert!(matches!(h.order_ids(), Err(KernelError::Broken(_))));
        assert!(matches!(h.ready_lines(""), Err(KernelError::Broken(_))));
        assert!(matches!(h.intent_state(), Err(KernelError::Broken(_))));
        assert!(matches!(
            h.next_step("900", "s1"),
            Err(KernelError::Broken(_))
        ));
    }

    #[test]
    fn call_blocking_queue_full_is_bounded_by_budget() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Envelope>(1);
        let (rtx, _rrx) = std::sync::mpsc::channel();
        tx.try_send(Envelope::Stats(rtx)).unwrap();
        let h = EngineHandle {
            sender: tx,
            join: None,
        };
        let started = std::time::Instant::now();
        let r = h.call_blocking_with_timeout(Envelope::Stats, std::time::Duration::from_millis(60));
        let elapsed = started.elapsed();
        assert!(
            matches!(r, Err(KernelError::QueueFull(_))),
            "full queue must yield QueueFull: {r:?}"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "wait must be bounded, took {elapsed:?}"
        );
        drop(rx);
    }

    #[test]
    fn read_path_normal_board_still_works() {
        let dir = std::env::temp_dir().join(format!("ws-actor-readpath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let h = EngineHandle::open_no_sync(&dir, 1_000_000_000).unwrap();
        assert!(h.board("900").map(|b| b.is_empty()).unwrap_or(false));
        assert!(h.stats().is_ok());
        assert!(
            h.order_ids().unwrap().contains(&"900".to_string()),
            "seeded order visible via Result read path"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

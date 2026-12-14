use super::*;

pub struct EngineHandle {
    pub(crate) sender: std::sync::mpsc::SyncSender<Envelope>,
    pub(crate) join: Option<std::thread::JoinHandle<()>>,
}

pub(crate) const QUEUE_CAPACITY: usize = 1024;


#[allow(clippy::large_enum_variant)]
pub(crate) enum SendOutcome {
    Sent,
    Full(Envelope),
    Disconnected,
}

pub(crate) fn classify_send(result: Result<(), std::sync::mpsc::TrySendError<Envelope>>) -> SendOutcome {
    match result {
        Ok(()) => SendOutcome::Sent,
        Err(std::sync::mpsc::TrySendError::Full(envelope)) => SendOutcome::Full(envelope),
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => SendOutcome::Disconnected,
    }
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
                while let Ok(env) = receiver.recv() {
                    match env {
                        Envelope::Job(job, reply) => {
                            let _ = reply.send(core.send(job));
                        }
                        Envelope::Batch(jobs, reply) => {
                            let _ = reply.send(core.send_batch(jobs));
                        }
                        Envelope::Board(order, reply) => {
                            let _ = reply.send(core.board(&order));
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
                        Envelope::Close(reply) => {
                            let _ = reply.send(core.close());
                            break;
                        }
                        Envelope::DoneStage { order, stage, reply } => {
                            let _ = reply.send(core.done_stage(&order, &stage));
                        }
                        Envelope::Settle { order, stage, session, reply } => {
                            let _ = reply.send(core.settle_as(&order, &stage, &session));
                        }
                        Envelope::SettleAll { order, stage, reply } => {
                            let _ = reply.send(core.settle_all(&order, &stage));
                        }
                        Envelope::ReleaseStage {
                            order,
                            stage,
                            session,
                            reason,
                            reply,
                        } => {
                            let _ = reply.send(core.release_stage(&order, &stage, &session, &reason));
                        }
                        Envelope::ProveAndDone { order, stage, reply } => {
                            let _ = reply.send(core.prove_and_done(&order, &stage));
                        }
                        Envelope::ReadyLines { line, reply } => {
                            let _ = reply.send(core.ready_lines(&line));
                        }
                        Envelope::ProveStep { order, stage, reply } => {
                            let _ = reply.send(core.begin_prove(&order, &stage, feedback.clone()));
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
                            core.on_proof_done(&order, &stage, &session, attempt, ProofOutcome { passed, quality, failure, failure_reason });
                        }
                        Envelope::NextStep { order, stage, reply } => {
                            let _ = reply.send(core.next_step(&order, &stage));
                        }
                        Envelope::IntentState(reply) => {
                            let _ = reply.send(core.intent_state());
                        }
                        Envelope::RegisterSigner { session, seed, reply } => {
                            core.register_session_signer(&session, seed);
                            let _ = reply.send(());
                        }
                        Envelope::SessionSeed { session, reply } => {
                            let _ = reply.send(core.session_seed(&session));
                        }
                        Envelope::SetProveTimeout(timeout) => {
                            core.set_prove_timeout(timeout);
                        }
                    }
                }
            })
            .map_err(|e| KernelError::Io(IoFailure::from(e)))?;
        Ok(Self {
            sender,
            join: Some(join),
        })
    }

    fn call<T>(&self, make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope) -> Result<T, KernelError> {
        let (tx, rx) = std::sync::mpsc::channel();
        match classify_send(self.sender.try_send(make(tx))) {
            SendOutcome::Sent => {}
            SendOutcome::Full(_) => return Err(KernelError::QueueFull(IoFailure::message("engine mailbox is full".to_string()))),
            SendOutcome::Disconnected => {
                return Err(KernelError::Broken(IoFailure::message("engine actor stopped".to_string())));
            }
        }
        rx.recv()
            .map_err(|_| KernelError::Broken(IoFailure::message("engine actor stopped".to_string())))
    }

    fn call_blocking<T>(&self, make: impl FnOnce(std::sync::mpsc::Sender<T>) -> Envelope) -> Result<T, KernelError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut envelope = make(tx);
        loop {
            match classify_send(self.sender.try_send(envelope)) {
                SendOutcome::Sent => break,
                SendOutcome::Full(returned) => {
                    envelope = returned;
                    std::thread::yield_now();
                }
                SendOutcome::Disconnected => {
                    return Err(KernelError::Broken(IoFailure::message("engine actor stopped".to_string())));
                }
            }
        }
        rx.recv()
            .map_err(|_| KernelError::Broken(IoFailure::message("engine actor stopped".to_string())))
    }

    pub fn send(&self, job: Job) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::Job(job, tx))?
    }

    pub fn apply_intent(&self, event: crate::intent::Event) -> Result<Option<String>, KernelError> {
        self.send(Job {
            command_id: Engine::next_command_id(),
            command: Command::Intent(IntentCmd { event: Box::new(event) }),
            order: String::new(),
        })
    }

    pub fn intent_state(&self) -> crate::intent::State {
        self.call_blocking(Envelope::IntentState).expect("engine actor stopped")
    }

    pub fn register_session_signer(&self, session: &str, seed: [u8; 32]) -> Result<(), KernelError> {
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

    pub fn board(&self, order: &str) -> std::sync::Arc<BTreeMap<String, Task>> {
        self.call_blocking(|tx| Envelope::Board(order.to_string(), tx))
            .expect("engine actor stopped")
    }

    pub fn stats(&self) -> (u64, usize, usize, String) {
        self.call_blocking(Envelope::Stats).expect("engine actor stopped")
    }

    pub fn order_ids(&self) -> Vec<String> {
        self.call_blocking(Envelope::OrderIds).expect("engine actor stopped")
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

    pub fn settle_as(&self, order: &str, stage: &str, session: &str) -> Result<Option<String>, KernelError> {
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

    pub fn release_stage(&self, order: &str, stage: &str, session: &str, reason: &str) -> Result<Option<String>, KernelError> {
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

    pub fn ready_lines(&self, line: &str) -> Vec<String> {
        self.call_blocking(|tx| Envelope::ReadyLines {
            line: line.to_string(),
            reply: tx,
        })
        .expect("engine actor stopped")
    }

    pub fn set_prove_timeout(&self, timeout: std::time::Duration) -> Result<(), KernelError> {
        match classify_send(self.sender.try_send(Envelope::SetProveTimeout(timeout))) {
            SendOutcome::Sent => Ok(()),
            SendOutcome::Full(_) => Err(KernelError::QueueFull(IoFailure::message("engine mailbox is full".to_string()))),
            SendOutcome::Disconnected => Err(KernelError::Broken(IoFailure::message("engine actor stopped".to_string()))),
        }
    }

    pub fn prove_step(&self, order: &str, stage: &str) -> Result<Option<String>, KernelError> {
        self.call(|tx| Envelope::ProveStep {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })?
    }

    pub fn next_step(&self, order: &str, stage: &str) -> Option<Step> {
        self.call(|tx| Envelope::NextStep {
            order: order.to_string(),
            stage: stage.to_string(),
            reply: tx,
        })
        .expect("engine actor stopped")
    }

    pub fn close(&mut self) -> Result<(), KernelError> {
        let result = self.call(Envelope::Close)?;
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        result
    }
}

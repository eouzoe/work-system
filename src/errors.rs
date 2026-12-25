use crate::model::Refusal;
use std::fmt;

#[derive(Clone, Debug)]
pub struct IoFailure {
    pub kind: std::io::ErrorKind,
    pub message: String,
}

impl IoFailure {
    pub fn new(kind: std::io::ErrorKind, message: String) -> Self {
        Self { kind, message }
    }

    pub fn message(message: String) -> Self {
        Self {
            kind: std::io::ErrorKind::Other,
            message,
        }
    }
}

impl From<std::io::Error> for IoFailure {
    fn from(e: std::io::Error) -> Self {
        Self {
            kind: e.kind(),
            message: e.to_string(),
        }
    }
}

impl fmt::Display for IoFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind_to_str(), self.message)
    }
}

impl IoFailure {
    fn kind_to_str(&self) -> &'static str {
        match self.kind {
            std::io::ErrorKind::NotFound => "not-found",
            std::io::ErrorKind::PermissionDenied => "permission-denied",
            std::io::ErrorKind::AlreadyExists => "already-exists",
            std::io::ErrorKind::StorageFull => "storage-full",
            _ => "io",
        }
    }
}

#[derive(Clone, Debug)]
pub enum KernelError {
    Refusal(Refusal),
    Io(IoFailure),
    JournalCorrupt { line: usize, detail: String },
    HashChainBroken { seq: u64, version: u64 },
    UnverifiableEpoch { epoch: u32 },
    UnsupportedVersion { version: u64 },
    SecretCorrupt,
    Checkpoint(IoFailure),
    FlushFailed(IoFailure),
    Broken(IoFailure),
    QueueFull(IoFailure),
    Ship(IoFailure),
    Snapshot(IoFailure),
}

impl From<std::io::Error> for KernelError {
    fn from(e: std::io::Error) -> Self {
        KernelError::Io(IoFailure::from(e))
    }
}

impl From<Refusal> for KernelError {
    fn from(r: Refusal) -> Self {
        KernelError::Refusal(r)
    }
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KernelError::Refusal(r) => write!(f, "{}", r.render()),
            KernelError::Io(e) => write!(f, "io: {e}"),
            KernelError::JournalCorrupt { line, detail } => {
                write!(f, "journal corrupt at line {line}: {detail}")
            }
            KernelError::HashChainBroken { seq, version } => {
                if *version < 3 {
                    write!(
                        f,
                        "journal hash chain broken at seq {seq}（v{version} 行：可能是舊形狀 journal，請先跑 journal-migrate 遷移至 v3 後再啟動）"
                    )
                } else {
                    write!(f, "journal hash chain broken at seq {seq}")
                }
            }
            KernelError::UnverifiableEpoch { epoch } => {
                write!(f, "journal epoch {epoch} outside the accepted key ring")
            }
            KernelError::UnsupportedVersion { version } => {
                write!(f, "journal version {version} unsupported")
            }
            KernelError::SecretCorrupt => write!(f, "secret corrupt: expected 32 bytes"),
            KernelError::Checkpoint(e) => write!(f, "checkpoint failed: {e}"),
            KernelError::FlushFailed(e) => write!(f, "flush failed: {e}"),
            KernelError::Broken(e) => write!(f, "engine broken: {e}"),
            KernelError::QueueFull(e) => write!(f, "queue full: {e}"),
            KernelError::Ship(e) => write!(f, "ship failed: {e}"),
            KernelError::Snapshot(e) => write!(f, "snapshot failed: {e}"),
        }
    }
}

impl std::error::Error for KernelError {}

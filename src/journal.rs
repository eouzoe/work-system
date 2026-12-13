//! Journal storage behind a trait (order 133 storageroot, first slice).
//!
//! The engine appends whole batches as text payloads and reads the
//! full journal back for replay. Two implementations: FileJournal
//! (the legacy journal.log path, still the on-disk fallback when no
//! mmaplog segments exist) and MemoryJournal (volatile, for tests and
//! embedding). The mmaplog path keeps its own watermark/rotation
//! semantics and is not behind this trait yet.

use crate::errors::KernelError;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub trait Journal: Send {
    fn append(&mut self, payload: &str) -> Result<(), KernelError>;
    /// fdatasync-grade durability point for key-node batches.
    fn sync(&mut self) -> Result<(), KernelError>;
    fn read_all(&self) -> String;
    /// Drop all journaled content (called after checkpoint seals it).
    fn reset(&mut self) -> Result<(), KernelError>;
}

pub struct FileJournal {
    file: File,
    path: PathBuf,
}

impl FileJournal {
    pub fn open(path: &Path) -> Result<Self, KernelError> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }
}

impl Journal for FileJournal {
    fn append(&mut self, payload: &str) -> Result<(), KernelError> {
        self.file.write_all(payload.as_bytes())?;
        Ok(())
    }

    fn sync(&mut self) -> Result<(), KernelError> {
        self.file.sync_data()?;
        Ok(())
    }

    fn read_all(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap_or_default()
    }

    fn reset(&mut self) -> Result<(), KernelError> {
        let mut f = OpenOptions::new().write(true).truncate(true).open(&self.path)?;
        f.write_all(&[])?;
        drop(f);
        self.file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryJournal {
    buf: String,
}

impl MemoryJournal {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Journal for MemoryJournal {
    fn append(&mut self, payload: &str) -> Result<(), KernelError> {
        self.buf.push_str(payload);
        Ok(())
    }

    fn sync(&mut self) -> Result<(), KernelError> {
        Ok(())
    }

    fn read_all(&self) -> String {
        self.buf.clone()
    }

    fn reset(&mut self) -> Result<(), KernelError> {
        self.buf.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_journal_roundtrip_and_reset() {
        let mut j = MemoryJournal::new();
        j.append("a\nb\n").expect("append");
        assert_eq!(j.read_all(), "a\nb\n");
        j.reset().expect("reset");
        assert_eq!(j.read_all(), "");
    }

    #[test]
    fn file_journal_roundtrip_and_reset() {
        let path = std::env::temp_dir().join(format!("ws-journal-test-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut j = FileJournal::open(&path).expect("open");
        j.append("x\ny\n").expect("append");
        assert_eq!(j.read_all(), "x\ny\n");
        j.reset().expect("reset");
        assert_eq!(j.read_all(), "");
        drop(j);
        let _ = std::fs::remove_file(&path);
    }
}

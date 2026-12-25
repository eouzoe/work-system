use crate::errors::{IoFailure, KernelError};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub trait Journal: Send {
    fn append(&mut self, payload: &str) -> Result<(), KernelError>;
    fn sync(&mut self) -> Result<(), KernelError>;
    fn read_all(&self) -> String;
    fn reset(&mut self) -> Result<(), KernelError>;
    fn gc_segments(&mut self, checkpoint_seq: u64) -> Result<(), KernelError> {
        let _ = checkpoint_seq;
        self.reset()
    }
    fn is_file_journal(&self) -> bool {
        false
    }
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
        let mut f = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&self.path)?;
        f.write_all(&[])?;
        drop(f);
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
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

pub struct MmapJournal {
    log: crate::mmaplog::MmapLog,
}

impl MmapJournal {
    pub fn open(dir: &Path) -> Result<Self, KernelError> {
        Ok(Self {
            log: crate::mmaplog::MmapLog::open(dir)
                .map_err(|e| KernelError::FlushFailed(IoFailure::message(e.to_string())))?,
        })
    }
}

impl Journal for MmapJournal {
    fn append(&mut self, payload: &str) -> Result<(), KernelError> {
        for line in payload.lines() {
            self.log.append_with_rotate(line.as_bytes()).map_err(|e| {
                KernelError::FlushFailed(IoFailure::message(format!("mmaplog-append-failed:{e}")))
            })?;
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), KernelError> {
        self.log.sync_key().map_err(|e| {
            KernelError::FlushFailed(IoFailure::message(format!("mmaplog-sync-failed:{e}")))
        })?;
        Ok(())
    }

    fn read_all(&self) -> String {
        self.log
            .recover_volatile()
            .iter()
            .map(|(_, p)| String::from_utf8_lossy(p).to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn reset(&mut self) -> Result<(), KernelError> {
        self.log
            .rotate()
            .map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?;
        Ok(())
    }

    fn gc_segments(&mut self, checkpoint_seq: u64) -> Result<(), KernelError> {
        self.log
            .gc_sealed_through(checkpoint_seq)
            .map_err(|e| KernelError::Checkpoint(IoFailure::message(e.to_string())))?;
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

//! Acceptance runner (T5): execute every command acceptance of a
//! checked contract and capture evidence bound to its output.
//!
//! Each entry records the exact run string, exit code, stdout text,
//! SHA-256(stdout), and duration. A failing or timed-out command
//! still produces evidence (exit_code != 0, or -1 on timeout/signal);
//! the verdict decides acceptance. Commands run via `sh -c` in the
//! given working directory with a timeout (default 60s, fail-closed:
//! the child is killed and exit_code recorded as -1).
//!
//! Stdout fidelity note: evidence stores stdout as lossy UTF-8 and
//! the hash is computed over that lossy text, so evidence is always
//! self-consistent (non-UTF-8 bytes are replaced, never silently
//! mismatch). Stderr goes to /dev/null in this MVP (schema has no
//! stderr field; see REPORT v2). Timeout kills only the direct
//! `sh` child: background grandchildren may outlive it (they hold
//! the temp file open but never block the wait path); process-group
//! kill is a v2 item.

use std::fmt;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::contract::verdict::{EVIDENCE_SCHEMA, EvidenceBundle, EvidenceEntry, sha256_hex};
use crate::contract::{AcKind, RawContract, check};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub enum RunnerError {
    ContractInvalid,
    Spawn(io::Error),
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunnerError::ContractInvalid => write!(f, "contract fails check"),
            RunnerError::Spawn(e) => write!(f, "spawn failed: {e}"),
        }
    }
}

impl std::error::Error for RunnerError {}

static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn run_one(run: &str, cwd: &Path, timeout: Duration) -> Result<(i64, Vec<u8>, u64), RunnerError> {
    let start = Instant::now();
    // Stdout goes to a temp file, not a pipe: a killed shell's
    // grandchildren may inherit a pipe and block a reader thread
    // forever; a file never blocks the wait path. Created with
    // create_new (no symlink following / truncation of existing
    // files) and removed on every exit path.
    let mut last_err: Option<io::Error> = None;
    let mut created: Option<(std::path::PathBuf, std::fs::File)> = None;
    for _ in 0..16 {
        let n = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = std::env::temp_dir().join(format!(
            "intent-contract-run-{}-{nanos}-{n}.out",
            std::process::id()
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(f) => {
                created = Some((tmp_path, f));
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let (tmp_path, out_file) = match created {
        Some(pair) => pair,
        None => {
            return Err(RunnerError::Spawn(
                last_err.unwrap_or_else(|| io::Error::other("no temp file")),
            ));
        }
    };
    let outcome = (|| {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(run)
            .current_dir(cwd)
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::null())
            .spawn()
            .map_err(RunnerError::Spawn)?;
        let mut timed_out = false;
        let status = loop {
            match child.try_wait().map_err(RunnerError::Spawn)? {
                Some(s) => break Some(s),
                None => {
                    if start.elapsed() >= timeout {
                        timed_out = true;
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        };
        Ok::<(bool, Option<std::process::ExitStatus>), RunnerError>((timed_out, status))
    })();
    let stdout = std::fs::read(&tmp_path).unwrap_or_default();
    let _ = std::fs::remove_file(&tmp_path);
    let (timed_out, status) = outcome?;
    let exit_code = if timed_out {
        -1
    } else {
        status.and_then(|s| s.code()).unwrap_or(-1)
    };
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok((i64::from(exit_code), stdout, duration_ms))
}

/// Execute all command acceptances in contract order and collect
/// evidence. Refuses (fail-closed) when the contract does not pass
/// `check` -- evidence for an invalid contract is never produced.
pub fn run_contract(c: &RawContract, cwd: &Path) -> Result<EvidenceBundle, RunnerError> {
    run_contract_with_timeout(c, cwd, DEFAULT_TIMEOUT)
}

pub fn run_contract_with_timeout(
    c: &RawContract,
    cwd: &Path,
    timeout: Duration,
) -> Result<EvidenceBundle, RunnerError> {
    if !check(c) {
        return Err(RunnerError::ContractInvalid);
    }
    let mut entries = Vec::new();
    for acc in &c.accs {
        let AcKind::Command { run } = &acc.kind else {
            continue;
        };
        let (exit_code, raw_stdout, duration_ms) = run_one(run, cwd, timeout)?;
        // Lossy UTF-8 is the stored form; hash is over the stored
        // text so runner-produced evidence always re-verifies.
        let stdout = String::from_utf8_lossy(&raw_stdout).into_owned();
        entries.push(EvidenceEntry {
            aid: acc.aid,
            run: run.clone(),
            exit_code,
            stdout_sha256: sha256_hex(stdout.as_bytes()),
            stdout,
            duration_ms,
        });
    }
    Ok(EvidenceBundle {
        schema: EVIDENCE_SCHEMA.to_string(),
        entries,
    })
}

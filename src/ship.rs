use crate::errors::{IoFailure, KernelError};
use crate::snapshot::{self, ManifestEntry};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn git(repo: &Path, args: &[&str]) -> Result<String, KernelError> {
    let out = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .map_err(|e| KernelError::Ship(IoFailure::message(format!("git spawn failed: {e}"))))?;
    if !out.status.success() {
        return Err(KernelError::Ship(IoFailure::message(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn load_baseline(repo: &Path) -> Option<BTreeMap<String, ManifestEntry>> {
    let text = std::fs::read_to_string(repo.join(".wsrust/manifest.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn touched_vs_head(
    repo: &Path,
    manifest: &BTreeMap<String, ManifestEntry>,
    head: &str,
) -> Result<BTreeSet<String>, KernelError> {
    let mut touched = BTreeSet::new();
    let listing = git(repo, &["ls-tree", "-r", "--name-only", "HEAD"])?;
    let head_files: Vec<String> = listing
        .lines()
        .filter(|l| !l.is_empty())
        .map(|s| s.to_string())
        .collect();
    for path in &head_files {
        if !manifest.contains_key(path) {
            touched.insert(path.clone());
        }
    }
    let mut child = Command::new("git")
        .current_dir(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| {
            KernelError::Ship(IoFailure::message(format!("cat-file spawn failed: {e}")))
        })?;
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut paths: Vec<String> = manifest.keys().cloned().collect();
    paths.sort();
    for path in &paths {
        writeln!(stdin, "HEAD:{path}").map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
        stdin
            .flush()
            .map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
        let mut header = String::new();
        reader
            .read_line(&mut header)
            .map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
        let header = header.trim();
        if header.ends_with(" missing") {
            touched.insert(path.clone());
            continue;
        }
        let size: usize = header
            .split_whitespace()
            .last()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| {
                KernelError::Ship(IoFailure::message(format!("cat-file bad header: {header}")))
            })?;
        let mut buf = vec![0u8; size];
        reader
            .read_exact(&mut buf)
            .map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
        let mut nl = [0u8; 1];
        reader
            .read_exact(&mut nl)
            .map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
        if manifest[path].hash.as_deref() != Some(sha256_hex(&buf).as_str()) {
            touched.insert(path.clone());
        }
    }
    drop(stdin);
    let status = child
        .wait()
        .map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
    if !status.success() {
        return Err(KernelError::Ship(IoFailure::message(
            "cat-file exited nonzero".to_string(),
        )));
    }
    let _ = head;
    Ok(touched)
}

pub fn materialize_commit(repo: &Path, message: &str) -> Result<String, KernelError> {
    if !repo.join(".git").exists() {
        return Err(KernelError::Ship(IoFailure::message(format!(
            "not a git repository: {}",
            repo.display()
        ))));
    }
    let state_dir = repo.join(".wsrust");
    let blob_dir = state_dir.join("blobs");
    std::fs::create_dir_all(&blob_dir).map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
    let baseline = load_baseline(repo);
    let outcome = snapshot::scan(
        repo,
        baseline.as_ref().unwrap_or(&BTreeMap::new()),
        &blob_dir,
    )?;
    let head = git(repo, &["rev-parse", "--verify", "HEAD"]).ok();
    let touched: BTreeSet<String> = match (&baseline, &head) {
        (Some(base), _) => snapshot::touched(base, &outcome.manifest),
        (None, Some(head)) => touched_vs_head(repo, &outcome.manifest, head)?,
        (None, None) => outcome.manifest.keys().cloned().collect(),
    };
    if touched.is_empty() {
        return Err(KernelError::Ship(IoFailure::message(
            "no changes against HEAD".to_string(),
        )));
    }
    let mut add_args: Vec<&str> = vec!["add", "-A", "--"];
    for p in &touched {
        add_args.push(p.as_str());
    }
    git(repo, &add_args)?;
    let tree = git(repo, &["write-tree"])?;
    let commit = match &head {
        Some(parent) => git(repo, &["commit-tree", &tree, "-p", parent, "-m", message])?,
        None => git(repo, &["commit-tree", &tree, "-m", message])?,
    };
    git(repo, &["update-ref", "HEAD", &commit])?;
    let manifest_json = serde_json::to_string(&outcome.manifest)
        .map_err(|e| KernelError::Ship(IoFailure::message(e.to_string())))?;
    std::fs::write(state_dir.join("manifest.json"), manifest_json)
        .map_err(|e| KernelError::Ship(IoFailure::from(e)))?;
    Ok(commit)
}

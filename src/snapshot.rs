use crate::errors::{IoFailure, KernelError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestEntry {
    pub size: u64,
    pub mtime_ns: i128,
    pub ctime_ns: i128,
    pub mode: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

#[derive(Default, Debug)]
pub struct ScanOutcome {
    pub manifest: BTreeMap<String, ManifestEntry>,
    pub hashed: usize,
    pub reused: usize,
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn walk(root: &Path, out: &mut Vec<PathBuf>, fenced: bool) -> Result<(), KernelError> {
    let mut builder = ignore::WalkBuilder::new(root);
    if fenced {
        builder
            .standard_filters(false)
            .hidden(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false)
            .require_git(false)
            .follow_links(false);
    } else {
        builder
            .standard_filters(true)
            .hidden(false)
            .follow_links(false)
            .parents(false)
            .hidden(false)
            .require_git(false);
    }
    for entry in builder.build() {
        let entry = entry.map_err(|e| KernelError::Snapshot(IoFailure::message(e.to_string())))?;
        let path = entry.path().to_path_buf();
        if path == root {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| {
                KernelError::Snapshot(IoFailure::message(format!(
                    "strip prefix {}: {e}",
                    path.display()
                )))
            })?
            .to_string_lossy()
            .to_string();
        let excluded = if fenced {
            rel.split('/').any(|c| {
                matches!(
                    c,
                    ".git" | ".jj" | ".work-system-rust" | ".wsrust" | "target"
                )
            })
        } else {
            rel == ".wsrust"
                || rel.starts_with(".wsrust/")
                || rel == ".work-system-rust"
                || rel.starts_with(".work-system-rust/")
                || rel.split('/').any(|c| c == ".git")
        };
        if excluded {
            continue;
        }
        let is_symlink = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if is_symlink || path.is_file() {
            out.push(path);
        }
    }
    out.sort();
    Ok(())
}

pub fn scan(
    root: &Path,
    baseline: &BTreeMap<String, ManifestEntry>,
    blob_dir: &Path,
) -> Result<ScanOutcome, KernelError> {
    scan_with(root, baseline, blob_dir, false)
}

pub fn scan_fenced(
    root: &Path,
    baseline: &BTreeMap<String, ManifestEntry>,
    blob_dir: &Path,
) -> Result<ScanOutcome, KernelError> {
    scan_with(root, baseline, blob_dir, true)
}

fn scan_with(
    root: &Path,
    baseline: &BTreeMap<String, ManifestEntry>,
    blob_dir: &Path,
    fenced: bool,
) -> Result<ScanOutcome, KernelError> {
    let mut files = Vec::new();
    walk(root, &mut files, fenced)?;
    let mut outcome = ScanOutcome::default();
    for path in files {
        let rel = path
            .strip_prefix(root)
            .map_err(|e| {
                KernelError::Snapshot(IoFailure::message(format!(
                    "strip prefix {}: {e}",
                    path.display()
                )))
            })?
            .to_string_lossy()
            .to_string();
        let is_symlink = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let meta = if is_symlink {
            std::fs::symlink_metadata(&path)
                .map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?
        } else {
            std::fs::metadata(&path).map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?
        };
        let entry_now = ManifestEntry {
            size: meta.len(),
            mtime_ns: meta.mtime() as i128 * 1_000_000_000 + meta.mtime_nsec() as i128,
            ctime_ns: meta.ctime() as i128 * 1_000_000_000 + meta.ctime_nsec() as i128,
            mode: meta.mode(),
            hash: None,
        };
        let reuse = baseline.get(&rel).filter(|b| {
            b.size == entry_now.size
                && b.mtime_ns == entry_now.mtime_ns
                && b.ctime_ns == entry_now.ctime_ns
                && b.hash.is_some()
        });
        let mut entry = entry_now;
        if let Some(b) = reuse {
            entry.hash = b.hash.clone();
            outcome.reused += 1;
        } else if is_symlink {
            let target =
                std::fs::read_link(&path).map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
            entry.hash = Some(sha256_hex(target.to_string_lossy().as_bytes()));
            outcome.hashed += 1;
        } else {
            let bytes =
                std::fs::read(&path).map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
            let hash = sha256_hex(&bytes);
            let blob_path = blob_dir.join(&hash[..2]).join(&hash);
            if !blob_path.exists() {
                std::fs::create_dir_all(blob_path.parent().unwrap())
                    .map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
                std::fs::write(&blob_path, &bytes)
                    .map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
            }
            entry.hash = Some(hash);
            outcome.hashed += 1;
        }
        outcome.manifest.insert(rel, entry);
    }
    Ok(outcome)
}

fn is_vcs_metadata(path: &str) -> bool {
    // .jj/ 與 .git/ 是 VCS 內部狀態而非工作區交付物，排除於淨化 diff 外
    // （舊基線可能已含 .jj 目錄條目，過濾同時涵蓋舊基線的增刪）。
    path.split('/').any(|c| matches!(c, ".jj" | ".git"))
}

pub fn touched(
    baseline: &BTreeMap<String, ManifestEntry>,
    current: &BTreeMap<String, ManifestEntry>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (path, entry) in current {
        if is_vcs_metadata(path) {
            continue;
        }
        match baseline.get(path) {
            None => {
                out.insert(path.clone());
            }
            Some(b) if b.hash != entry.hash => {
                out.insert(path.clone());
            }
            _ => {}
        }
    }
    for path in baseline.keys() {
        if !current.contains_key(path) && !is_vcs_metadata(path) {
            out.insert(path.clone());
        }
    }
    out
}

pub fn collect_garbage(
    blob_dir: &Path,
    keep: &std::collections::BTreeSet<String>,
) -> Result<usize, KernelError> {
    let mut removed = 0usize;
    if !blob_dir.exists() {
        return Ok(0);
    }
    for prefix in
        std::fs::read_dir(blob_dir).map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?
    {
        let prefix = prefix.map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
        if !prefix.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        for entry in std::fs::read_dir(prefix.path())
            .map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?
        {
            let entry = entry.map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
            let hash = entry.file_name().to_string_lossy().to_string();
            if !keep.contains(&hash) {
                std::fs::remove_file(entry.path())
                    .map_err(|e| KernelError::Snapshot(IoFailure::from(e)))?;
                removed += 1;
            }
        }
        let _ = std::fs::remove_dir(prefix.path());
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wsrust-snap-{}-{}-{:?}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn snapshot_hashes_only_changed_files() {
        let root = tmpdir("root");
        let blobs = tmpdir("blobs");
        std::fs::write(root.join("a.txt"), "alpha").unwrap();
        std::fs::write(root.join("b.txt"), "beta").unwrap();
        let first = scan(&root, &BTreeMap::new(), &blobs).unwrap();
        assert_eq!(first.hashed, 2);
        assert_eq!(first.manifest.len(), 2);

        std::thread::sleep(std::time::Duration::from_millis(5));
        std::fs::write(root.join("b.txt"), "beta changed").unwrap();
        let second = scan(&root, &first.manifest, &blobs).unwrap();
        assert_eq!(second.hashed, 1, "only the changed file is re-hashed");
        assert_eq!(second.reused, 1);
        assert_eq!(
            touched(&first.manifest, &second.manifest),
            BTreeSet::from(["b.txt".to_string()])
        );

        std::fs::remove_file(root.join("a.txt")).unwrap();
        let third = scan(&root, &second.manifest, &blobs).unwrap();
        assert_eq!(third.hashed, 0);
        assert_eq!(third.manifest.len(), 1);
        assert_eq!(
            touched(&second.manifest, &third.manifest),
            BTreeSet::from(["a.txt".to_string()])
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&blobs);
    }

    #[test]
    fn snapshot_respects_gitignore_and_symlink_loops() {
        let root = tmpdir("extremes");
        let blobs = tmpdir("extremes-blobs");
        std::fs::write(root.join(".gitignore"), "ignored.txt\nbuild/\n").unwrap();
        std::fs::write(root.join("ignored.txt"), "secret").unwrap();
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(root.join("build/out.bin"), "x").unwrap();
        std::fs::write(root.join("keep.txt"), "keep").unwrap();
        std::os::unix::fs::symlink("..", root.join("loop")).unwrap();
        std::os::unix::fs::symlink("keep.txt", root.join("link.txt")).unwrap();
        let outcome = scan(&root, &BTreeMap::new(), &blobs).unwrap();
        assert!(
            outcome.manifest.contains_key("keep.txt"),
            "manifest: {:?}",
            outcome.manifest.keys().collect::<Vec<_>>()
        );
        assert!(!outcome.manifest.contains_key("ignored.txt"));
        assert!(!outcome.manifest.contains_key("build/out.bin"));
        assert!(outcome.manifest.contains_key("loop"));
        assert!(outcome.manifest.contains_key("link.txt"));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&blobs);
    }

    #[test]
    fn fenced_scan_excludes_vcs_metadata_dirs() {
        let root = tmpdir("fenced-vcs");
        let blobs = tmpdir("fenced-vcs-blobs");
        std::fs::create_dir_all(root.join(".jj/repo")).unwrap();
        std::fs::write(root.join(".jj/repo/index"), "v1").unwrap();
        std::fs::create_dir_all(root.join(".git/objects")).unwrap();
        std::fs::write(root.join(".git/objects/pack"), "p1").unwrap();
        std::fs::write(root.join("keep.txt"), "keep").unwrap();
        let outcome = scan_fenced(&root, &BTreeMap::new(), &blobs).unwrap();
        assert!(outcome.manifest.contains_key("keep.txt"));
        assert!(
            !outcome
                .manifest
                .keys()
                .any(|k| k.starts_with(".jj/") || k.starts_with(".git/")),
            "manifest: {:?}",
            outcome.manifest.keys().collect::<Vec<_>>()
        );
        std::fs::write(root.join(".jj/repo/index"), "v2-changed").unwrap();
        std::fs::write(root.join("keep.txt"), "keep-changed").unwrap();
        let after = scan_fenced(&root, &outcome.manifest, &blobs).unwrap();
        assert_eq!(
            touched(&outcome.manifest, &after.manifest),
            BTreeSet::from(["keep.txt".to_string()])
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&blobs);
    }

    #[test]
    fn fenced_scan_includes_ignored_paths_but_excludes_noise_dirs() {
        let root = tmpdir("fenced-root");
        let blobs = tmpdir("fenced-blobs");
        std::fs::write(root.join(".gitignore"), "ignored.txt\nbuild/\n").unwrap();
        std::fs::write(root.join("ignored.txt"), "secret").unwrap();
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(root.join("build/out.bin"), "x").unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(root.join("target/debug/app"), "bin").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "cfg").unwrap();
        std::fs::create_dir_all(root.join(".work-system-rust")).unwrap();
        std::fs::write(root.join(".work-system-rust/seg-000.bin"), "seg").unwrap();
        let outcome = scan_fenced(&root, &BTreeMap::new(), &blobs).unwrap();
        assert!(
            outcome.manifest.contains_key("ignored.txt"),
            "manifest: {:?}",
            outcome.manifest.keys().collect::<Vec<_>>()
        );
        assert!(outcome.manifest.contains_key("build/out.bin"));
        assert!(!outcome.manifest.contains_key("target/debug/app"));
        assert!(!outcome.manifest.contains_key(".git/config"));
        assert!(
            !outcome
                .manifest
                .contains_key(".work-system-rust/seg-000.bin")
        );
        let changed = scan_fenced(&root, &outcome.manifest, &blobs).unwrap();
        std::fs::write(root.join("ignored.txt"), "changed").unwrap();
        let after = scan_fenced(&root, &changed.manifest, &blobs).unwrap();
        assert_eq!(
            touched(&changed.manifest, &after.manifest),
            BTreeSet::from(["ignored.txt".to_string()])
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&blobs);
    }
    #[test]
    fn collect_garbage_keeps_referenced_blobs() {
        let root = tmpdir("gc-root");
        let blobs = tmpdir("gc-blobs");
        std::fs::write(root.join("a.txt"), "alpha").unwrap();
        std::fs::write(root.join("b.txt"), "beta").unwrap();
        let outcome = scan(&root, &BTreeMap::new(), &blobs).unwrap();
        let hashes: Vec<String> = outcome
            .manifest
            .values()
            .filter_map(|e| e.hash.clone())
            .collect();
        assert_eq!(hashes.len(), 2);
        let keep: std::collections::BTreeSet<String> = hashes.iter().take(1).cloned().collect();
        let removed = collect_garbage(&blobs, &keep).unwrap();
        assert_eq!(removed, 1);
        let kept_path = blobs
            .join(&keep.iter().next().unwrap()[..2])
            .join(keep.iter().next().unwrap());
        assert!(kept_path.exists());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&blobs);
    }
}

use std::path::{Path, PathBuf};

fn is_backup_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".bak")
        || lower.contains(".bak-")
        || lower.ends_with('~')
        || lower.contains("-backup-")
        || lower.starts_with(".#")
}

fn walk(dir: &Path, depth: usize, offenders: &mut Vec<PathBuf>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = path.is_dir();
        if is_dir {
            let lower = name.to_ascii_lowercase();
            if lower == "backups" {
                offenders.push(path.clone());
                continue;
            }
            if matches!(
                name.as_str(),
                "target" | ".git" | ".jj" | ".devenv" | "node_modules" | "_apalache-out"
            ) {
                continue;
            }
            walk(&path, depth + 1, offenders);
        } else if is_backup_file(&name) {
            offenders.push(path);
        }
    }
}

#[test]
fn repo_has_no_backup_artifacts() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut offenders = Vec::new();
    walk(&root, 0, &mut offenders);
    assert!(
        offenders.is_empty(),
        "backup artifacts are garbage once version control exists (jj/git are the backup): {:?}",
        offenders
    );
}

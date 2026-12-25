//! 機器註冊表（171 §2 軸一）：plugin state 目錄的 projects.json。
//! 路徑常數由 engine 側定義供 plugin 對齊；`WS_PROJECTS_FILE` 可覆寫（測試與部署隔離用）。

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const PROJECTS_FILE_ENV: &str = "WS_PROJECTS_FILE";

pub fn projects_registry_path() -> PathBuf {
    if let Ok(p) = std::env::var(PROJECTS_FILE_ENV)
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    let base = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(home).join(".local").join("state")
        });
    base.join("opencode")
        .join("work-system")
        .join("projects.json")
}

pub fn project_key(root: &Path) -> String {
    let canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut h = Sha256::new();
    h.update(canon.to_string_lossy().as_bytes());
    let digest = h.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex[..8].to_string()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEntry {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub board_dir: String,
    #[serde(default)]
    pub last_seen: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectRegistry {
    #[serde(default)]
    pub projects: Vec<ProjectEntry>,
}

impl ProjectRegistry {
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut registry: Self = serde_json::from_str(&text)
                    .map_err(|e| format!("projects registry corrupt: {e}"))?;
                registry.projects.retain(|e| !e.dir.trim().is_empty());
                Ok(registry)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("read projects registry {}: {e}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create registry dir {}: {e}", parent.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, body).map_err(|e| format!("write registry {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("rename registry {}: {e}", path.display()))
    }

    pub fn register(
        &mut self,
        name: &str,
        root: &Path,
        board_dir: &Path,
    ) -> Result<ProjectEntry, String> {
        let dir = root.to_string_lossy().to_string();
        if dir.trim().is_empty() {
            return Err("專案目錄不得為空".to_string());
        }
        let key = project_key(root);
        let board = board_dir.to_string_lossy().to_string();
        if let Some(entry) = self.projects.iter_mut().find(|e| e.key == key) {
            if !name.trim().is_empty() {
                entry.name = name.to_string();
            }
            entry.dir = dir;
            entry.board_dir = board;
            entry.last_seen = now_secs();
            return Ok(entry.clone());
        }
        let entry = ProjectEntry {
            key,
            name: name.to_string(),
            dir,
            board_dir: board,
            last_seen: now_secs(),
        };
        self.projects.push(entry.clone());
        Ok(entry)
    }

    pub fn lookup_cwd(&self, cwd: &Path) -> Option<ProjectEntry> {
        let cwd_text = cwd.to_string_lossy().to_string();
        self.projects
            .iter()
            .filter(|e| !e.dir.trim().is_empty())
            .filter(|e| {
                cwd_text == e.dir
                    || cwd_text.starts_with(&format!("{}/", e.dir.trim_end_matches('/')))
            })
            .max_by_key(|e| e.dir.len())
            .cloned()
    }

    pub fn by_token(&self, token: &str) -> Option<ProjectEntry> {
        self.projects
            .iter()
            .find(|e| e.key == token || e.name == token)
            .cloned()
    }
}

/// 登記（load→register→save）；註冊表損壞時以空表重建並覆寫，明示於錯誤回傳路徑由呼叫端決定。
pub fn register_project(name: &str, root: &Path, board_dir: &Path) -> Result<ProjectEntry, String> {
    let path = projects_registry_path();
    let mut registry = ProjectRegistry::load(&path).unwrap_or_default();
    let entry = registry.register(name, root, board_dir)?;
    registry.save(&path)?;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_lookup_and_tokens() {
        let mut registry = ProjectRegistry::default();
        let a = registry
            .register(
                "alpha",
                Path::new("/work/alpha"),
                Path::new("/work/alpha/.work-system-rust"),
            )
            .unwrap();
        let _b = registry
            .register(
                "beta",
                Path::new("/work/alpha/sub"),
                Path::new("/work/alpha/sub/.work-system-rust"),
            )
            .unwrap();
        assert_eq!(
            registry
                .lookup_cwd(Path::new("/work/alpha/src/deep"))
                .map(|e| e.name)
                .as_deref(),
            Some("alpha")
        );
        assert_eq!(
            registry
                .lookup_cwd(Path::new("/work/alpha/sub/pkg"))
                .map(|e| e.name)
                .as_deref(),
            Some("beta"),
            "longest prefix wins"
        );
        assert!(registry.lookup_cwd(Path::new("/elsewhere")).is_none());
        assert_eq!(
            registry.by_token("alpha").map(|e| e.key.clone()),
            Some(a.key.clone())
        );
        assert_eq!(
            registry.by_token(&a.key).map(|e| e.name).as_deref(),
            Some("alpha")
        );
        assert!(registry.by_token("gamma").is_none());
        let again = registry
            .register(
                "",
                Path::new("/work/alpha"),
                Path::new("/work/alpha/.work-system-rust"),
            )
            .unwrap();
        assert_eq!(again.key, a.key);
        assert_eq!(registry.projects.len(), 2, "upsert by key, no duplicate");
    }

    #[test]
    fn registry_roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join(format!("ws-projects-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("projects.json");
        assert_eq!(
            ProjectRegistry::load(&path).unwrap().projects.len(),
            0,
            "missing file loads empty"
        );
        let mut registry = ProjectRegistry::default();
        registry
            .register(
                "alpha",
                Path::new("/work/alpha"),
                Path::new("/work/alpha/.work-system-rust"),
            )
            .unwrap();
        registry.save(&path).unwrap();
        let loaded = ProjectRegistry::load(&path).unwrap();
        assert_eq!(loaded.projects.len(), 1);
        assert_eq!(loaded.projects[0].name, "alpha");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn register_project_via_child_returns_and_persists_entry() {
        let dir = std::env::temp_dir().join(format!(
            "ws-register-project-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let registry_path = dir.join("projects.json");
        let exe = std::env::current_exe().unwrap();
        let output = std::process::Command::new(exe)
            .args([
                "--exact",
                "projects::tests::register_project_child_entry",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(PROJECTS_FILE_ENV, &registry_path)
            .env("WS_MUTKILL_REGISTER_CHILD", "1")
            .output()
            .expect("spawn child test binary");
        assert!(
            output.status.success(),
            "register_project child assertions failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let loaded = ProjectRegistry::load(&registry_path).unwrap();
        assert_eq!(
            loaded.projects.len(),
            1,
            "register_project 必須把 entry 存回註冊表"
        );
        assert_eq!(loaded.projects[0].name, "alpha-mutkill");
        assert_eq!(loaded.projects[0].dir, "/work/alpha-mutkill");
        assert_eq!(
            loaded.projects[0].board_dir,
            "/work/alpha-mutkill/.work-system-rust"
        );
        assert_eq!(
            loaded.projects[0].key,
            project_key(Path::new("/work/alpha-mutkill"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn register_project_child_entry() {
        if std::env::var("WS_MUTKILL_REGISTER_CHILD").is_err() {
            return;
        }
        let entry = register_project(
            "alpha-mutkill",
            Path::new("/work/alpha-mutkill"),
            Path::new("/work/alpha-mutkill/.work-system-rust"),
        )
        .unwrap();
        assert_eq!(
            entry.name, "alpha-mutkill",
            "register_project 回傳 entry 必須是登記的專案，不得是預設空值"
        );
        assert_eq!(entry.dir, "/work/alpha-mutkill");
        assert_eq!(entry.board_dir, "/work/alpha-mutkill/.work-system-rust");
        assert_eq!(entry.key, project_key(Path::new("/work/alpha-mutkill")));
        assert_eq!(entry.key.len(), 8);
        assert!(entry.last_seen > 0, "last_seen 必須寫入登記時刻");
    }

    #[test]
    fn registry_rejects_empty_or_whitespace_dir() {
        let mut registry = ProjectRegistry::default();
        let err = registry
            .register(
                "empty",
                Path::new(""),
                Path::new("/work/empty/.work-system-rust"),
            )
            .unwrap_err();
        assert!(
            err.contains("不得為空"),
            "empty dir refused with reason: {err}"
        );
        let err = registry
            .register(
                "blank",
                Path::new("   "),
                Path::new("/work/blank/.work-system-rust"),
            )
            .unwrap_err();
        assert!(
            err.contains("不得為空"),
            "whitespace dir refused with reason: {err}"
        );
        assert!(
            registry.projects.is_empty(),
            "rejected registrations are not stored"
        );
    }

    #[test]
    fn registry_load_filters_empty_dir_and_lookup_ignores_it() {
        let dir =
            std::env::temp_dir().join(format!("ws-projects-empty-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("projects.json");
        let body = serde_json::json!({
            "projects": [
                {"key": "empty001", "name": "empty", "dir": "", "board_dir": "/bad/board", "last_seen": 1},
                {"key": "blank002", "name": "blank", "dir": "   ", "board_dir": "/bad/board2", "last_seen": 1},
                {"key": "valid003", "name": "valid", "dir": "/work/valid", "board_dir": "/work/valid/.work-system-rust", "last_seen": 1}
            ]
        });
        std::fs::write(&path, serde_json::to_string(&body).unwrap()).unwrap();
        let loaded = ProjectRegistry::load(&path).unwrap();
        assert_eq!(
            loaded.projects.len(),
            1,
            "empty and whitespace dir entries ignored on load"
        );
        assert_eq!(loaded.projects[0].name, "valid");
        assert!(
            loaded.lookup_cwd(Path::new("/any/where")).is_none(),
            "empty dir entry cannot prefix-match cwd"
        );
        assert_eq!(
            loaded
                .lookup_cwd(Path::new("/work/valid/src"))
                .map(|e| e.name)
                .as_deref(),
            Some("valid")
        );
        let mut direct = ProjectRegistry::default();
        direct.projects.push(ProjectEntry {
            key: "empty001".into(),
            name: "empty".into(),
            dir: String::new(),
            board_dir: "/bad/board".into(),
            last_seen: 1,
        });
        direct.projects.push(ProjectEntry {
            key: "blank002".into(),
            name: "blank".into(),
            dir: "   ".into(),
            board_dir: "/bad/board2".into(),
            last_seen: 1,
        });
        assert!(
            direct.lookup_cwd(Path::new("/any/where")).is_none(),
            "in-memory empty dir entries never match lookup_cwd"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_key_stable_for_same_root() {
        assert_eq!(
            project_key(Path::new("/work/alpha")),
            project_key(Path::new("/work/alpha"))
        );
        assert_ne!(
            project_key(Path::new("/work/alpha")),
            project_key(Path::new("/work/beta"))
        );
        assert_eq!(project_key(Path::new("/work/alpha")).len(), 8);
    }
}

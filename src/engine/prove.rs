use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailKind {
    Exit,
    Timeout,
    Spawn,
    Condition,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProveFailure {
    pub kind: FailKind,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PurifyVerdict {
    Pass,
    Violated(Vec<String>),
    NoBaseline,
    ScanFailed(String),
}

impl PurifyVerdict {
    fn refusal(&self) -> Option<String> {
        match self {
            PurifyVerdict::Pass => None,
            PurifyVerdict::Violated(over) => {
                Some(format!("淨化未過，越權變更：{}", over.join("、")))
            }
            PurifyVerdict::NoBaseline => {
                Some("淨化未過：圍欄已宣告但基線缺席，拒絕證明（先重新接單建立基線）".into())
            }
            PurifyVerdict::ScanFailed(e) => Some(format!("淨化檢查失敗：無法掃描工作區（{e}）")),
        }
    }
}

impl Engine {
    pub(crate) fn execute_sealed(
        &mut self,
        order: &str,
        stage: &str,
        accepter_fp: &str,
        reveals: &[crate::orderdef::SealedReveal],
    ) -> Result<Option<String>, KernelError> {
        let pending: Vec<crate::orderdef::SealedCommit> = self
            .sealed
            .iter()
            .filter(|((o, s, _), commit)| o == order && s == stage && !commit.executed)
            .map(|(_, commit)| commit.clone())
            .collect();
        for commit in pending {
            let Some(reveal) = reveals.iter().find(|r| r.id == commit.id) else {
                return Ok(Some(format!("{stage} 缺少密封證據：{}", commit.id)));
            };
            if !accepter_fp.is_empty()
                && !commit.judge_fp.is_empty()
                && accepter_fp != commit.judge_fp
            {
                return Ok(Some(format!("{stage} 密封承諾不符：驗收者不是密封承諾者")));
            }
            let expect = sealed_commitment(
                &reveal.salt,
                &reveal.run,
                reveal.bound,
                &reveal.metric,
                &reveal.direction,
            );
            if expect != commit.commitment {
                return Ok(Some(format!("{stage} 密封承諾不符：{}", commit.id)));
            }
            let cond = crate::orderdef::ConditionDef {
                id: commit.id.clone(),
                kind: crate::orderdef::ConditionKind::Measure {
                    metric: reveal.metric.clone(),
                    run: reveal.run.clone(),
                    direction: reveal.direction,
                    bound: reveal.bound,
                },
            };
            let format = crate::orderdef::StageFormat {
                conditions: vec![cond.clone()],
                ..Default::default()
            };
            let violations = crate::orderdef::decide_stage(stage, &format);
            if !violations.is_empty() {
                let refusal = Refusal::FormatInvalid {
                    stage: stage.to_string(),
                    reasons: violations
                        .iter()
                        .map(|v| v.render())
                        .collect::<Vec<_>>()
                        .join("；"),
                };
                return Ok(Some(refusal.render()));
            }
            let stage_root = self.stage_prove_root(order, stage);
            let sealed_quality = match Self::execute_conditions_in(
                std::slice::from_ref(&cond),
                "",
                self.prove_timeout,
                &stage_root,
            ) {
                Ok(q) => q,
                Err(failure) => {
                    return Ok(Some(format!(
                        "{stage} 密封條件未過：{}（{}）",
                        commit.id, failure.reason
                    )));
                }
            };
            let current = self
                .board(order)
                .get(stage)
                .and_then(|t| t.quality.clone())
                .unwrap_or_default();
            let mut merged = current;
            merged.passed.extend(sealed_quality.passed);
            merged.proofs.extend(sealed_quality.proofs);
            merged.metrics.extend(sealed_quality.metrics);
            for (id, mut stamp) in sealed_quality.evidence {
                stamp.origin = "sealed".to_string();
                merged.evidence.insert(id, stamp);
            }
            merged.sig = String::new();
            merged
                .metric_dirs
                .insert(reveal.metric.clone(), reveal.direction);
            if let Some(reason) = self.record_quality(order, stage, merged)? {
                return Ok(Some(reason));
            }
            if let Some(stored) =
                self.sealed
                    .get_mut(&(order.to_string(), stage.to_string(), commit.id.clone()))
            {
                stored.executed = true;
            }
        }
        Ok(None)
    }

    fn landlock_create_probe() -> std::io::Result<i32> {
        #[repr(C)]
        struct RulesetAttr {
            handled_access_fs: u64,
            handled_access_net: u32,
        }
        let mut attr: RulesetAttr = unsafe { std::mem::zeroed() };
        attr.handled_access_fs = (1 << 0)
            | (1 << 1)
            | (1 << 2)
            | (1 << 3)
            | (1 << 4)
            | (1 << 6)
            | (1 << 7)
            | (1 << 8)
            | (1 << 9)
            | (1 << 11)
            | (1 << 12)
            | (1 << 13)
            | (1 << 14);
        attr.handled_access_net = 0b11;
        let fd = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &attr as *const RulesetAttr,
                std::mem::size_of::<RulesetAttr>(),
                0,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(fd as i32)
    }

    #[cfg(test)]
    pub(crate) fn landlock_create_unsupported(e: &std::io::Error) -> bool {
        matches!(
            e.raw_os_error(),
            Some(libc::EPERM) | Some(libc::ENOSYS) | Some(libc::EOPNOTSUPP) | Some(libc::EINVAL)
        )
    }

    pub(crate) fn landlock_spawn_is_create_unsupported(e: &std::io::Error) -> bool {
        e.raw_os_error() == Some(libc::EOPNOTSUPP)
    }

    pub(crate) fn landlock_degraded_mode(root: &Path) -> bool {
        use std::os::unix::process::CommandExt;
        let root_for_exec = root.to_path_buf();
        let mut cmd = std::process::Command::new("true");
        cmd.current_dir(root);
        unsafe {
            cmd.pre_exec(move || {
                libc::setsid();
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                Self::landlock_prove_sandbox(&root_for_exec)
            });
        }
        match cmd.status() {
            Ok(s) if s.success() => false,
            Ok(_) => false,
            Err(e) if Self::landlock_spawn_is_create_unsupported(&e) => {
                LANDLOCK_DEGRADES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn landlock_prove_sandbox(root: &Path) -> std::io::Result<()> {
        #[repr(C)]
        struct PathBeneathAttr {
            allowed_access: u64,
            parent_fd: i32,
        }
        const FS_READ_FILE: u64 = 1 << 0;
        const FS_WRITE_FILE: u64 = 1 << 1;
        const FS_READ_DIR: u64 = 1 << 2;
        const FS_REMOVE_DIR: u64 = 1 << 3;
        const FS_REMOVE_FILE: u64 = 1 << 4;
        const FS_MAKE_DIR: u64 = 1 << 6;
        const FS_MAKE_REG: u64 = 1 << 7;
        const FS_MAKE_SOCK: u64 = 1 << 8;
        const FS_MAKE_FIFO: u64 = 1 << 9;
        const FS_MAKE_SYMLINK: u64 = 1 << 11;
        const FS_REFER: u64 = 1 << 12;
        const FS_TRUNCATE: u64 = 1 << 13;
        const FS_EXECUTE: u64 = 1 << 14;
        const FS_ALL: u64 = FS_READ_FILE
            | FS_WRITE_FILE
            | FS_READ_DIR
            | FS_REMOVE_DIR
            | FS_REMOVE_FILE
            | FS_MAKE_DIR
            | FS_MAKE_REG
            | FS_MAKE_SOCK
            | FS_MAKE_FIFO
            | FS_MAKE_SYMLINK
            | FS_REFER
            | FS_TRUNCATE
            | FS_EXECUTE;
        let fd = Self::landlock_create_probe()
            .map_err(|_| std::io::Error::from_raw_os_error(libc::EOPNOTSUPP))?;
        let add_rule = |path: &std::path::Path, access: u64| -> std::io::Result<()> {
            let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path"))?;
            let pfd = unsafe { libc::open(cpath.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
            if pfd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let rule = PathBeneathAttr {
                allowed_access: access,
                parent_fd: pfd,
            };
            let rc = unsafe {
                libc::syscall(
                    libc::SYS_landlock_add_rule,
                    fd,
                    1,
                    &rule as *const PathBeneathAttr,
                    0,
                )
            };
            unsafe { libc::close(pfd) };
            if rc != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        };
        let read_exec = FS_READ_FILE | FS_READ_DIR | FS_EXECUTE;
        add_rule(std::path::Path::new("/"), read_exec)?;
        add_rule(root, FS_ALL)?;
        add_rule(std::path::Path::new("/tmp"), FS_ALL)?;
        let rc = unsafe { libc::syscall(libc::SYS_landlock_restrict_self, fd, 0) };
        unsafe { libc::close(fd) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn stage_prove_root(&self, order: &str, stage: &str) -> PathBuf {
        self.baseline_roots
            .get(&(order.to_string(), stage.to_string()))
            .cloned()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    }

    pub(crate) fn prove_timeout_from_env() -> std::time::Duration {
        let secs = std::env::var("WS_PROVE_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(120)
            .max(1);
        std::time::Duration::from_secs(secs)
    }

    /// Per-call 正規注入路徑：逾時於 Engine 建構時由環境變數讀入（相容入口），
    /// 之後可由本 setter 顯式覆寫；測試一律走此路徑，不再碰 process env（避免並行競態）。
    pub fn set_prove_timeout(&mut self, timeout: std::time::Duration) {
        self.prove_timeout = timeout.max(std::time::Duration::from_secs(1));
    }

    fn run_timed<M: FnMut() -> std::process::Command>(
        mut make: M,
        capture_stdout: bool,
        timeout: std::time::Duration,
        root: &Path,
    ) -> Result<(std::process::ExitStatus, Vec<u8>), ProveFailure> {
        fn read_capture(path: &Option<PathBuf>) -> Vec<u8> {
            match path {
                Some(p) => {
                    let bytes = std::fs::read(p).unwrap_or_default();
                    let _ = std::fs::remove_file(p);
                    bytes
                }
                None => Vec::new(),
            }
        }
        let mut degraded = Self::landlock_degraded_mode(root);
        for _attempt in 0..2 {
            let mut command = make();
            let mut capture_path: Option<PathBuf> = None;
            if capture_stdout {
                static CAPTURE_SEQ: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0);
                let seq = CAPTURE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let path = std::env::temp_dir()
                    .join(format!("ws-prove-{}-{seq}-{nanos}.out", std::process::id()));
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| ProveFailure {
                        kind: FailKind::Spawn,
                        reason: format!("檢查無法執行：{e}"),
                    })?;
                command.stdout(std::process::Stdio::from(file));
                capture_path = Some(path);
            } else {
                command.stdout(std::process::Stdio::null());
            }
            command.stderr(std::process::Stdio::null());
            let root_for_exec = root.to_path_buf();
            unsafe {
                <std::process::Command as std::os::unix::process::CommandExt>::pre_exec(
                    &mut command,
                    move || {
                        libc::setsid();
                        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                        if degraded {
                            Ok(())
                        } else {
                            Self::landlock_prove_sandbox(&root_for_exec)
                        }
                    },
                );
            }
            let mut child = match command.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let _ = read_capture(&capture_path);
                    let unsupported = Self::landlock_spawn_is_create_unsupported(&e);
                    if !degraded && unsupported {
                        LANDLOCK_DEGRADES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        degraded = true;
                        continue;
                    }
                    return Err(ProveFailure {
                        kind: FailKind::Spawn,
                        reason: format!("檢查無法執行：{e}"),
                    });
                }
            };
            let pgid = child.id() as i32;
            let deadline = std::time::Instant::now() + timeout;
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let out = read_capture(&capture_path);
                        return Ok((status, out));
                    }
                    Ok(None) => {
                        if std::time::Instant::now() >= deadline {
                            unsafe {
                                libc::kill(-pgid, libc::SIGKILL);
                            }
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = read_capture(&capture_path);
                            return Err(ProveFailure {
                                kind: FailKind::Timeout,
                                reason: format!("檢查逾時（{} 秒），不交件", timeout.as_secs()),
                            });
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(e) => {
                        let _ = read_capture(&capture_path);
                        return Err(ProveFailure {
                            kind: FailKind::Spawn,
                            reason: format!("檢查無法執行：{e}"),
                        });
                    }
                }
            }
        }
        Err(ProveFailure {
            kind: FailKind::Spawn,
            reason: "檢查無法執行：spawn retry exhausted".into(),
        })
    }

    fn spawn_timed(
        cmd: &str,
        envs: &[(&str, String)],
        capture_stdout: bool,
        timeout: std::time::Duration,
        root: &Path,
    ) -> Result<(std::process::ExitStatus, Vec<u8>), ProveFailure> {
        let root_owned = root.to_path_buf();
        Self::run_timed(
            || {
                let mut command = std::process::Command::new("sh");
                command
                    .arg("-c")
                    .arg(cmd)
                    .current_dir(&root_owned)
                    .envs(envs.iter().cloned());
                command
            },
            capture_stdout,
            timeout,
            root,
        )
    }

    fn absence_scan_inproc(
        id: &str,
        pattern: &str,
        paths: &[String],
        timeout: std::time::Duration,
    ) -> Result<(), ProveFailure> {
        use std::os::unix::fs::FileTypeExt;

        let re = regex::bytes::Regex::new(pattern).map_err(|e| ProveFailure {
            kind: FailKind::Condition,
            reason: format!("條件 {id} 缺席掃描 pattern 無效：{pattern}：{e}"),
        })?;
        let deadline = std::time::Instant::now() + timeout;
        let timeout_failure = |path: &std::path::Path| ProveFailure {
            kind: FailKind::Timeout,
            reason: format!(
                "條件 {id} 缺席掃描逾時（{} 秒）：路徑 {} 尚未檢查完，不交件",
                timeout.as_secs(),
                path.display()
            ),
        };
        let mut stack: Vec<std::path::PathBuf> =
            paths.iter().map(std::path::PathBuf::from).collect();
        stack.reverse();
        let mut visited_dirs: std::collections::HashSet<std::path::PathBuf> =
            std::collections::HashSet::new();
        while let Some(path) = stack.pop() {
            if std::time::Instant::now() >= deadline {
                return Err(timeout_failure(&path));
            }
            let metadata = std::fs::metadata(&path).map_err(|e| ProveFailure {
                kind: FailKind::Condition,
                reason: format!("條件 {id} 缺席掃描路徑不可讀：{}：{e}", path.display()),
            })?;
            let file_type = metadata.file_type();
            if file_type.is_fifo() {
                return Err(ProveFailure {
                    kind: FailKind::Timeout,
                    reason: format!(
                        "條件 {id} 缺席掃描逾時（{} 秒）：路徑 {} 為 FIFO，讀取會阻塞至逾時，不交件",
                        timeout.as_secs(),
                        path.display()
                    ),
                });
            }
            if file_type.is_dir() {
                let canonical = path.canonicalize().map_err(|e| ProveFailure {
                    kind: FailKind::Condition,
                    reason: format!("條件 {id} 缺席掃描路徑不可讀：{}：{e}", path.display()),
                })?;
                if !visited_dirs.insert(canonical) {
                    continue;
                }
                let entries = std::fs::read_dir(&path).map_err(|e| ProveFailure {
                    kind: FailKind::Condition,
                    reason: format!("條件 {id} 缺席掃描路徑不可讀：{}：{e}", path.display()),
                })?;
                let mut children: Vec<std::path::PathBuf> = Vec::new();
                for entry in entries {
                    let entry = entry.map_err(|e| ProveFailure {
                        kind: FailKind::Condition,
                        reason: format!("條件 {id} 缺席掃描路徑不可讀：{}：{e}", path.display()),
                    })?;
                    children.push(entry.path());
                }
                children.sort();
                stack.extend(children.into_iter().rev());
                continue;
            }
            if !file_type.is_file() {
                return Err(ProveFailure {
                    kind: FailKind::Condition,
                    reason: format!(
                        "條件 {id} 缺席掃描路徑不可讀：{}：不是一般檔案或目錄",
                        path.display()
                    ),
                });
            }
            if std::time::Instant::now() >= deadline {
                return Err(timeout_failure(&path));
            }
            let bytes = std::fs::read(&path).map_err(|e| ProveFailure {
                kind: FailKind::Condition,
                reason: format!("條件 {id} 缺席掃描路徑不可讀：{}：{e}", path.display()),
            })?;
            if std::time::Instant::now() >= deadline {
                return Err(timeout_failure(&path));
            }
            if re.is_match(&bytes) {
                return Err(ProveFailure {
                    kind: FailKind::Condition,
                    reason: format!("條件 {id} 發現禁止內容：{}", path.display()),
                });
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn execute_conditions(
        conditions: &[crate::orderdef::ConditionDef],
        fallback_run: &str,
        timeout: std::time::Duration,
    ) -> Result<crate::orderdef::Quality, ProveFailure> {
        Self::execute_conditions_in(conditions, fallback_run, timeout, Path::new("."))
    }

    pub(crate) fn execute_conditions_in(
        conditions: &[crate::orderdef::ConditionDef],
        fallback_run: &str,
        timeout: std::time::Duration,
        root: &Path,
    ) -> Result<crate::orderdef::Quality, ProveFailure> {
        use crate::orderdef::{ConditionKind, Direction, Quality};

        fn stamp_for(
            run: &str,
            status: &std::process::ExitStatus,
            stdout: &[u8],
        ) -> crate::orderdef::EvidenceStamp {
            crate::orderdef::EvidenceStamp {
                output_sha256: sha256_hex(stdout),
                run_sha256: sha256_hex(run.as_bytes()),
                exit_code: i64::from(status.code().unwrap_or(-1)),
                origin: "visible".to_string(),
                capture: true,
                env_fingerprint: Engine::env_fingerprint(),
                ..Default::default()
            }
        }
        let mut quality = Quality::default();
        if conditions.is_empty() {
            if fallback_run.trim().is_empty() {
                return Err(ProveFailure {
                    kind: FailKind::Condition,
                    reason: "未宣告條件且無 legacy run，不交件".into(),
                });
            }
            return match Self::spawn_timed(fallback_run, &[], true, timeout, root) {
                Ok((s, stdout)) if s.success() => {
                    quality.passed.insert("run".to_string());
                    quality
                        .evidence
                        .insert("run".to_string(), stamp_for(fallback_run, &s, &stdout));
                    Ok(quality)
                }
                Ok((s, _)) => Err(ProveFailure {
                    kind: FailKind::Exit,
                    reason: format!("檢查失敗（exit {}），不交件", s.code().unwrap_or(-1)),
                }),
                Err(e) => Err(e),
            };
        }
        let mut failures: Vec<ProveFailure> = Vec::new();
        for cond in conditions {
            let id = cond.id.as_str();
            let mut stamp: Option<crate::orderdef::EvidenceStamp> = None;
            let result: Result<(), ProveFailure> = match &cond.kind {
                ConditionKind::Example { run } => {
                    match Self::spawn_timed(run, &[], true, timeout, root) {
                        Ok((status, stdout)) => {
                            stamp = Some(stamp_for(run, &status, &stdout));
                            if status.success() {
                                Ok(())
                            } else {
                                Err(ProveFailure {
                                    kind: FailKind::Condition,
                                    reason: format!("條件 {id} 失敗"),
                                })
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Property { test, runs, seed } => {
                    let mut ok = true;
                    for i in 0..*runs {
                        let envs = [("WS_SEED", (seed + u64::from(i)).to_string())];
                        match Self::spawn_timed(test, &envs, true, timeout, root) {
                            Ok((st, stdout)) => {
                                stamp = Some(stamp_for(test, &st, &stdout));
                                if !st.success() {
                                    ok = false;
                                    break;
                                }
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    if ok {
                        Ok(())
                    } else {
                        Err(ProveFailure {
                            kind: FailKind::Condition,
                            reason: format!("條件 {id} 失敗"),
                        })
                    }
                }
                ConditionKind::Invariant { spec } => {
                    match Self::spawn_timed(spec, &[], true, timeout, root) {
                        Ok((status, stdout)) => {
                            stamp = Some(stamp_for(spec, &status, &stdout));
                            if status.success() {
                                Ok(())
                            } else {
                                Err(ProveFailure {
                                    kind: FailKind::Condition,
                                    reason: format!("條件 {id} 失敗"),
                                })
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Trace { spec } => {
                    match Self::spawn_timed(spec, &[], true, timeout, root) {
                        Ok((status, stdout)) => {
                            stamp = Some(stamp_for(spec, &status, &stdout));
                            if status.success() {
                                Ok(())
                            } else {
                                Err(ProveFailure {
                                    kind: FailKind::Condition,
                                    reason: format!("條件 {id} 失敗"),
                                })
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Measure {
                    metric,
                    run,
                    direction,
                    bound,
                } => match Self::spawn_timed(run, &[], true, timeout, root) {
                    Ok((status, stdout)) if status.success() => {
                        stamp = Some(stamp_for(run, &status, &stdout));
                        let text = String::from_utf8_lossy(&stdout);
                        let value = text
                            .split_whitespace()
                            .rev()
                            .find_map(|tok| tok.parse::<f64>().ok())
                            .map(|v| v.round() as i64);
                        match value {
                            Some(v) => {
                                let within = match direction {
                                    Direction::LowerBetter => v <= *bound,
                                    Direction::HigherBetter => v >= *bound,
                                };
                                if within {
                                    quality.metrics.insert(metric.clone(), v);
                                    Ok(())
                                } else {
                                    Err(ProveFailure {
                                        kind: FailKind::Condition,
                                        reason: format!(
                                            "條件 {id} 量測 {metric}={v} 超出界 {bound}"
                                        ),
                                    })
                                }
                            }
                            None => Err(ProveFailure {
                                kind: FailKind::Condition,
                                reason: format!("條件 {id} 量測輸出沒有數字"),
                            }),
                        }
                    }
                    Ok((status, _)) => Err(ProveFailure {
                        kind: FailKind::Exit,
                        reason: format!("條件 {id} 失敗（exit {}）", status.code().unwrap_or(-1)),
                    }),
                    Err(e) => Err(e),
                },
                ConditionKind::Absence { pattern, paths } => {
                    match Self::absence_scan_inproc(id, pattern, paths, timeout) {
                        Ok(()) => {
                            let absence_run =
                                format!("absence-inproc:{pattern}:{}", paths.join(","));
                            stamp = Some(crate::orderdef::EvidenceStamp {
                                output_sha256: sha256_hex(b""),
                                run_sha256: sha256_hex(absence_run.as_bytes()),
                                // 程序內掃描無子行程 exit code；沿用 rg 無命中 exit 1 語意。
                                exit_code: 1,
                                origin: "visible".to_string(),
                                capture: false,
                                env_fingerprint: Engine::env_fingerprint(),
                                ..Default::default()
                            });
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                ConditionKind::Manual { .. } => continue,
            };
            match result {
                Ok(()) => {
                    quality.passed.insert(id.to_string());
                    if let Some(stamp) = stamp {
                        quality.evidence.insert(id.to_string(), stamp);
                    }
                    match &cond.kind {
                        ConditionKind::Invariant { .. } => {
                            quality.proofs.insert(format!("invariant:{id}"));
                        }
                        ConditionKind::Trace { .. } => {
                            quality.proofs.insert(format!("trace:{id}"));
                        }
                        _ => {}
                    }
                }
                Err(reason) => failures.push(reason),
            }
        }
        if failures.is_empty() && quality.passed.is_empty() && quality.proofs.is_empty() {
            Err(ProveFailure {
                kind: FailKind::Condition,
                reason: "已宣告條件但沒有執行型證據通過，不交件".into(),
            })
        } else if failures.is_empty() {
            Ok(quality)
        } else {
            let kind = failures[0].kind.clone();
            let reasons: Vec<String> = failures.iter().map(|f| f.reason.clone()).collect();
            Err(ProveFailure {
                kind,
                reason: reasons.join("；"),
            })
        }
    }

    pub(crate) fn env_fingerprint() -> String {
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        sha256_hex(format!("{cwd}|{exe}|{}", env!("CARGO_PKG_VERSION")).as_bytes())[..16]
            .to_string()
    }

    pub(crate) fn ratchet_dirs(
        conditions: &[crate::orderdef::ConditionDef],
        registry: &BTreeMap<String, crate::orderdef::Direction>,
        extra: Option<&BTreeMap<String, crate::orderdef::Direction>>,
    ) -> BTreeMap<String, crate::orderdef::Direction> {
        let mut dirs = registry.clone();
        for c in conditions {
            if let crate::orderdef::ConditionKind::Measure {
                metric, direction, ..
            } = &c.kind
            {
                dirs.insert(metric.clone(), *direction);
            }
        }
        if let Some(extra) = extra {
            dirs.extend(extra.iter().map(|(k, v)| (k.clone(), *v)));
        }
        dirs
    }

    pub(crate) fn git_head_sha(workspace: &std::path::Path) -> String {
        std::process::Command::new("git")
            .arg("-C")
            .arg(workspace)
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }

    pub(crate) fn record_quality(
        &mut self,
        order: &str,
        stage: &str,
        mut quality: crate::orderdef::Quality,
    ) -> Result<Option<String>, KernelError> {
        let (
            current,
            prev,
            best,
            conditions,
            registry,
            stage_kind,
            min_execution,
            impl_fingerprints,
            waivers,
            quality_epoch,
            deliverables_of_task,
            propositions,
        ) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => {
                    let waivers = t.waivers.clone();
                    let impl_fingerprints: std::collections::BTreeSet<String> = board
                        .values()
                        .filter(|other| other.id != stage)
                        .filter_map(|other| other.quality.as_ref())
                        .flat_map(|q| q.evidence.values())
                        .filter(|s| {
                            s.capture && s.origin == "visible" && !s.env_fingerprint.is_empty()
                        })
                        .map(|s| s.env_fingerprint.clone())
                        .collect();
                    (
                        t.quality.clone(),
                        t.prev_quality.clone(),
                        t.best_quality.clone(),
                        t.conditions.clone(),
                        t.metric_dirs.clone(),
                        t.stage_kind.clone(),
                        t.min_execution,
                        impl_fingerprints,
                        waivers,
                        t.quality_epoch,
                        t.deliverables.clone(),
                        t.propositions.clone(),
                    )
                }
                None => {
                    return Ok(Some(
                        Refusal::StageMissing {
                            stage: stage.to_string(),
                        }
                        .render(),
                    ));
                }
            }
        };
        // seal v2：以段宣告的命題填充 stamp 欄位，並綁定該段 workspace HEAD。
        {
            let head_sha = Self::git_head_sha(&self.stage_workspace_root(order, stage));
            for (cid, stamp) in quality.evidence.iter_mut() {
                if let Some(decl) = propositions.iter().find(|d| d.condition == *cid) {
                    stamp.domain_coverage = decl.domain.clone();
                    stamp.falsifiers = decl.falsifiers.clone();
                    stamp.residual_risk = decl.residual_risk.clone();
                }
                stamp.commit_sha = head_sha.clone();
            }
        }
        let kind_probe = crate::orderdef::StageFormat {
            stage_kind: stage_kind.clone(),
            ..Default::default()
        };
        let floor = if quality_epoch == 0 {
            0.0
        } else {
            min_execution.unwrap_or_else(|| {
                crate::orderdef::default_min_execution(
                    crate::orderdef::effective_stage_kind(stage, &kind_probe).as_deref(),
                )
            })
        };
        if crate::orderdef::effective_stage_kind(stage, &kind_probe).as_deref() == Some("impl") {
            let actual = self.purify_touched_set(order, stage);
            if let Some(refusal) = crate::orderdef::contract_prove_refusal(
                stage,
                quality_epoch,
                true,
                &actual,
                &deliverables_of_task,
                &waivers,
            ) {
                return Ok(Some(refusal.render()));
            }
        }
        if let Some(refusal) = crate::orderdef::evidence_floor(stage, &conditions, &quality, floor)
        {
            return Ok(Some(refusal.render()));
        }
        // §3f 環境分離：verdict 段須至少一枚與本單 impl 段主指紋不同的執行型 stamp（聯署 env waiver 豁免）。
        if quality_epoch > 0
            && crate::orderdef::effective_stage_kind(stage, &kind_probe).as_deref()
                == Some("verdict")
        {
            let env_waived = waivers.iter().any(|w| {
                (w.scope == "env" || w.scope == "all")
                    && !w.reason.trim().is_empty()
                    && !w.signed_by.trim().is_empty()
            });
            if !env_waived {
                let execution_ids: std::collections::BTreeSet<&str> = conditions
                    .iter()
                    .filter(|c| {
                        matches!(
                            c.kind,
                            crate::orderdef::ConditionKind::Example { .. }
                                | crate::orderdef::ConditionKind::Property { .. }
                                | crate::orderdef::ConditionKind::Invariant { .. }
                                | crate::orderdef::ConditionKind::Trace { .. }
                                | crate::orderdef::ConditionKind::Measure { .. }
                        )
                    })
                    .map(|c| c.id.as_str())
                    .collect();
                let has_foreign = quality.evidence.iter().any(|(cid, stamp)| {
                    execution_ids.contains(cid.as_str())
                        && stamp.capture
                        && stamp.origin == "visible"
                        && !stamp.env_fingerprint.is_empty()
                        && !impl_fingerprints.contains(&stamp.env_fingerprint)
                });
                if !has_foreign {
                    return Ok(Some(
                        Refusal::VerdictResidual {
                            stage: stage.to_string(),
                            reasons: "缺少異環境指紋 stamp（§3f）".to_string(),
                        }
                        .render(),
                    ));
                }
            }
        }
        let dirs = Self::ratchet_dirs(&conditions, &registry, Some(&quality.metric_dirs));
        let mut baseline = crate::orderdef::Quality::default();
        for base in [&best, &prev, &current].into_iter().flatten() {
            baseline = crate::orderdef::ratchet_join(&baseline, base, &dirs);
        }
        if !baseline.passed.is_empty()
            || !baseline.proofs.is_empty()
            || !baseline.metrics.is_empty()
        {
            let violations = crate::orderdef::ratchet_check(&baseline, &quality, &dirs);
            if !violations.is_empty() {
                let reasons = violations
                    .iter()
                    .map(|v| v.render())
                    .collect::<Vec<_>>()
                    .join("；");
                return Ok(Some(
                    Refusal::RatchetRefused {
                        stage: stage.to_string(),
                        reasons,
                    }
                    .render(),
                ));
            }
        }
        self.next_seq();
        let mut quality = quality;
        quality.seq = self.seq;
        quality.sig = self
            .quality_signature(order, stage, self.seq, &quality)
            .unwrap_or_default();
        let mut line = JournalLine {
            v: 3,
            seq: self.seq,
            prev: self.last_hash.clone(),
            hash: String::new(),
            typ: "quality".to_string(),
            order: order.to_string(),
            kind: String::new(),
            command_id: String::new(),
            at: now_iso(),
            input: None,
            outcome: Some("ok".to_string()),
            stage: stage.to_string(),
            digest: String::new(),
            payload: None,
            intent_event: None,
            quality: Some(quality.clone()),
            epoch: self.epoch,
        };
        line.hash = self.hash_for(&line);
        self.last_hash = line.hash.clone();
        self.pending.push(
            serde_json::to_string(&line)
                .map_err(|e| KernelError::Io(IoFailure::message(e.to_string())))?,
        );
        self.since_checkpoint += 1;
        let joined = crate::orderdef::ratchet_join(&baseline, &quality, &dirs);
        let mut new_registry = registry.clone();
        new_registry.extend(quality.metric_dirs.iter().map(|(k, v)| (k.clone(), *v)));
        let state = self.order_state(order);
        if let Some(task) = state.stages.get_mut(stage) {
            task.prev_quality = task.quality.take();
            task.quality = Some(quality);
            task.best_quality = Some(joined);
            task.metric_dirs = new_registry;
        }
        state.version += 1;
        state.snapshot = None;
        Ok(None)
    }

    pub(crate) fn purify_check(&mut self, order: &str, stage: &str) -> PurifyVerdict {
        let touches: Vec<String> = {
            let board = self.board(order);
            board
                .get(stage)
                .map(|t| t.touches.clone())
                .unwrap_or_default()
        };
        if touches.is_empty() {
            return PurifyVerdict::Pass;
        }
        let Some(baseline) = self
            .baselines
            .get(&(order.to_string(), stage.to_string()))
            .cloned()
        else {
            return PurifyVerdict::NoBaseline;
        };
        let root = self.stage_workspace_root(order, stage);
        let outcome = match crate::snapshot::scan_fenced(&root, &baseline, &self.dir.join("blobs"))
        {
            Ok(o) => o,
            Err(e) => return PurifyVerdict::ScanFailed(e.to_string()),
        };
        let touched = crate::snapshot::touched(&baseline, &outcome.manifest);
        let allowed: std::collections::BTreeSet<String> = touches.into_iter().collect();
        match crate::orderdef::purify(&touched, &allowed) {
            Ok(_) => PurifyVerdict::Pass,
            Err(over) => PurifyVerdict::Violated(over),
        }
    }

    pub(crate) fn purify_touched_set(
        &mut self,
        order: &str,
        stage: &str,
    ) -> std::collections::BTreeSet<String> {
        let Some(baseline) = self
            .baselines
            .get(&(order.to_string(), stage.to_string()))
            .cloned()
        else {
            return std::collections::BTreeSet::new();
        };
        let root = self.stage_workspace_root(order, stage);
        match crate::snapshot::scan_fenced(&root, &baseline, &self.dir.join("blobs")) {
            Ok(outcome) => crate::snapshot::touched(&baseline, &outcome.manifest),
            Err(_) => std::collections::BTreeSet::new(),
        }
    }

    pub(crate) fn verdict_gate_refusal(&mut self, order: &str, stage: &str) -> Option<String> {
        // 祖父條款：引進前凍結段落（epoch 0）不受 prove 期品質閘回溯約束。
        let frozen_epoch = self
            .orders
            .get(order)
            .and_then(|s| s.stages.get(stage))
            .map(|t| t.quality_epoch)
            .unwrap_or(0);
        if frozen_epoch == 0 {
            return None;
        }
        let (format, all_saids) = {
            let board = self.board(order);
            let t = board.get(stage)?;
            let all_saids: Vec<String> =
                board.values().flat_map(|task| task.said.clone()).collect();
            (
                crate::orderdef::StageFormat {
                    conditions: t.conditions.clone(),
                    deliverables: t.deliverables.clone(),
                    change_defs: t.change_defs.clone(),
                    matrix: t.matrix.clone(),
                    waivers: t.waivers.clone(),
                    stage_kind: t.stage_kind.clone(),
                    priority: Some(t.priority),
                    min_execution: t.min_execution,
                    verify_envs: t.verify_envs.clone(),
                    feedback_refs: t.feedback_refs.clone(),
                    quality_epoch: t.quality_epoch,
                    importance: t.importance,
                    urgency: t.urgency,
                    cost: t.cost.clone(),
                    flaky: t.flaky,
                    expedite: t.expedite,
                    freeze: t.freeze,
                    propositions: t.propositions.clone(),
                    orchestra_roles: t.orchestra_roles.clone(),
                    resource_needs: t.resource_needs.clone(),
                    research_refs: Vec::new(),
                },
                all_saids,
            )
        };
        if let Some(refusal) = crate::orderdef::decide_verdict_residual(stage, &format) {
            return Some(refusal.render());
        }
        // debt 與 claimed 節點檢查同屬 verdict 段門（§3d/附錄B），非 verdict 段不適用。
        if crate::orderdef::effective_stage_kind(stage, &format).as_deref() != Some("verdict") {
            return None;
        }
        let waived = format.waivers.iter().any(|w| {
            (w.scope == "gate-debt" || w.scope == "all")
                && !w.reason.trim().is_empty()
                && !w.signed_by.trim().is_empty()
        });
        if !waived {
            let open: Vec<&str> = self
                .gate_debts
                .iter()
                .filter(|d| d.order == order && !d.settled)
                .map(|d| d.id.as_str())
                .collect();
            if !open.is_empty() {
                return Some(
                    Refusal::VerdictResidual {
                        stage: stage.to_string(),
                        reasons: format!("gate-debt 未結清：{}", open.join("、")),
                    }
                    .render(),
                );
            }
        }
        let disp_waived = format.waivers.iter().any(|w| {
            (w.scope == "disposition" || w.scope == "all")
                && !w.reason.trim().is_empty()
                && !w.signed_by.trim().is_empty()
        });
        if !disp_waived {
            let mut unsettled: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for said in &all_saids {
                if let Some(nodes) = self.intent.classified.get(said) {
                    for nid in nodes {
                        if let Some(node) = self.intent.nodes.get(nid)
                            && node.disposition.is_none()
                        {
                            unsettled.insert(nid.clone());
                        }
                    }
                }
            }
            if !unsettled.is_empty() {
                return Some(
                    Refusal::VerdictResidual {
                        stage: stage.to_string(),
                        reasons: format!(
                            "claimed 節點未處置：{}",
                            unsettled.into_iter().collect::<Vec<_>>().join("、")
                        ),
                    }
                    .render(),
                );
            }
        }
        None
    }

    /// 263 MVP checked contract for a stage, if contract-bound.
    pub(crate) fn mvp_checked_for(
        &mut self,
        order: &str,
        stage: &str,
    ) -> Option<crate::contract::mvp::CheckedMvpContract> {
        let board = self.board(order);
        board.get(stage).and_then(|t| {
            t.mvp_contract
                .as_ref()
                .map(|c| crate::contract::mvp::CheckedMvpContract {
                    contract: c.clone(),
                    digest: t.mvp_digest.clone(),
                })
        })
    }

    /// Run the MVP contract runner for a contract-bound stage.
    /// Ok(None): not contract-bound. Ok(Some(ev)): verdict ACCEPT.
    /// Err(reason): runner failure or verdict REJECT (fail-closed).
    pub(crate) fn run_mvp_evidence(
        &mut self,
        order: &str,
        stage: &str,
    ) -> Result<Option<crate::contract::mvp::MvpEvidenceBundle>, String> {
        let Some(checked) = self.mvp_checked_for(order, stage) else {
            return Ok(None);
        };
        let root = self.stage_prove_root(order, stage);
        let ev = crate::contract::mvp::run_mvp_with_timeout(&checked, &root, self.prove_timeout)
            .map_err(|e| format!("MVP runner 失敗：{e}"))?;
        match crate::contract::mvp::verdict_mvp(&checked, &ev) {
            crate::contract::mvp::MvpVerdict::Accept => Ok(Some(ev)),
            crate::contract::mvp::MvpVerdict::Reject { reasons } => Err(format!(
                "MVP verdict REJECT：{}",
                reasons
                    .iter()
                    .map(|r| r.render())
                    .collect::<Vec<_>>()
                    .join("；")
            )),
        }
    }

    pub fn prove_and_done(
        &mut self,
        order: &str,
        stage: &str,
    ) -> Result<Option<String>, KernelError> {
        let (session, attempt, run, conditions) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => (
                    t.owner.clone(),
                    t.attempt,
                    t.run.clone(),
                    t.conditions.clone(),
                ),
                None => {
                    return Ok(Some(
                        Refusal::StageMissing {
                            stage: stage.to_string(),
                        }
                        .render(),
                    ));
                }
            }
        };
        if self
            .proving
            .iter()
            .any(|(o, s, _, _)| o == order && s == stage)
        {
            let reason = format!("{stage} 證明已在背景開始（在途），同步證明拒絕");
            self.prove_error = Some(format!(
                "prove failed: {order}:{stage}: kind=condition reason={reason}"
            ));
            return Ok(Some(reason));
        }
        if let Some(reason) = self.verdict_gate_refusal(order, stage) {
            self.prove_error = Some(format!(
                "prove failed: {order}:{stage}: kind=condition reason={reason}"
            ));
            return Ok(Some(reason));
        }
        let stage_root = self.stage_prove_root(order, stage);
        let mut quality =
            match Self::execute_conditions_in(&conditions, &run, self.prove_timeout, &stage_root) {
                Ok(q) => q,
                Err(failure) => {
                    self.prove_error = Some(format!(
                        "prove failed: {order}:{stage}: kind={} reason={}",
                        failure.kind.as_str(),
                        failure.reason
                    ));
                    return Ok(Some(failure.reason));
                }
            };
        if let Some(reason) = self.purify_check(order, stage).refusal() {
            self.prove_error = Some(format!(
                "prove failed: {order}:{stage}: kind=condition reason={reason}"
            ));
            return Ok(Some(reason));
        }
        // 263 MVP: contract-bound stages also run the contract runner;
        // a REJECT verdict blocks commit/hand-in entirely.
        match self.run_mvp_evidence(order, stage) {
            Ok(Some(ev)) => {
                quality.mvp_evidence = Some(ev);
            }
            Ok(None) => {}
            Err(reason) => {
                self.prove_error = Some(format!(
                    "prove failed: {order}:{stage}: kind=condition reason={reason}"
                ));
                return Ok(Some(reason));
            }
        }
        match self.record_quality(order, stage, quality) {
            Ok(Some(reason)) => {
                self.prove_error = Some(format!(
                    "prove failed: {order}:{stage}: kind=condition reason={reason}"
                ));
                return Ok(Some(reason));
            }
            Ok(None) => {
                self.prove_error = None;
            }
            Err(e) => {
                self.prove_error = Some(format!(
                    "prove failed: {order}:{stage}: kind=condition reason={e}"
                ));
                return Err(e);
            }
        }
        let commit_id = Self::next_command_id();
        let mut commit_cmd = Command::Commit(CommitCmd {
            stage: stage.to_string(),
            session: session.clone(),
            attempt,
            change: "micro-done".to_string(),
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(&session, &commit_id, order, &mut commit_cmd);
        let committed = match self.send(Job {
            command_id: commit_id,
            command: commit_cmd,
            order: order.to_string(),
        }) {
            Ok(v) => v,
            Err(e) => {
                self.prove_error = Some(format!(
                    "prove failed: {order}:{stage}: kind=condition reason={e}"
                ));
                return Err(e);
            }
        };
        if committed.is_some() {
            self.prove_error = Some(format!(
                "prove failed: {order}:{stage}: kind=condition reason={}",
                committed.clone().unwrap_or_default()
            ));
            return Ok(committed);
        }
        let handin_id = Self::next_command_id();
        let mut handin_cmd = Command::HandIn(HandInCmd {
            stage: stage.to_string(),
            session: session.clone(),
            attempt,
            changes: vec![Proven::from_proof("micro-done".to_string())],
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(&session, &handin_id, order, &mut handin_cmd);
        self.send(Job {
            command_id: handin_id,
            command: handin_cmd,
            order: order.to_string(),
        })
    }

    pub(crate) fn begin_prove(
        &mut self,
        order: &str,
        stage: &str,
        feedback: std::sync::mpsc::SyncSender<Envelope>,
    ) -> Result<Option<String>, KernelError> {
        use crate::transitions::TaskState;
        let (session, attempt, run, conditions) = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t) => {
                    if t.state != TaskState::Taken {
                        return Ok(Some(format!(
                            "{stage} 現在是 {}，還不能證明",
                            t.state.as_str()
                        )));
                    }
                    if t.run.trim().is_empty() && t.line != "him" {
                        return Ok(Some(
                            Refusal::RunMissing {
                                id: stage.to_string(),
                            }
                            .render(),
                        ));
                    }
                    (
                        t.owner.clone(),
                        t.attempt,
                        t.run.clone(),
                        t.conditions.clone(),
                    )
                }
                None => {
                    return Ok(Some(
                        Refusal::StageMissing {
                            stage: stage.to_string(),
                        }
                        .render(),
                    ));
                }
            }
        };
        if self
            .proving
            .iter()
            .any(|(o, s, _, _)| o == order && s == stage)
        {
            return Ok(Some(format!(
                "{stage} 證明已在背景開始（在途），重複證明拒絕"
            )));
        }
        if let Some(reason) = self.verdict_gate_refusal(order, stage) {
            return Ok(Some(reason));
        }
        let key = (
            order.to_string(),
            stage.to_string(),
            session.clone(),
            attempt,
        );
        self.proving.insert(key.clone());
        let order_owned = order.to_string();
        let stage_owned = stage.to_string();
        let prove_timeout = self.prove_timeout;
        let stage_root = self.stage_prove_root(order, stage);
        let mvp_checked = self.mvp_checked_for(order, stage);
        let spawned = std::thread::Builder::new()
            .name("work-system-proof".to_string())
            .spawn(move || {
                let (passed, quality, failure, failure_reason) = match Self::execute_conditions_in(
                    &conditions,
                    &run,
                    prove_timeout,
                    &stage_root,
                ) {
                    Ok(mut q) => {
                        // 263 MVP: contract runner + verdict inside the
                        // proof thread; REJECT fails the proof closed.
                        if let Some(checked) = &mvp_checked {
                            match crate::contract::mvp::run_mvp_with_timeout(
                                checked,
                                &stage_root,
                                prove_timeout,
                            ) {
                                Ok(ev) => match crate::contract::mvp::verdict_mvp(checked, &ev) {
                                    crate::contract::mvp::MvpVerdict::Accept => {
                                        q.mvp_evidence = Some(ev);
                                        (true, Some(q), None, String::new())
                                    }
                                    crate::contract::mvp::MvpVerdict::Reject { reasons } => (
                                        false,
                                        None,
                                        Some(FailKind::Condition),
                                        format!(
                                            "MVP verdict REJECT：{}",
                                            reasons
                                                .iter()
                                                .map(|r| r.render())
                                                .collect::<Vec<_>>()
                                                .join("；")
                                        ),
                                    ),
                                },
                                Err(e) => (
                                    false,
                                    None,
                                    Some(FailKind::Condition),
                                    format!("MVP runner 失敗：{e}"),
                                ),
                            }
                        } else {
                            (true, Some(q), None, String::new())
                        }
                    }
                    Err(f) => (false, None, Some(f.kind), f.reason),
                };
                if feedback
                    .send(Envelope::ProofDone {
                        order: order_owned,
                        stage: stage_owned,
                        session,
                        attempt,
                        passed,
                        quality,
                        failure,
                        failure_reason,
                    })
                    .is_err()
                {
                    PROOF_FEEDBACK_DROPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            });
        if let Err(e) = spawned {
            self.proving.remove(&key);
            return Err(KernelError::Io(IoFailure::from(e)));
        }
        Ok(Some(format!("證明已在背景開始：{stage}")))
    }

    pub(crate) fn on_proof_done(
        &mut self,
        order: &str,
        stage: &str,
        session: &str,
        attempt: u32,
        outcome: ProofOutcome,
    ) {
        self.proving.remove(&(
            order.to_string(),
            stage.to_string(),
            session.to_string(),
            attempt,
        ));
        let ProofOutcome {
            passed,
            quality,
            failure,
            failure_reason,
        } = outcome;
        let failure_reason = failure_reason.as_str();
        use crate::transitions::TaskState;
        if !passed {
            let kind = failure.unwrap_or(FailKind::Exit).as_str();
            self.prove_error = Some(format!(
                "prove failed: {order}:{stage}: kind={kind} reason={failure_reason}"
            ));
            return;
        }
        if let Some(reason) = self.purify_check(order, stage).refusal() {
            self.prove_error = Some(format!(
                "prove failed: {order}:{stage}: kind=condition reason={reason}"
            ));
            return;
        }
        if let Some(quality) = quality {
            match self.record_quality(order, stage, quality) {
                Ok(None) => {
                    self.prove_error = None;
                }
                Ok(Some(reason)) => {
                    self.prove_error = Some(format!(
                        "prove failed: {order}:{stage}: kind=condition reason={reason}"
                    ));
                    return;
                }
                Err(e) => {
                    self.prove_error = Some(format!(
                        "prove failed: {order}:{stage}: kind=condition reason={e}"
                    ));
                    return;
                }
            }
        }
        self.prove_error = None;
        let committed: Vec<String> = {
            let board = self.board(order);
            match board.get(stage) {
                Some(t)
                    if t.state == TaskState::Taken
                        && t.owner == session
                        && t.attempt == attempt =>
                {
                    t.changes.clone()
                }
                _ => {
                    self.prove_error = Some(format!(
                        "prove stale dropped: {order}:{stage} owner/attempt mismatch"
                    ));
                    return;
                }
            }
        };
        let proven: Vec<Proven<String>> = if committed.is_empty() {
            let id = Self::next_command_id();
            let mut commit_cmd = Command::Commit(CommitCmd {
                stage: stage.to_string(),
                session: session.to_string(),
                attempt,
                change: "micro-done".to_string(),
                pubkey: String::new(),
                sig: String::new(),
            });
            self.sign_with_session_seed(session, &id, order, &mut commit_cmd);
            let reply = self.send(Job {
                command_id: id,
                command: commit_cmd,
                order: order.to_string(),
            });
            match reply {
                Ok(None) => vec![Proven::from_proof("micro-done".to_string())],
                Ok(Some(reason)) => {
                    self.prove_error = Some(format!(
                        "prove failed: {order}:{stage}: kind=condition reason={reason}"
                    ));
                    return;
                }
                Err(e) => {
                    self.prove_error = Some(format!(
                        "prove failed: {order}:{stage}: kind=condition reason={e}"
                    ));
                    return;
                }
            }
        } else {
            committed.into_iter().map(Proven::from_proof).collect()
        };
        let handin_id = Self::next_command_id();
        let mut handin_cmd = Command::HandIn(HandInCmd {
            stage: stage.to_string(),
            session: session.to_string(),
            attempt,
            changes: proven,
            pubkey: String::new(),
            sig: String::new(),
        });
        self.sign_with_session_seed(session, &handin_id, order, &mut handin_cmd);
        match self.send(Job {
            command_id: handin_id,
            command: handin_cmd,
            order: order.to_string(),
        }) {
            Ok(None) => {}
            Ok(Some(reason)) => {
                self.prove_error = Some(format!(
                    "prove failed: {order}:{stage}: kind=condition reason={reason}"
                ));
            }
            Err(e) => {
                self.prove_error = Some(format!(
                    "prove failed: {order}:{stage}: kind=condition reason={e}"
                ));
            }
        }
    }
}

impl FailKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FailKind::Exit => "exit",
            FailKind::Timeout => "timeout",
            FailKind::Spawn => "spawn",
            FailKind::Condition => "condition",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prove_conditions_run_in_stage_workspace_root() {
        let base = std::env::temp_dir().join(format!(
            "wsrust-prove-cwd-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let stage_root = base.join("stage-root");
        std::fs::create_dir_all(&stage_root).unwrap();
        let engine_dir = base.join(".work-system-rust");
        let mut engine = Engine::open_no_sync(&engine_dir, 1_000_000_000).unwrap();
        let plan = Job {
            command_id: "p1".into(),
            order: "900".into(),
            command: Command::Plan(PlanCmd {
                stage: "s1".into(),
                line: "feature".into(),
                run: "true".into(),
                outcome: "done".into(),
                conditions: vec![crate::orderdef::ConditionDef {
                    id: "c-cwd".into(),
                    kind: crate::orderdef::ConditionKind::Example {
                        run: "echo ok > marker.txt".into(),
                    },
                }],
                deliverables: vec![crate::orderdef::Deliverable {
                    path: "marker.txt".into(),
                    conditions: vec!["c-cwd".into()],
                }],
                ..Default::default()
            }),
        };
        assert!(engine.send(plan).unwrap().is_none(), "plan accepted");
        let offer = Job {
            command_id: "o1".into(),
            order: "900".into(),
            command: Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        };
        assert!(engine.send(offer).unwrap().is_none(), "offer accepted");
        let take = Job {
            command_id: "t1".into(),
            order: "900".into(),
            command: Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: Some(stage_root.to_string_lossy().to_string()),
            }),
        };
        let reply = engine.send(take).unwrap();
        assert!(reply.is_none(), "take accepted: {reply:?}");
        let outcome = engine.prove_and_done("900", "s1").expect("prove returns");
        assert!(outcome.is_none(), "prove accepted: {outcome:?}");
        assert!(
            stage_root.join("marker.txt").is_file(),
            "condition ran with cwd=stage workspace root"
        );
        assert!(
            !base.join("marker.txt").exists(),
            "condition did not run in server/engine default cwd"
        );
        drop(engine);
        let _ = std::fs::remove_dir_all(&base);
    }
}

use sha2::{Digest, Sha256};
use std::ffi::CString;
use std::path::{Path, PathBuf};

const SEG_LEN: usize = 16 << 20;
const PAGE: usize = 4096;
const DATA_START: usize = 2 * PAGE;
const HDR_MAGIC: u32 = 0x4D4D_4C47;
const HDR_VERSION: u32 = 2;
const REC_OVERHEAD: usize = 44;

fn u32_le(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn u64_le(b: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

#[derive(Clone, Copy)]
struct Header {
    generation: u64,
    committed_len: u64,
    base_seq: u64,
}

fn segment_path(dir: &Path, idx: u64) -> PathBuf {
    dir.join(format!("seg-{idx:06}.bin"))
}

static LOCK_CONTENTION_EVENTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 累計 open_segment 遇到 flock 競態並啟動有界重試的次數（可觀測）。
pub fn lock_contention_events() -> u64 {
    LOCK_CONTENTION_EVENTS.load(std::sync::atomic::Ordering::Relaxed)
}

fn list_segments(dir: &Path) -> Vec<u64> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(rest) = name
                .strip_prefix("seg-")
                .and_then(|s| s.strip_suffix(".bin"))
                && let Ok(idx) = rest.parse::<u64>()
            {
                out.push(idx);
            }
        }
    }
    out.sort();
    out
}

pub struct MmapLog {
    dir: PathBuf,
    seg_idx: u64,
    sealed: Vec<u64>,
    base: *mut u8,
    fd: i32,
    tail: usize,
    generation: u64,
    committed_len: u64,
    synced_len: usize,
    base_seq: u64,
    next_seq: u64,
}

unsafe impl Send for MmapLog {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplicaComparison {
    pub ancestor_seq: u64,
    pub diverged: bool,
    pub divergence: Option<(u64, String, String)>,
}

#[derive(Debug)]
pub enum LogError {
    Full,
    Locked,
    Io(String),
}

impl std::fmt::Display for LogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LogError::Full => write!(f, "mmaplog full"),
            LogError::Locked => write!(f, "mmaplog locked by another process"),
            LogError::Io(m) => write!(f, "mmaplog io: {m}"),
        }
    }
}

impl MmapLog {
    fn open_segment(dir: &Path, idx: u64) -> Result<(*mut u8, i32), LogError> {
        let path = segment_path(dir, idx);
        let created = !path.exists();
        let cpath = CString::new(
            path.to_str()
                .ok_or_else(|| LogError::Io("path not utf8".into()))?,
        )
        .map_err(|e| LogError::Io(e.to_string()))?;
        let fd = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC,
                0o644,
            )
        };
        if fd < 0 {
            return Err(LogError::Io("open failed".into()));
        }
        // flock 為 open-file-description 鎖：fork 出的子行程在 exec 前（CLOEXEC 關閉前）
        // 與父行程共用同一 description，並行測試下重開可能短暫撞鎖。有界重試（2 秒）容忍
        // 此類瞬態持有；真持有者仍在 2 秒後以 Locked fail-closed，禁止無限等待。
        let mut lock_rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if lock_rc != 0 {
            LOCK_CONTENTION_EVENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(10));
                lock_rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
                if lock_rc == 0 {
                    break;
                }
            }
        }
        if lock_rc != 0 {
            unsafe { libc::close(fd) };
            return Err(LogError::Locked);
        }
        let existing_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if existing_len > SEG_LEN as u64 {
            unsafe { libc::close(fd) };
            return Err(LogError::Io("segment larger than SEG_LEN".into()));
        }
        if created || existing_len < SEG_LEN as u64 {
            if unsafe { libc::ftruncate(fd, SEG_LEN as libc::off_t) } != 0 {
                return Err(LogError::Io("ftruncate failed".into()));
            }
            if unsafe { libc::fsync(fd) } != 0 {
                return Err(LogError::Io("fsync segment failed".into()));
            }
            let dir_cpath = CString::new(
                dir.to_str()
                    .ok_or_else(|| LogError::Io("dir not utf8".into()))?,
            )
            .map_err(|e| LogError::Io(e.to_string()))?;
            let dir_fd =
                unsafe { libc::open(dir_cpath.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY) };
            if dir_fd < 0 {
                return Err(LogError::Io("open dir for fsync failed".into()));
            }
            let rc = unsafe { libc::fsync(dir_fd) };
            unsafe { libc::close(dir_fd) };
            if rc != 0 {
                return Err(LogError::Io("fsync dir after segment create failed".into()));
            }
        }
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SEG_LEN,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if base == libc::MAP_FAILED {
            return Err(LogError::Io("mmap failed".into()));
        }
        Ok((base as *mut u8, fd))
    }

    pub fn open(dir: &Path) -> Result<MmapLog, LogError> {
        std::fs::create_dir_all(dir)
            .map_err(|e| LogError::Io(format!("create_dir_all {}: {e}", dir.display())))?;
        let segs = list_segments(dir);
        let idx = segs.last().copied().unwrap_or(0);
        let (base, fd) = Self::open_segment(dir, idx)?;
        let sealed = if segs.len() > 1 {
            segs[..segs.len() - 1].to_vec()
        } else {
            Vec::new()
        };
        let mut log = MmapLog {
            dir: dir.to_path_buf(),
            seg_idx: idx,
            sealed,
            base,
            fd,
            tail: 0,
            generation: 0,
            committed_len: 0,
            synced_len: 0,
            base_seq: 0,
            next_seq: 0,
        };
        let (generation, committed, _base_seq, valid_len, count) = log.scan();
        log.generation = generation;
        log.committed_len = committed;
        log.synced_len = committed as usize;
        log.tail = valid_len;
        log.next_seq = count;
        Ok(log)
    }

    fn header_at(&self, slot: usize) -> Option<Header> {
        let off = slot * PAGE;
        let bytes = unsafe { std::slice::from_raw_parts(self.base.add(off), 64) };
        let magic = u32_le(bytes, 0)?;
        let version = u32_le(bytes, 4)?;
        if magic != HDR_MAGIC || version != HDR_VERSION {
            return None;
        }
        let head = bytes.get(0..32)?;
        if sha256(head) != *bytes.get(32..64)? {
            return None;
        }
        Some(Header {
            generation: u64_le(bytes, 8)?,
            committed_len: u64_le(bytes, 16)?,
            base_seq: u64_le(bytes, 24)?,
        })
    }

    fn scan_records(&self, limit: usize) -> (Vec<(u64, Vec<u8>)>, usize) {
        let mut out = Vec::new();
        let mut off = DATA_START;
        let end = DATA_START + limit.min(SEG_LEN - DATA_START);
        while off + REC_OVERHEAD <= end {
            let rec = unsafe { std::slice::from_raw_parts(self.base.add(off), REC_OVERHEAD) };
            let Some(len) = u32_le(rec, 0).map(|v| v as usize) else {
                break;
            };
            if len == 0 || off + REC_OVERHEAD + len > end {
                break;
            }
            if off + REC_OVERHEAD + len > end && !out.is_empty() && limit < SEG_LEN {
                break;
            }
            let seq = u64::from_le_bytes(rec[4..12].try_into().unwrap());
            let payload =
                unsafe { std::slice::from_raw_parts(self.base.add(off + REC_OVERHEAD), len) };
            let mut buf = Vec::with_capacity(8 + len);
            buf.extend_from_slice(&seq.to_le_bytes());
            buf.extend_from_slice(payload);
            if sha256(&buf) != rec[12..44] {
                break;
            }
            out.push((seq, payload.to_vec()));
            off += REC_OVERHEAD + len;
        }
        (out, off - DATA_START)
    }

    fn scan(&self) -> (u64, u64, u64, usize, u64) {
        let best = [self.header_at(0), self.header_at(1)]
            .into_iter()
            .flatten()
            .max_by_key(|h| h.generation)
            .unwrap_or(Header {
                generation: 0,
                committed_len: 0,
                base_seq: 0,
            });
        let (records, valid_len) = self.scan_records(SEG_LEN - DATA_START);
        let next = records
            .last()
            .map(|(seq, _)| *seq + 1)
            .unwrap_or(best.base_seq);
        (
            best.generation,
            best.committed_len,
            best.base_seq,
            valid_len,
            next,
        )
    }

    pub fn append(&mut self, payload: &[u8]) -> Result<u64, LogError> {
        let total = REC_OVERHEAD + payload.len();
        if DATA_START + self.tail + total > SEG_LEN {
            return Err(LogError::Full);
        }
        let seq = self.next_seq;
        let off = DATA_START + self.tail;
        let mut digest_input = Vec::with_capacity(8 + payload.len());
        digest_input.extend_from_slice(&seq.to_le_bytes());
        digest_input.extend_from_slice(payload);
        let digest = sha256(&digest_input);
        unsafe {
            let dst = self.base.add(off);
            std::ptr::copy_nonoverlapping((payload.len() as u32).to_le_bytes().as_ptr(), dst, 4);
            std::ptr::copy_nonoverlapping(seq.to_le_bytes().as_ptr(), dst.add(4), 8);
            std::ptr::copy_nonoverlapping(digest.as_ptr(), dst.add(12), 32);
            std::ptr::copy_nonoverlapping(payload.as_ptr(), dst.add(REC_OVERHEAD), payload.len());
        }
        self.tail += total;
        self.next_seq += 1;
        Ok(seq)
    }

    pub fn sync_key(&mut self) -> Result<(), LogError> {
        self.publish(self.tail as u64)
    }

    fn publish(&mut self, committed_len: u64) -> Result<(), LogError> {
        let target = (committed_len as usize).min(self.tail);
        let start_page = self.synced_len / PAGE * PAGE;
        if target > self.synced_len {
            let start = DATA_START + start_page;
            let len = DATA_START + target - start;
            let rc = unsafe {
                libc::msync(
                    self.base.add(start) as *mut libc::c_void,
                    len,
                    libc::MS_SYNC,
                )
            };
            if rc != 0 {
                return Err(LogError::Io("msync data failed".into()));
            }
            self.synced_len = target;
        }
        let new_gen = self.generation + 1;
        self.write_header(new_gen, committed_len)?;
        self.generation = new_gen;
        self.committed_len = committed_len;
        Ok(())
    }

    fn write_header(&self, generation: u64, committed_len: u64) -> Result<(), LogError> {
        let slot = (generation % 2) as usize;
        let off = slot * PAGE;
        let mut hdr = [0u8; 64];
        hdr[0..4].copy_from_slice(&HDR_MAGIC.to_le_bytes());
        hdr[4..8].copy_from_slice(&HDR_VERSION.to_le_bytes());
        hdr[8..16].copy_from_slice(&generation.to_le_bytes());
        hdr[16..24].copy_from_slice(&committed_len.to_le_bytes());
        hdr[24..32].copy_from_slice(&self.next_seq.to_le_bytes());
        let digest = sha256(&hdr[0..32]);
        hdr[32..64].copy_from_slice(&digest);
        unsafe {
            std::ptr::copy_nonoverlapping(hdr.as_ptr(), self.base.add(off), hdr.len());
            let rc = libc::msync(self.base.add(off) as *mut libc::c_void, PAGE, libc::MS_SYNC);
            if rc != 0 {
                return Err(LogError::Io("msync header failed".into()));
            }
        }
        Ok(())
    }

    pub fn rotate(&mut self) -> Result<(), LogError> {
        self.publish(self.tail as u64)?;
        let old_idx = self.seg_idx;
        let old_base = self.base;
        let old_fd = self.fd;
        let new_idx = old_idx + 1;
        let (new_base, new_fd) = Self::open_segment(&self.dir, new_idx)?;
        self.base = new_base;
        self.fd = new_fd;
        self.seg_idx = new_idx;
        self.base_seq = self.next_seq;
        self.tail = 0;
        self.committed_len = 0;
        self.synced_len = 0;
        self.write_header(self.generation + 1, 0)?;
        self.generation += 1;
        unsafe {
            libc::munmap(old_base as *mut libc::c_void, SEG_LEN);
            libc::close(old_fd);
        }
        self.sealed.push(old_idx);
        Ok(())
    }

    fn scan_segment_records(&self, idx: u64) -> Option<Vec<(u64, Vec<u8>)>> {
        let Ok((base, fd)) = Self::open_segment(&self.dir, idx) else {
            return None;
        };
        let temp = MmapLog {
            dir: self.dir.clone(),
            seg_idx: idx,
            sealed: Vec::new(),
            base,
            fd,
            tail: 0,
            generation: 0,
            committed_len: 0,
            synced_len: 0,
            base_seq: 0,
            next_seq: 0,
        };
        let (records, _) = temp.scan_records(SEG_LEN - DATA_START);
        Some(records)
    }

    pub fn gc_sealed_through(&mut self, checkpoint_seq: u64) -> Result<(), LogError> {
        let sealed = std::mem::take(&mut self.sealed);
        let mut retained = Vec::new();
        for idx in sealed {
            let scanned = self.scan_segment_records(idx);
            let deletable = match &scanned {
                None => false,
                Some(records) => records.last().is_none_or(|(max, _)| *max <= checkpoint_seq),
            };
            if deletable {
                let _ = std::fs::remove_file(segment_path(&self.dir, idx));
            } else {
                retained.push(idx);
            }
        }
        self.sealed = retained;
        Ok(())
    }

    pub fn append_with_rotate(&mut self, payload: &[u8]) -> Result<u64, LogError> {
        match self.append(payload) {
            Err(LogError::Full) => {
                self.rotate()?;
                self.append(payload)
            }
            other => other,
        }
    }

    pub fn recover_committed(&self) -> Vec<(u64, Vec<u8>)> {
        let mut out = Vec::new();
        for idx in &self.sealed {
            out.extend(self.scan_segment_records(*idx).unwrap_or_default());
        }
        out.extend(self.scan_records(self.committed_len as usize).0);
        out
    }

    pub fn recover_volatile(&self) -> Vec<(u64, Vec<u8>)> {
        let mut out = Vec::new();
        for idx in &self.sealed {
            out.extend(self.scan_segment_records(*idx).unwrap_or_default());
        }
        out.extend(self.scan_records(SEG_LEN - DATA_START).0);
        out
    }

    /// 唯讀掃描單一 segment 檔：不取 flock、不 mmap 寫入，僅以位元組切片驗 digest 後回 records。
    pub fn scan_segment_readonly(path: &Path) -> Result<Vec<(u64, Vec<u8>)>, LogError> {
        let data = std::fs::read(path).map_err(|e| LogError::Io(e.to_string()))?;
        let mut out = Vec::new();
        let end = data.len().min(SEG_LEN);
        let mut off = DATA_START;
        while off + REC_OVERHEAD <= end {
            let rec = &data[off..off + REC_OVERHEAD];
            let Some(len) = u32_le(rec, 0).map(|v| v as usize) else {
                break;
            };
            if len == 0 || off + REC_OVERHEAD + len > end {
                break;
            }
            let seq = u64::from_le_bytes(rec[4..12].try_into().unwrap());
            let payload = &data[off + REC_OVERHEAD..off + REC_OVERHEAD + len];
            let mut buf = Vec::with_capacity(8 + len);
            buf.extend_from_slice(&seq.to_le_bytes());
            buf.extend_from_slice(payload);
            if sha256(&buf) != rec[12..44] {
                break;
            }
            out.push((seq, payload.to_vec()));
            off += REC_OVERHEAD + len;
        }
        Ok(out)
    }

    /// 唯讀讀取目錄下全部 segments 的 records（依 seg 序），不取任何鎖。
    pub fn read_only_records(dir: &Path) -> Result<Vec<(u64, Vec<u8>)>, LogError> {
        let mut out = Vec::new();
        for idx in list_segments(dir) {
            out.extend(Self::scan_segment_readonly(&segment_path(dir, idx))?);
        }
        Ok(out)
    }

    /// 複本偵測（171 §3）：逐 record 比對兩目錄 segments 的 (seq, payload)，
    /// 回共同祖先 seq 與首分叉點 (seq, hash_a, hash_b)。單邊為前綴不算分叉。
    /// 僅偵測面：不合併、不寫入，promotion/領養不在此函式。
    pub fn compare_replicas(a_dir: &Path, b_dir: &Path) -> Result<ReplicaComparison, LogError> {
        let a = MmapLog::read_only_records(a_dir)?;
        let b = MmapLog::read_only_records(b_dir)?;
        let mut i = 0;
        while i < a.len() && i < b.len() && a[i].0 == b[i].0 && a[i].1 == b[i].1 {
            i += 1;
        }
        let ancestor_seq = if i == 0 { 0 } else { a[i - 1].0 };
        if i >= a.len() || i >= b.len() {
            return Ok(ReplicaComparison {
                ancestor_seq,
                diverged: false,
                divergence: None,
            });
        }
        let hex = |data: &[u8]| {
            sha256(data)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        Ok(ReplicaComparison {
            ancestor_seq,
            diverged: true,
            divergence: Some((a[i].0, hex(&a[i].1), hex(&b[i].1))),
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn committed_len(&self) -> u64 {
        self.committed_len
    }

    pub fn tail(&self) -> usize {
        self.tail
    }

    pub fn segment_index(&self) -> u64 {
        self.seg_idx
    }
}

impl Drop for MmapLog {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.base as *mut libc::c_void, SEG_LEN);
            libc::close(self.fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    fn tmpdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wsrust-mmaplog2-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn mmaplog_committed_watermark_enforced() {
        let dir = tmpdir("watermark");
        {
            let mut log = MmapLog::open(&dir).unwrap();
            log.append(b"alpha").unwrap();
            log.append(b"beta").unwrap();
            log.sync_key().unwrap();
            log.append(b"uncommitted").unwrap();
        }
        let log = MmapLog::open(&dir).unwrap();
        assert_eq!(
            log.recover_committed(),
            vec![(0, b"alpha".to_vec()), (1, b"beta".to_vec())]
        );
        assert_eq!(log.recover_volatile().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compare_replicas_identical_prefix_and_diverged() {
        let dir_a = tmpdir("replica-a");
        let dir_b = tmpdir("replica-b");
        let mut log_a = MmapLog::open(&dir_a).unwrap();
        let mut log_b = MmapLog::open(&dir_b).unwrap();
        for payload in [b"one".as_slice(), b"two", b"three"] {
            log_a.append(payload).unwrap();
        }
        for payload in [b"one".as_slice(), b"two"] {
            log_b.append(payload).unwrap();
        }
        log_a.sync_key().unwrap();
        log_b.sync_key().unwrap();
        let prefix = MmapLog::compare_replicas(&dir_a, &dir_b).unwrap();
        assert!(!prefix.diverged, "prefix replica is not diverged");
        assert_eq!(prefix.ancestor_seq, 1);
        assert!(prefix.divergence.is_none());
        log_b.append(b"forked").unwrap();
        log_b.sync_key().unwrap();
        let diverged = MmapLog::compare_replicas(&dir_a, &dir_b).unwrap();
        assert!(diverged.diverged, "same seq different payload is diverged");
        assert_eq!(diverged.ancestor_seq, 1);
        let (seq, hash_a, hash_b) = diverged.divergence.expect("divergence point named");
        assert_eq!(seq, 2);
        assert_ne!(hash_a, hash_b);
        drop(log_a);
        drop(log_b);
        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn mmaplog_second_open_locked() {
        let dir = tmpdir("lock");
        let log = MmapLog::open(&dir).unwrap();
        match MmapLog::open(&dir) {
            Err(LogError::Locked) => {}
            other => panic!("expected Locked, got {}", other.is_ok()),
        }
        drop(log);
        let again = MmapLog::open(&dir).unwrap();
        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_open_segment_retries_transient_lock_then_succeeds() {
        let dir = tmpdir("transient-lock");
        std::fs::create_dir_all(&dir).unwrap();
        let seg = segment_path(&dir, 0);
        let cpath = CString::new(seg.as_os_str().as_encoded_bytes()).unwrap();
        let hold_fd = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC,
                0o644,
            )
        };
        assert!(
            hold_fd >= 0,
            "holder open failed: {}",
            std::io::Error::last_os_error()
        );
        let rc = unsafe { libc::flock(hold_fd, libc::LOCK_EX | libc::LOCK_NB) };
        assert_eq!(
            rc,
            0,
            "holder flock failed: {}",
            std::io::Error::last_os_error()
        );
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            unsafe {
                libc::flock(hold_fd, libc::LOCK_UN);
                libc::close(hold_fd);
            }
        });
        let opened = MmapLog::open_segment(&dir, 0);
        let _ = releaser.join();
        let (base, fd) =
            opened.expect("瞬態持鎖在有界重試期內釋放時，open_segment 應重試成功而非立即 Locked");
        unsafe {
            libc::munmap(base as *mut libc::c_void, SEG_LEN);
            libc::close(fd);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_rotate_recycles_segment() {
        let dir = tmpdir("rotate");
        let mut log = MmapLog::open(&dir).unwrap();
        let big = vec![b'x'; 200_000];
        for _ in 0..100 {
            log.append_with_rotate(&big).unwrap();
        }
        log.sync_key().unwrap();
        assert!(log.segment_index() >= 1);
        let committed = log.recover_committed();
        assert!(!committed.is_empty());
        drop(log);
        let log2 = MmapLog::open(&dir).unwrap();
        let committed2 = log2.recover_committed();
        assert!(!committed2.is_empty() && committed2.iter().all(|(_, p)| p.len() == 200_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_rotate_without_checkpoint_recovers_all_acked_after_reopen() {
        let dir = tmpdir("rotate-crash");
        let mut acked = Vec::new();
        {
            let mut log = MmapLog::open(&dir).unwrap();
            let big = vec![b'x'; 200_000];
            for _ in 0..100 {
                acked.push(log.append_with_rotate(&big).unwrap());
            }
            assert!(log.segment_index() >= 1, "rotation must have happened");
        }
        let log2 = MmapLog::open(&dir).unwrap();
        let recovered: Vec<u64> = log2
            .recover_volatile()
            .iter()
            .map(|(seq, _)| *seq)
            .collect();
        assert_eq!(
            recovered, acked,
            "every acked seq survives rotate-without-checkpoint reopen"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_short_segment_file_is_repaired_not_sigbus() {
        let dir = tmpdir("shortseg");
        std::fs::create_dir_all(&dir).unwrap();
        let seg = segment_path(&dir, 0);
        let f = std::fs::File::create(&seg).unwrap();
        f.set_len((SEG_LEN / 2) as u64).unwrap();
        drop(f);
        let mut log = MmapLog::open(&dir).unwrap();
        assert_eq!(
            std::fs::metadata(&seg).unwrap().len(),
            SEG_LEN as u64,
            "short segment extended to SEG_LEN"
        );
        log.append(b"after-repair").unwrap();
        log.sync_key().unwrap();
        drop(log);
        let log2 = MmapLog::open(&dir).unwrap();
        assert_eq!(
            log2.recover_committed(),
            vec![(0, b"after-repair".to_vec())]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_gc_sealed_through_checkpoint_watermark() {
        let dir = tmpdir("gc-watermark");
        let mut log = MmapLog::open(&dir).unwrap();
        let big = vec![b'x'; 200_000];
        let mut acked = Vec::new();
        for _ in 0..100 {
            acked.push(log.append_with_rotate(&big).unwrap());
        }
        assert!(log.segment_index() >= 1);
        let sealed_before = list_segments(&dir).len();
        assert!(
            sealed_before >= 2,
            "sealed segments retained until gc: {sealed_before}"
        );
        log.gc_sealed_through(acked[50]).unwrap();
        assert_eq!(
            list_segments(&dir).len(),
            sealed_before,
            "segment past watermark retained"
        );
        log.gc_sealed_through(acked[99]).unwrap();
        assert_eq!(
            list_segments(&dir).len(),
            1,
            "covered sealed segments reclaimed, active retained"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_next_seq_continues_after_reopen_post_publish() {
        let dir = tmpdir("reopen-nextseq");
        let big = vec![b'x'; 200_000];
        {
            let mut log = MmapLog::open(&dir).unwrap();
            for _ in 0..100 {
                log.append_with_rotate(&big).unwrap();
            }
            log.sync_key().unwrap();
        }
        let mut log2 = MmapLog::open(&dir).unwrap();
        assert_eq!(log2.append(b"after").unwrap(), 100);
        let seqs: Vec<u64> = log2.recover_volatile().iter().map(|(s, _)| *s).collect();
        assert_eq!(seqs, (0..=100).collect::<Vec<u64>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_uncommitted_tail_is_not_recovered_as_committed() {
        let dir = tmpdir("uncommitted0");
        {
            let mut log = MmapLog::open(&dir).unwrap();
            log.append(b"never-synced").unwrap();
        }
        let log = MmapLog::open(&dir).unwrap();
        assert!(
            log.recover_committed().is_empty(),
            "nothing was ever committed"
        );
        assert_eq!(
            log.recover_volatile().len(),
            1,
            "volatile scan still sees the appended record"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_torn_tail_excluded() {
        let dir = tmpdir("torn");
        {
            let mut log = MmapLog::open(&dir).unwrap();
            log.append(b"one").unwrap();
            log.append(b"two").unwrap();
            log.sync_key().unwrap();
            log.append(b"three").unwrap();
            log.sync_key().unwrap();
        }
        let seg = segment_path(&dir, 0);
        let mut bytes = std::fs::read(&seg).unwrap();
        let rec = REC_OVERHEAD + 3;
        let victim = DATA_START + rec + rec + REC_OVERHEAD + 1;
        bytes[victim] ^= 0xff;
        std::fs::write(&seg, &bytes).unwrap();
        let log = MmapLog::open(&dir).unwrap();
        assert_eq!(
            log.recover_committed(),
            vec![(0, b"one".to_vec()), (1, b"two".to_vec())]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmaplog_survives_sigkill_with_watermark() {
        let manifest_owned: std::path::PathBuf = {
            let compiled = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            if compiled.join("Cargo.toml").exists() {
                compiled.to_path_buf()
            } else {
                std::env::current_exe()
                    .unwrap()
                    .ancestors()
                    .find(|a| a.join("Cargo.toml").exists() && a.join("src/lib.rs").exists())
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| compiled.to_path_buf())
            }
        };
        let manifest = manifest_owned.as_path();
        let cargo_bin = {
            let from_env = env!("CARGO");
            let mut candidates: Vec<std::path::PathBuf> = Vec::new();
            if from_env.contains('/') {
                candidates.push(std::path::PathBuf::from(from_env));
            }
            if let Ok(home) = std::env::var("HOME") {
                candidates.push(std::path::Path::new(&home).join(".cargo/bin/cargo"));
            }
            if let Ok(path) = std::env::var("PATH") {
                for dir in path.split(':') {
                    candidates.push(std::path::Path::new(dir).join("cargo"));
                }
            }
            if let Ok(user) = std::env::var("USER") {
                candidates
                    .push(std::path::Path::new(&format!("/home/{user}")).join(".cargo/bin/cargo"));
            }
            candidates
                .into_iter()
                .find(|p| p.exists())
                .unwrap_or_else(|| std::path::PathBuf::from("cargo"))
        };
        let built = Command::new(&cargo_bin)
            .args(["build", "--quiet"])
            .current_dir(manifest)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap_or_else(|e| {
                panic!(
                    "spawn {} in {} failed: {e}",
                    cargo_bin.display(),
                    manifest.display()
                )
            });
        assert!(built.success(), "cargo build failed");
        let bin = manifest.join("target/debug/work-system-rust");
        assert!(bin.is_file(), "bin not built: {}", bin.display());
        let dir = tmpdir("sigkill");
        let mut child = Command::new(&bin)
            .args(["mmaplog-child", dir.to_str().unwrap()])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.contains("READY"), "child said: {line}");
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGKILL) };
        let status = child.wait().unwrap();
        assert!(!status.success());
        let log = MmapLog::open(&dir).unwrap();
        assert_eq!(log.recover_committed(), vec![(0, b"child-1".to_vec())]);
        assert_eq!(log.recover_volatile().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

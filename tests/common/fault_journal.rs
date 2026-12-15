//! 確定性故障後端（167 第一步）：在 `Journal` trait 之上包裝內層 journal。
//!
//! 模型：`volatile` 是尚未 sync 的頁快取批；`sync()` 才把它送入內層（持久）。
//! 三種故障皆由種子導出的 `FaultPlan` 決定，觸發點是 append/sync 邊界（報告 185
//! 的 B3/LazyFS 形狀：只在持久化界線注入，不做時間隨機殺）。
//!
//! - lost write：邊界到達時整批未 sync 緩衝丟棄，程序視同死亡。
//! - torn write：第 n 次 sync 只寫入前綴（byte 截斷），其餘丟失，程序視同死亡。
//! - kill-at-append-boundary：第 n 次 append/sync 完成後程序死亡，未 sync 緩衝不入持久層。
//!
//! 本檔只在 tests 域使用；`Engine` 無公開 journal 注入接縫，無法直接接受本包裝
//! （要改 `src/` 既有語意，依派工停手回報，不在此擴 trait）。

use work_system_rust::errors::{IoFailure, KernelError};
use work_system_rust::journal::Journal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    LostWrite,
    TornWrite,
    KillAtBoundary,
    None,
}

impl FaultKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FaultKind::LostWrite => "lost",
            FaultKind::TornWrite => "torn",
            FaultKind::KillAtBoundary => "kill",
            FaultKind::None => "none",
        }
    }
}

/// 種子驅動的故障計畫：確定性、同種子同計畫。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultPlan {
    pub kind: FaultKind,
    /// 邊界序號：kill/lost 計 append+sync 次數，torn 計 sync 次數（1 起）。
    pub at_op: u64,
    /// torn 時保留的 byte 數上限（實際保留 < 批長，保證真截斷）。
    pub torn_keep: usize,
}

impl FaultPlan {
    pub fn none() -> Self {
        Self {
            kind: FaultKind::None,
            at_op: u64::MAX,
            torn_keep: usize::MAX,
        }
    }

    pub fn from_seed(seed: u64) -> Self {
        // 不可只用 seed|1：偶奇種子會塌成同一計畫。混頻後再置底位避零狀態。
        let mut rng =
            SimpleRng((seed ^ 0x5eed_5eed_5eed_5eed).wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
        let kind = match rng.below(3) {
            0 => FaultKind::LostWrite,
            1 => FaultKind::TornWrite,
            _ => FaultKind::KillAtBoundary,
        };
        let at_op = 1 + rng.below(8) as u64;
        // torn 保留比例 10%..90%。
        let torn_keep = 1 + rng.below(80) as usize;
        Self {
            kind,
            at_op,
            torn_keep,
        }
    }
}

pub struct SimpleRng(pub u64);

impl SimpleRng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn dead_err() -> KernelError {
    KernelError::FlushFailed(IoFailure::message(
        "fault-journal: simulated process death".to_string(),
    ))
}

pub struct FaultJournal<J: Journal> {
    inner: J,
    volatile: String,
    plan: FaultPlan,
    ops: u64,
    syncs: u64,
    triggered: bool,
    dead: bool,
}

impl<J: Journal> FaultJournal<J> {
    pub fn with_plan(inner: J, plan: FaultPlan) -> Self {
        Self {
            inner,
            volatile: String::new(),
            plan,
            ops: 0,
            syncs: 0,
            triggered: false,
            dead: false,
        }
    }

    pub fn from_seed(inner: J, seed: u64) -> Self {
        Self::with_plan(inner, FaultPlan::from_seed(seed))
    }

    pub fn plan(&self) -> FaultPlan {
        self.plan
    }

    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// 內層實際持久內容（已 sync 部分）。
    pub fn durable_image(&self) -> String {
        self.inner.read_all()
    }

    fn boundary_reached(&self) -> bool {
        !self.triggered
            && matches!(
                self.plan.kind,
                FaultKind::KillAtBoundary | FaultKind::LostWrite
            )
            && self.ops >= self.plan.at_op
    }

    fn apply_boundary(&mut self) {
        if !self.boundary_reached() {
            return;
        }
        self.triggered = true;
        if self.plan.kind == FaultKind::LostWrite {
            self.volatile.clear();
        }
        self.dead = true;
    }
}

impl<J: Journal> Journal for FaultJournal<J> {
    fn append(&mut self, payload: &str) -> Result<(), KernelError> {
        if self.dead {
            return Err(dead_err());
        }
        self.ops += 1;
        self.volatile.push_str(payload);
        self.apply_boundary();
        Ok(())
    }

    fn sync(&mut self) -> Result<(), KernelError> {
        if self.dead {
            return Err(dead_err());
        }
        self.ops += 1;
        self.syncs += 1;
        if self.plan.kind == FaultKind::TornWrite
            && !self.triggered
            && self.syncs >= self.plan.at_op
        {
            self.triggered = true;
            let len = self.volatile.len();
            // 保留前綴：torn_keep 是比例意圖值，套用到「至少留 1 byte、至少丟 1 byte」。
            let keep = if len <= 1 {
                len
            } else {
                let pct_keep = (len.saturating_mul(self.plan.torn_keep.max(1)).min(len * 90)) / 100;
                pct_keep.clamp(1, len - 1)
            };
            let mut keep = keep;
            while keep > 0 && !self.volatile.is_char_boundary(keep) {
                keep -= 1;
            }
            let prefix = self.volatile[..keep].to_string();
            self.inner.append(&prefix)?;
            self.inner.sync()?;
            self.volatile.clear();
            self.dead = true;
            return Ok(());
        }
        if !self.volatile.is_empty() {
            let batch = std::mem::take(&mut self.volatile);
            self.inner.append(&batch)?;
        }
        self.inner.sync()?;
        self.apply_boundary();
        Ok(())
    }

    fn read_all(&self) -> String {
        if self.dead {
            self.inner.read_all()
        } else {
            let mut text = self.inner.read_all();
            text.push_str(&self.volatile);
            text
        }
    }

    fn reset(&mut self) -> Result<(), KernelError> {
        self.inner.reset()?;
        self.volatile.clear();
        self.ops = 0;
        self.syncs = 0;
        self.triggered = false;
        self.dead = false;
        Ok(())
    }

    fn gc_segments(&mut self, checkpoint_seq: u64) -> Result<(), KernelError> {
        if self.dead {
            return Err(dead_err());
        }
        self.inner.gc_segments(checkpoint_seq)
    }

    fn is_file_journal(&self) -> bool {
        self.inner.is_file_journal()
    }
}

#[allow(dead_code)]
pub mod fault_journal;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use work_system_rust::engine::{Command, Job};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn tempdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ws-test-{}-{}-{}", std::process::id(), tag, n));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[allow(dead_code)]
pub fn job(order: &str, command_id: &str, command: Command) -> Job {
    Job {
        command_id: command_id.to_string(),
        command,
        order: order.to_string(),
    }
}

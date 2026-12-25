//! A1 formal gate (order 263, T1): Lean build, no sorry-class escapes,
//! theorem-count ratchet, key theorem names, and a mutation anchor
//! (removing the plan guard must break the build).

use std::path::{Path, PathBuf};
use std::process::Command;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn lean_dir() -> PathBuf {
    manifest_dir().join("dev-archive/design/lean")
}

fn find_lake() -> PathBuf {
    if let Ok(p) = std::env::var("WS_LAKE") {
        let path = PathBuf::from(p);
        assert!(path.is_file(), "WS_LAKE points at missing file: {path:?}");
        return path;
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let cand = Path::new(dir).join("lake");
            if cand.is_file() {
                let out = Command::new(&cand).arg("--version").output();
                if out.is_ok_and(|o| o.status.success()) {
                    return cand;
                }
            }
        }
    }
    let home = std::env::var("HOME").expect("HOME set");
    let elan_bin = Path::new(&home).join(".elan/bin/lake");
    if elan_bin.is_file() {
        return elan_bin;
    }
    let toolchains = Path::new(&home).join(".elan/toolchains");
    if let Ok(entries) = std::fs::read_dir(&toolchains) {
        for entry in entries.flatten() {
            let cand = entry.path().join("bin/lake");
            if cand.is_file() {
                return cand;
            }
        }
    }
    panic!("lake not found: install Lean via elan or set WS_LAKE");
}

fn run_lake_build(dir: &Path) -> std::process::Output {
    let lake = find_lake();
    // elan's lake is a shell wrapper needing dirname etc.; ensure a
    // sane PATH for the child regardless of the test harness env.
    let mut path_env = std::env::var("PATH").unwrap_or_default();
    if !path_env.split(':').any(|d| d == "/usr/bin") {
        path_env = format!("/usr/bin:/bin:{path_env}");
    }
    Command::new(&lake)
        .arg("build")
        .current_dir(dir)
        .env("PATH", path_env)
        .output()
        .expect("spawn lake build")
}

fn count_theorems(text: &str) -> usize {
    text.lines()
        .filter(|line| line.trim_start().starts_with("theorem "))
        .count()
}

fn read_lean(rel: &str) -> String {
    std::fs::read_to_string(lean_dir().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

#[test]
fn lean_build_succeeds() {
    let out = run_lake_build(&lean_dir());
    assert!(
        out.status.success(),
        "lake build failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn no_sorry_or_escape_hatches() {
    for rel in ["WorkKernel/IntentContract.lean", "WorkKernel/MvpGate.lean"] {
        let text = read_lean(rel);
        for banned in ["sorry", "admit", "native_decide"] {
            assert!(
                !text.contains(banned),
                "{rel} contains banned token {banned:?}"
            );
        }
        // `axiom ` as a declaration start (word-boundary-ish check).
        for line in text.lines() {
            let trimmed = line.trim_start();
            assert!(
                !trimmed.starts_with("axiom "),
                "{rel} declares an axiom: {line}"
            );
        }
    }
}

#[test]
fn theorem_count_ratchet_and_key_names() {
    let baseline: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest_dir().join("dev-archive/design/mvp-baseline.json"))
            .expect("mvp-baseline.json readable"),
    )
    .expect("mvp-baseline.json parses");
    let intent_min = baseline["formal"]["intent_contract_theorems_min"]
        .as_u64()
        .expect("baseline intent min");
    let mvp_min = baseline["formal"]["mvp_gate_theorems_min"]
        .as_u64()
        .expect("baseline mvp min");
    let intent_n = count_theorems(&read_lean("WorkKernel/IntentContract.lean"));
    let mvp_n = count_theorems(&read_lean("WorkKernel/MvpGate.lean"));
    assert!(
        (intent_n as u64) >= intent_min,
        "IntentContract theorems {intent_n} below ratchet {intent_min}"
    );
    assert!(
        (mvp_n as u64) >= mvp_min,
        "MvpGate theorems {mvp_n} below ratchet {mvp_min}"
    );
    let gate = read_lean("WorkKernel/MvpGate.lean");
    for key in [
        "plan_requires_checked_contract",
        "accept_requires_verdict_accept",
        "reject_leaves_state_unchanged",
        "self_accept_blocked",
        "settle_no_bypass",
        "ratchet_monotonic",
    ] {
        assert!(gate.contains(key), "MvpGate missing key theorem {key}");
    }
}

fn copy_project(dst: &Path) {
    let src = lean_dir();
    std::fs::create_dir_all(dst.join("WorkKernel")).expect("create copied WorkKernel");
    for name in ["Kernel.lean", "IntentContract.lean", "MvpGate.lean"] {
        std::fs::copy(
            src.join("WorkKernel").join(name),
            dst.join("WorkKernel").join(name),
        )
        .unwrap_or_else(|e| panic!("copy {name}: {e}"));
    }
    for name in [
        "WorkKernel.lean",
        "lakefile.lean",
        "lean-toolchain",
        "lake-manifest.json",
    ] {
        let from = src.join(name);
        if from.is_file() {
            std::fs::copy(&from, dst.join(name)).unwrap_or_else(|e| panic!("copy {name}: {e}"));
        }
    }
}

#[test]
fn mutation_removing_plan_guard_breaks_build() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dst = std::env::temp_dir().join(format!(
        "mvp-formal-mutation-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dst);
    copy_project(&dst);
    let gate_path = dst.join("WorkKernel/MvpGate.lean");
    let original = std::fs::read_to_string(&gate_path).expect("read copied MvpGate");
    let anchor = "def planAllowed (c : RawContract) : Bool := checkMvp c";
    assert!(
        original.contains(anchor),
        "mutation anchor present in MvpGate"
    );
    let mutated = original.replace(anchor, "def planAllowed (_c : RawContract) : Bool := true");
    std::fs::write(&gate_path, mutated).expect("write mutated MvpGate");
    let out = run_lake_build(&dst);
    let _ = std::fs::remove_dir_all(&dst);
    assert!(
        !out.status.success(),
        "mutated MvpGate (plan guard removed) must fail lake build\nstdout={}",
        String::from_utf8_lossy(&out.stdout)
    );
}

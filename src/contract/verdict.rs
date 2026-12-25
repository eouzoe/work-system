//! Runtime verdict mirror of Lean `WorkKernel.IntentContract.verdict` (T2/T4).
//!
//! Accept iff the contract passes `check` and every required command
//! acceptance has exactly one good evidence entry, and every entry is
//! good and belongs to a required command. Evidence JSON schema is
//! pinned as `intent-contract/evidence-v0` (see
//! `vectors/evidence-example.json`); the output hash is real SHA-256
//! of the captured stdout, recomputed here (the Lean model digest is
//! an abstract placeholder, host TCB). Required means all executable
//! command acceptances in the contract (mirrors Lean).
//!
//! Threat model: verdict proves evidence is internally consistent
//! with the contract. It does NOT prove the command really ran --
//! a self-consistent fabricated bundle is accepted. Honest runner
//! execution is a host TCB assumption (see Lean T2 header).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::contract::{AcKind, Id, RawContract, check};

pub const EVIDENCE_SCHEMA: &str = "intent-contract/evidence-v0";

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceEntry {
    pub aid: Id,
    pub run: String,
    pub exit_code: i64,
    pub stdout: String,
    pub stdout_sha256: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceBundle {
    pub schema: String,
    pub entries: Vec<EvidenceEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rejection {
    pub code: String,
    pub aid: Option<Id>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum VerdictOutcome {
    Accept,
    Reject { reasons: Vec<Rejection> },
}

impl VerdictOutcome {
    pub fn is_accept(&self) -> bool {
        matches!(self, VerdictOutcome::Accept)
    }
}

fn rejection(code: &str, aid: Option<Id>, detail: impl Into<String>) -> Rejection {
    Rejection {
        code: code.to_string(),
        aid,
        detail: detail.into(),
    }
}

/// Required command acceptance ids, in contract order (mirrors Lean
/// `requiredCommands`: command acceptances filtered by `executable`,
/// i.e. whitespace-only runs are not required -- and also make
/// `check` fail when referenced, see lib.rs).
pub fn required_commands(c: &RawContract) -> Vec<Id> {
    c.accs
        .iter()
        .filter(|a| crate::contract::executable(&a.kind))
        .map(|a| a.aid)
        .collect()
}

fn expected_run(c: &RawContract, aid: Id) -> Option<&str> {
    c.accs.iter().find_map(|a| match &a.kind {
        AcKind::Command { run } if a.aid == aid => Some(run.as_str()),
        _ => None,
    })
}

/// Verdict mirroring Lean `verdict`: accept only with a valid contract
/// and exactly one good, hash-bound evidence entry per required
/// command acceptance; every other shape rejects with reasons.
pub fn verdict(c: &RawContract, ev: &EvidenceBundle) -> VerdictOutcome {
    let mut reasons: Vec<Rejection> = Vec::new();
    if ev.schema != EVIDENCE_SCHEMA {
        reasons.push(rejection(
            "EVIDENCE_SCHEMA_MISMATCH",
            None,
            format!("schema {} != {EVIDENCE_SCHEMA}", ev.schema),
        ));
    }
    if !check(c) {
        reasons.push(rejection("CONTRACT_INVALID", None, "contract fails check"));
    }
    let required = required_commands(c);
    if required.is_empty() {
        reasons.push(rejection(
            "NO_REQUIRED_COMMAND",
            None,
            "contract has no command acceptance (manual-only cannot pass)",
        ));
    }
    for e in &ev.entries {
        if !required.contains(&e.aid) {
            reasons.push(rejection(
                "EVIDENCE_UNKNOWN_AID",
                Some(e.aid),
                "evidence entry aid is not a required command acceptance",
            ));
        }
    }
    for &aid in &required {
        let matches: Vec<&EvidenceEntry> = ev.entries.iter().filter(|e| e.aid == aid).collect();
        if matches.is_empty() {
            reasons.push(rejection(
                "EVIDENCE_MISSING",
                Some(aid),
                "no evidence entry for required command acceptance",
            ));
            continue;
        }
        if matches.len() > 1 {
            reasons.push(rejection(
                "EVIDENCE_DUPLICATE",
                Some(aid),
                format!("{} evidence entries for required acceptance", matches.len()),
            ));
        }
        let Some(expected) = expected_run(c, aid) else {
            reasons.push(rejection(
                "EVIDENCE_RUN_MISMATCH",
                Some(aid),
                "required aid has no command acceptance in contract",
            ));
            continue;
        };
        for e in &matches {
            if e.run != expected {
                reasons.push(rejection(
                    "EVIDENCE_RUN_MISMATCH",
                    Some(aid),
                    format!("evidence run {:?} != contract run {:?}", e.run, expected),
                ));
            }
            if e.exit_code != 0 {
                reasons.push(rejection(
                    "EVIDENCE_BAD_EXIT",
                    Some(aid),
                    format!("exit_code {}", e.exit_code),
                ));
            }
            // Schema mandates lowercase hex; compare exactly (mirrors Lean ==).
            if sha256_hex(e.stdout.as_bytes()) != e.stdout_sha256 {
                reasons.push(rejection(
                    "EVIDENCE_HASH_MISMATCH",
                    Some(aid),
                    "stdout_sha256 does not match recomputed sha256(stdout)",
                ));
            }
        }
    }
    if reasons.is_empty() {
        VerdictOutcome::Accept
    } else {
        VerdictOutcome::Reject { reasons }
    }
}

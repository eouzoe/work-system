//! Adapter trait seams (162 boundary phase 1, report 180 section 3).
//!
//! Traits are defined here and implemented by delegating to the current
//! functions; no call-site moves yet. Ship/snapshot file relocations and
//! call-site injection follow after the 161 reliability fixes land
//! (serial constraint in report 180 section 7).

pub mod git;
pub mod scan;

// Verus trial proof for the admission decide core (order 139
// continue-fixes).
//
// Standalone mirror, not an import of the production crate:
// Verus checks this file directly in CI
// (`verus verus/decide_proof.rs`), following the same pattern
// as verus/router_proof.rs and verus/ratchet_proof.rs. The
// production decide_stage in src/orderdef.rs validates named
// conditions, deliverable/change coverage, doc-count measures,
// manual whys, and run bounds; this mirror abstracts that to
// the boolean conjunction core plus the execution-kind code
// table. The abstraction limit is the honest bound of the
// trial: full set/string logic is covered by the Rust unit
// tests and the historical intent replay, not by this file.

use vstd::prelude::*;

verus! {

fn main() {}

// Kind codes: 0 Example, 1 Property, 2 Invariant, 3 Trace,
// 4 Measure, 5 Absence, 6 Manual. Execution kinds are 0..=4;
// absence and manual never count as execution evidence
// (mirrors is_execution in src/orderdef.rs).
fn is_execution_code(code: u8) -> bool
    ensures result == (code == 0 || code == 1 || code == 2 || code == 3 || code == 4),
{
    code <= 4
}

fn decide_admit(has_execution: bool, has_doc_count: bool, refs_ok: bool) -> bool
    ensures
        result == true ==> has_execution && !has_doc_count && refs_ok,
        result == false ==> !has_execution || has_doc_count || !refs_ok,
{
    has_execution && !has_doc_count && refs_ok
}

proof fn decide_examples()
    ensures
        is_execution_code(0) == true,
        is_execution_code(4) == true,
        is_execution_code(5) == false,
        is_execution_code(6) == false,
        decide_admit(true, false, true) == true,
        decide_admit(false, false, true) == false,
        decide_admit(true, true, true) == false,
        decide_admit(true, false, false) == false,
{
}

} // verus!

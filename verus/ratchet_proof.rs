// Verus trial proof for the quality ratchet core (order 139).
//
// Standalone mirror, not an import of the production crate:
// Verus checks this file directly in CI
// (`verus verus/ratchet_proof.rs`), following the same pattern
// as verus/router_proof.rs. The production ratchet in
// src/orderdef.rs compares passed/proof *sets* by inclusion and
// metrics by registered direction; this mirror abstracts the
// sets as counts, which is exactly the honest limit of the
// trial: the arithmetic core (no lost passes, no metric moving
// in its worse direction) is proved for all inputs, the set
// transport is covered by the Rust unit tests.

use vstd::prelude::*;

verus! {

fn main() {}

fn ratchet_decide(
    old_passed: u64,
    new_passed: u64,
    old_metric: i64,
    new_metric: i64,
    lower_better: bool,
) -> bool
    ensures
        result == true ==> new_passed >= old_passed,
        result == true && lower_better ==> new_metric <= old_metric,
        result == true && !lower_better ==> new_metric >= old_metric,
        result == false ==> new_passed < old_passed
            || (lower_better && new_metric > old_metric)
            || (!lower_better && new_metric < old_metric),
{
    if new_passed < old_passed {
        false
    } else if lower_better {
        new_metric <= old_metric
    } else {
        new_metric >= old_metric
    }
}

proof fn ratchet_example()
    ensures
        ratchet_decide(3, 4, 100, 90, true) == true,
        ratchet_decide(3, 4, 100, 120, true) == false,
        ratchet_decide(3, 2, 100, 90, true) == false,
        ratchet_decide(3, 3, 40, 40, false) == true,
{
}

} // verus!

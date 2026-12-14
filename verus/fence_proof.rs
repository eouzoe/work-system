
use vstd::prelude::*;

verus! {

fn main() {}

fn purify_decide(
    touched: u8,
    allowed: u8,
    baseline_present: bool,
    touches_nonempty: bool,
) -> (refused: bool)
    ensures
        refused == (baseline_present && touches_nonempty && (touched & !allowed) != 0),
{
    if !baseline_present || !touches_nonempty {
        false
    } else {
        touched & !allowed != 0
    }
}

fn fence_examples()
{
    assert!(purify_decide(0b0000_1111, 0b0000_0000, false, true) == false);
    assert!(purify_decide(0b0000_1111, 0b0000_0000, true, false) == false);
}

}

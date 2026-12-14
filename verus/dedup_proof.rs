
use vstd::prelude::*;

verus! {

fn main() {}

fn dedup_decide(
    present: bool,
    cached: u8,
    fresh: u8,
) -> (out: (u8, bool, bool))
    requires
        cached <= 11,
        fresh <= 11,
    ensures
        present ==> out == (cached, false, false),
        !present && fresh == 0 ==> out == (0, true, true),
        !present && fresh != 0 ==> out == (fresh, false, true),
        out.0 <= 11,
{
    if present {
        (cached, false, false)
    } else if fresh == 0 {
        (0, true, true)
    } else {
        (fresh, false, true)
    }
}

fn dedup_examples()
{
    assert!(dedup_decide(true, 0, 0) == (0, false, false));
    assert!(dedup_decide(true, 0, 7) == (0, false, false));
    assert!(dedup_decide(true, 7, 0) == (7, false, false));
    assert!(dedup_decide(false, 0, 0) == (0, true, true));
    assert!(dedup_decide(false, 0, 1) == (1, false, true));
    assert!(dedup_decide(false, 0, 9) == (9, false, true));
    assert!(dedup_decide(false, 0, 11) == (11, false, true));
}

}

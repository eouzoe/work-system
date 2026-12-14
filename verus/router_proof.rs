
use vstd::prelude::*;

verus! {

fn main() {}

fn route(legal: bool, cred: bool, cls: u8, rev: bool, comp_known: bool, occurred: bool, clarity: u8) -> (result: u8)
    requires
        cls <= 2,
        clarity <= 2,
    ensures
        (!legal || !cred) ==> result == 0,
        (legal && cred && (cls == 2 || !rev || clarity == 2)) ==> result == 1,
        (legal && cred && cls != 2 && rev && clarity != 2 && !comp_known) ==> result == 1,
        (legal && cred && cls != 2 && rev && clarity != 2 && comp_known && occurred) ==> result == 2,
        (legal && cred && cls != 2 && rev && clarity != 2 && comp_known && !occurred && clarity == 0) ==> result == 3,
        (legal && cred && cls != 2 && rev && clarity != 2 && comp_known && !occurred && clarity == 1) ==> result == 4,
        result <= 4,
{
    if !legal || !cred {
        0
    } else if cls == 2 || !rev || clarity == 2 {
        1
    } else if !comp_known {
        1
    } else if occurred {
        2
    } else if clarity == 0 {
        3
    } else {
        4
    }
}

fn route_examples()
{
    assert!(route(false, true, 2, false, false, true, 2) == 0);
    assert!(route(true, false, 0, true, true, false, 0) == 0);
    assert!(route(true, true, 2, true, true, false, 1) == 1);
    assert!(route(true, true, 0, false, true, false, 1) == 1);
    assert!(route(true, true, 0, true, false, true, 1) == 1);
    assert!(route(true, true, 1, true, true, true, 0) == 2);
    assert!(route(true, true, 1, true, true, false, 0) == 3);
    assert!(route(true, true, 1, true, true, false, 1) == 4);
}

}

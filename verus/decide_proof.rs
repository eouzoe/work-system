
use vstd::prelude::*;

verus! {

fn main() {}

fn is_execution_code(code: u8) -> (result: bool)
    ensures result == (code == 0 || code == 1 || code == 2 || code == 3 || code == 4),
{
    code <= 4
}

fn decide_admit(has_execution: bool, has_doc_count: bool, refs_ok: bool) -> (result: bool)
    ensures
        result == true ==> has_execution && !has_doc_count && refs_ok,
        result == false ==> !has_execution || has_doc_count || !refs_ok,
{
    has_execution && !has_doc_count && refs_ok
}

fn decide_examples()
{
    assert!(is_execution_code(0) == true);
    assert!(is_execution_code(4) == true);
    assert!(is_execution_code(5) == false);
    assert!(is_execution_code(6) == false);
    assert!(decide_admit(true, false, true) == true);
    assert!(decide_admit(false, false, true) == false);
    assert!(decide_admit(true, true, true) == false);
    assert!(decide_admit(true, false, false) == false);
}

}

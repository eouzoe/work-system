use vstd::prelude::*;

verus! {

fn main() {}

fn is_legal(cmd: u8, state: u8) -> (result: bool)
    ensures
        (cmd == 0 && result) ==> (state == 1),
        (cmd == 0 && (state == 1)) ==> result,
        (cmd == 1 && result) ==> (state == 2),
        (cmd == 1 && (state == 2)) ==> result,
        (cmd == 2 && result) ==> (state == 3),
        (cmd == 2 && (state == 3)) ==> result,
        (cmd == 3 && result) ==> (state == 3),
        (cmd == 3 && (state == 3)) ==> result,
        (cmd == 4 && result) ==> (state == 4),
        (cmd == 4 && (state == 4)) ==> result,
        (cmd == 5 && result) ==> (state == 5),
        (cmd == 5 && (state == 5)) ==> result,
        (cmd == 6 && result) ==> (state == 6),
        (cmd == 6 && (state == 6)) ==> result,
        (cmd == 7 && result) ==> (state == 4),
        (cmd == 7 && (state == 4)) ==> result,
        (cmd == 8 && result) ==> (state == 5),
        (cmd == 8 && (state == 5)) ==> result,
        (cmd == 9 && result) ==> (state == 8),
        (cmd == 9 && (state == 8)) ==> result,
        (cmd == 10 && result) ==> (state == 3 || state == 2),
        (cmd == 10 && (state == 3 || state == 2)) ==> result,
        (cmd == 11 && result) ==> (state == 2 || state == 3),
        (cmd == 11 && (state == 2 || state == 3)) ==> result,
        (cmd == 12 && result) ==> (state == 0 || state == 1),
        (cmd == 12 && (state == 0 || state == 1)) ==> result,
        (cmd > 12) ==> !result,
{
    match cmd {
        0 => state == 1,
        1 => state == 2,
        2 => state == 3,
        3 => state == 3,
        4 => state == 4,
        5 => state == 5,
        6 => state == 6,
        7 => state == 4,
        8 => state == 5,
        9 => state == 8,
        10 => state == 3 || state == 2,
        11 => state == 2 || state == 3,
        12 => state == 0 || state == 1,
        _ => false,
    }
}

fn fold_examples()
{
    assert!(!is_legal(0, 0));
    assert!(is_legal(0, 1));
    assert!(!is_legal(0, 2));
    assert!(!is_legal(0, 3));
    assert!(!is_legal(0, 4));
    assert!(!is_legal(0, 5));
    assert!(!is_legal(0, 6));
    assert!(!is_legal(0, 7));
    assert!(!is_legal(0, 8));
    assert!(!is_legal(1, 0));
    assert!(!is_legal(1, 1));
    assert!(is_legal(1, 2));
    assert!(!is_legal(1, 3));
    assert!(!is_legal(1, 4));
    assert!(!is_legal(1, 5));
    assert!(!is_legal(1, 6));
    assert!(!is_legal(1, 7));
    assert!(!is_legal(1, 8));
    assert!(!is_legal(2, 0));
    assert!(!is_legal(2, 1));
    assert!(!is_legal(2, 2));
    assert!(is_legal(2, 3));
    assert!(!is_legal(2, 4));
    assert!(!is_legal(2, 5));
    assert!(!is_legal(2, 6));
    assert!(!is_legal(2, 7));
    assert!(!is_legal(2, 8));
    assert!(!is_legal(3, 0));
    assert!(!is_legal(3, 1));
    assert!(!is_legal(3, 2));
    assert!(is_legal(3, 3));
    assert!(!is_legal(3, 4));
    assert!(!is_legal(3, 5));
    assert!(!is_legal(3, 6));
    assert!(!is_legal(3, 7));
    assert!(!is_legal(3, 8));
    assert!(!is_legal(4, 0));
    assert!(!is_legal(4, 1));
    assert!(!is_legal(4, 2));
    assert!(!is_legal(4, 3));
    assert!(is_legal(4, 4));
    assert!(!is_legal(4, 5));
    assert!(!is_legal(4, 6));
    assert!(!is_legal(4, 7));
    assert!(!is_legal(4, 8));
    assert!(!is_legal(5, 0));
    assert!(!is_legal(5, 1));
    assert!(!is_legal(5, 2));
    assert!(!is_legal(5, 3));
    assert!(!is_legal(5, 4));
    assert!(is_legal(5, 5));
    assert!(!is_legal(5, 6));
    assert!(!is_legal(5, 7));
    assert!(!is_legal(5, 8));
    assert!(!is_legal(6, 0));
    assert!(!is_legal(6, 1));
    assert!(!is_legal(6, 2));
    assert!(!is_legal(6, 3));
    assert!(!is_legal(6, 4));
    assert!(!is_legal(6, 5));
    assert!(is_legal(6, 6));
    assert!(!is_legal(6, 7));
    assert!(!is_legal(6, 8));
    assert!(!is_legal(7, 0));
    assert!(!is_legal(7, 1));
    assert!(!is_legal(7, 2));
    assert!(!is_legal(7, 3));
    assert!(is_legal(7, 4));
    assert!(!is_legal(7, 5));
    assert!(!is_legal(7, 6));
    assert!(!is_legal(7, 7));
    assert!(!is_legal(7, 8));
    assert!(!is_legal(8, 0));
    assert!(!is_legal(8, 1));
    assert!(!is_legal(8, 2));
    assert!(!is_legal(8, 3));
    assert!(!is_legal(8, 4));
    assert!(is_legal(8, 5));
    assert!(!is_legal(8, 6));
    assert!(!is_legal(8, 7));
    assert!(!is_legal(8, 8));
    assert!(!is_legal(9, 0));
    assert!(!is_legal(9, 1));
    assert!(!is_legal(9, 2));
    assert!(!is_legal(9, 3));
    assert!(!is_legal(9, 4));
    assert!(!is_legal(9, 5));
    assert!(!is_legal(9, 6));
    assert!(!is_legal(9, 7));
    assert!(is_legal(9, 8));
    assert!(!is_legal(10, 0));
    assert!(!is_legal(10, 1));
    assert!(is_legal(10, 2));
    assert!(is_legal(10, 3));
    assert!(!is_legal(10, 4));
    assert!(!is_legal(10, 5));
    assert!(!is_legal(10, 6));
    assert!(!is_legal(10, 7));
    assert!(!is_legal(10, 8));
    assert!(!is_legal(11, 0));
    assert!(!is_legal(11, 1));
    assert!(is_legal(11, 2));
    assert!(is_legal(11, 3));
    assert!(!is_legal(11, 4));
    assert!(!is_legal(11, 5));
    assert!(!is_legal(11, 6));
    assert!(!is_legal(11, 7));
    assert!(!is_legal(11, 8));
    assert!(is_legal(12, 0));
    assert!(is_legal(12, 1));
    assert!(!is_legal(12, 2));
    assert!(!is_legal(12, 3));
    assert!(!is_legal(12, 4));
    assert!(!is_legal(12, 5));
    assert!(!is_legal(12, 6));
    assert!(!is_legal(12, 7));
    assert!(!is_legal(12, 8));
}

}

// Verus trial proofs for the prove segment (order 133).
//
// These are standalone mirrors, not imports of the production crate:
// Verus checks this file directly in CI (`verus verus/router_proof.rs`).
// The mirrored predicates are the router precedence rules from
// src/router.rs (also Kani-proved in-crate) and the dispatch legality
// table from formal/dispatch.qnt. If either source changes, this
// mirror must change with it — that coupling is the honest limit of
// the trial; linking Verus to the crate itself is future work.

use vstd::prelude::*;

verus! {

fn main() {}

// Route codes: 0 Reject, 1 HoldAsk, 2 Undo, 3 ProceedAssumed, 4 Proceed.
// Clarity codes: 0 Autonomous, 1 Clear, 2 ExplicitOpen.
// EffectClass codes: 0 A, 1 B, 2 C.
fn route(legal: bool, cred: bool, cls: u8, rev: bool, comp_known: bool, occurred: bool, clarity: u8) -> u8
    ensures
        (!legal || !cred) ==> result == 0,
        (legal && cred && (cls == 2 || !rev || clarity == 2)) ==> result == 1,
        (legal && cred && cls != 2 && rev && clarity != 2 && !comp_known) ==> result == 1,
        (legal && cred && cls != 2 && rev && clarity != 2 && comp_known && occurred) ==> result == 2,
        (legal && cred && cls != 2 && rev && clarity != 2 && comp_known && !occurred && clarity == 0) ==> result == 3,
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

// State codes: blocked 0, ready 1, offered 2, taken 3, handed_in 4,
// merging 5, done 6, archived 7, escalated 8.
// Command codes follow formal/dispatch.qnt TRANSITIONS order.
fn is_legal(cmd: u8, state: u8) -> bool
    ensures
        (cmd == 0 && result) ==> state == 1,
        (cmd == 1 && result) ==> state == 2,
        (cmd == 2 && result) ==> state == 3,
        (cmd == 3 && result) ==> state == 3,
        (cmd == 4 && result) ==> state == 4,
        (cmd == 5 && result) ==> state == 5,
        (cmd == 6 && result) ==> state == 6,
        (cmd == 7 && result) ==> state == 4,
        (cmd == 8 && result) ==> state == 5,
        (cmd == 9 && result) ==> state == 8,
        (cmd == 10 && result) ==> state == 3,
        (cmd == 11 && result) ==> state == 2 || state == 3,
        (cmd == 12 && result) ==> state == 0 || state == 1,
        (result) ==> cmd <= 12,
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
        10 => state == 3,
        11 => state == 2 || state == 3,
        12 => state == 0 || state == 1,
        _ => false,
    }
}

} // verus!

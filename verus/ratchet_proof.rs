
use vstd::prelude::*;

verus! {

fn main() {}

fn ratchet_decide(
    old_passed: u64,
    new_passed: u64,
    old_metric: i64,
    new_metric: i64,
    lower_better: bool,
) -> (result: bool)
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

spec fn subset_of(old: Set<nat>, new: Set<nat>) -> bool {
    forall|id: nat| #[trigger] old.contains(id) ==> new.contains(id)
}

proof fn subset_refl(s: Set<nat>)
    ensures subset_of(s, s),
{
}

proof fn subset_contains(old: Set<nat>, new: Set<nat>, id: nat)
    requires
        subset_of(old, new),
        old.contains(id),
    ensures
        new.contains(id),
{
}

proof fn subset_violation_exists(old: Set<nat>, new: Set<nat>)
    requires !subset_of(old, new),
    ensures exists|id: nat| old.contains(id) && !new.contains(id),
{
}

proof fn subset_examples()
    ensures
        subset_of(Set::empty(), Set::empty()),
        subset_of(Set::empty(), Set::empty().insert(1)),
{
    assert(forall|id: nat| #[trigger] Set::<nat>::empty().contains(id) ==> Set::<nat>::empty().contains(id));
}

spec fn metrics_ok(
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
) -> bool {
    forall|m: nat| #[trigger] old_m.contains_key(m) ==>
        dirs.contains_key(m)
        && new_m.contains_key(m)
        && (dirs[m] ==> new_m[m] <= old_m[m])
        && (!dirs[m] ==> new_m[m] >= old_m[m])
}

spec fn ratchet_ok(
    old_passed: Set<nat>,
    new_passed: Set<nat>,
    old_proofs: Set<nat>,
    new_proofs: Set<nat>,
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
) -> bool {
    subset_of(old_passed, new_passed)
        && subset_of(old_proofs, new_proofs)
        && metrics_ok(old_m, new_m, dirs)
}

proof fn ratchet_ok_parts(
    old_passed: Set<nat>,
    new_passed: Set<nat>,
    old_proofs: Set<nat>,
    new_proofs: Set<nat>,
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
)
    requires ratchet_ok(old_passed, new_passed, old_proofs, new_proofs, old_m, new_m, dirs),
    ensures
        subset_of(old_passed, new_passed),
        subset_of(old_proofs, new_proofs),
        metrics_ok(old_m, new_m, dirs),
{
}

proof fn metrics_dir_ok(
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
    m: nat,
)
    requires
        metrics_ok(old_m, new_m, dirs),
        old_m.contains_key(m),
    ensures
        dirs.contains_key(m),
        new_m.contains_key(m),
        dirs[m] ==> new_m[m] <= old_m[m],
        !dirs[m] ==> new_m[m] >= old_m[m],
{
}

proof fn metrics_violation_exists(
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
)
    requires !metrics_ok(old_m, new_m, dirs),
    ensures exists|m: nat| #[trigger] old_m.contains_key(m) && !(dirs.contains_key(m) && new_m.contains_key(m) && (dirs[m] ==> new_m[m] <= old_m[m]) && (!dirs[m] ==> new_m[m] >= old_m[m])),
{
}

proof fn metrics_violation_classified(
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
    m: nat,
)
    requires old_m.contains_key(m) && !(dirs.contains_key(m) && new_m.contains_key(m) && (dirs[m] ==> new_m[m] <= old_m[m]) && (!dirs[m] ==> new_m[m] >= old_m[m])),
    ensures !dirs.contains_key(m) || !new_m.contains_key(m)
        || (dirs.contains_key(m) && dirs[m] && new_m.contains_key(m) && new_m[m] > old_m[m])
        || (dirs.contains_key(m) && !dirs[m] && new_m.contains_key(m) && new_m[m] < old_m[m]),
{
}

proof fn ratchet_violation_exists(
    old_passed: Set<nat>,
    new_passed: Set<nat>,
    old_proofs: Set<nat>,
    new_proofs: Set<nat>,
    old_m: Map<nat, i64>,
    new_m: Map<nat, i64>,
    dirs: Map<nat, bool>,
)
    requires !ratchet_ok(old_passed, new_passed, old_proofs, new_proofs, old_m, new_m, dirs),
    ensures
        (exists|id: nat| #[trigger] old_passed.contains(id) && !new_passed.contains(id))
        || (exists|id: nat| #[trigger] old_proofs.contains(id) && !new_proofs.contains(id))
        || (exists|m: nat| #[trigger] old_m.contains_key(m) && !(dirs.contains_key(m) && new_m.contains_key(m) && (dirs[m] ==> new_m[m] <= old_m[m]) && (!dirs[m] ==> new_m[m] >= old_m[m]))),
{
}

proof fn ratchet_ok_empty()
    ensures ratchet_ok(Set::empty(), Set::empty(), Set::empty(), Set::empty(), Map::empty(), Map::empty(), Map::empty()),
{
}

fn ratchet_example()
{
    assert!(ratchet_decide(3, 4, 100, 90, true) == true);
    assert!(ratchet_decide(3, 4, 100, 120, true) == false);
    assert!(ratchet_decide(3, 2, 100, 90, true) == false);
    assert!(ratchet_decide(3, 3, 40, 40, false) == true);
}

}

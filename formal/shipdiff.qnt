module shipdiff {
  // Touched set is exactly the indices whose entry differs between the
  // baseline manifest and the current manifest; applying the touched
  // set to the baseline reproduces the current manifest. The value 9
  // is the absent marker: a path present in neither manifest is not
  // touched, a path present on one side only is touched (added or
  // deleted), and a path whose hash changed is touched. The same
  // three-path universe carries the blob garbage-collection algebra:
  // of the blobs on disk, exactly the unreferenced ones are removed.
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - This spec is the set algebra of `snapshot::touched`
  //   (src/snapshot.rs) and the apply step of `materialize_commit`
  //   (src/ship.rs): touched indices are fed to `git add -A`, so a
  //   deleted path (absent in current) is staged as a deletion and
  //   an added or changed path takes the current entry.
  // - After `scan`, every manifest entry hash is `Some`, so absent
  //   here means only "path not in the manifest", never "hash
  //   missing". The production three-way comparison (added, hash
  //   changed, deleted via an `Option` lookup) is isomorphic to this
  //   three-value (0, 1, absent) comparison.
  // - `commitEqualsCurrent` is mapping equality after absent paths
  //   are dropped: at absent indices commit and current are both
  //   absent, elsewhere they hold the same value. In list form that
  //   is exactly `commit == cur` with the sentinel carried through.
  // - The GC half models `collect_garbage` (src/snapshot.rs) as a
  //   keep-set decision over the two-hash universe {0, 1}: blobs in
  //   `keep` survive, every other blob on disk is removed. The
  //   directory walk and file deletion themselves are IO, below.
  // - Out of scope (manual, Rust tests): the scan walk (gitignore
  //   semantics, symlink handling, mtime/size reuse, blob writes)
  //   and the `touched_vs_head` path used when there is no baseline.
  //   Neither filesystem walk nor timestamps exist in this spec, so
  //   no theorem here claims anything about them.

  pure def allTriples: Set[List[int]] = Set(
    [0, 0, 0], [0, 0, 1], [0, 0, 9],
    [0, 1, 0], [0, 1, 1], [0, 1, 9],
    [0, 9, 0], [0, 9, 1], [0, 9, 9],
    [1, 0, 0], [1, 0, 1], [1, 0, 9],
    [1, 1, 0], [1, 1, 1], [1, 1, 9],
    [1, 9, 0], [1, 9, 1], [1, 9, 9],
    [9, 0, 0], [9, 0, 1], [9, 0, 9],
    [9, 1, 0], [9, 1, 1], [9, 1, 9],
    [9, 9, 0], [9, 9, 1], [9, 9, 9],
  )

  pure def allHashSubsets: Set[Set[int]] =
    Set(Set(), Set(0), Set(1), Set(0, 1))

  pure def diffIdx(base: List[int], cur: List[int]): Set[int] =
    Set(0, 1, 2).filter(i => base[i] != cur[i])

  pure def applyTouched(base: List[int], cur: List[int], t: Set[int]): List[int] =
    [
      if (t.contains(0)) cur[0] else base[0],
      if (t.contains(1)) cur[1] else base[1],
      if (t.contains(2)) cur[2] else base[2],
    ]

  pure def gcKeptOf(blobs: Set[int], keep: Set[int]): Set[int] =
    blobs.filter(b => keep.contains(b))

  pure def gcRemovedOf(blobs: Set[int], keep: Set[int]): Set[int] =
    blobs.filter(b => not(keep.contains(b)))

  var base: List[int]
  var cur: List[int]
  var touched: Set[int]
  var commit: List[int]
  var blobs: Set[int]
  var keep: Set[int]
  var gcKept: Set[int]
  var gcRemoved: Set[int]
  var picked: bool
  var done: bool

  action init = all {
    base' = [9, 9, 9],
    cur' = [9, 9, 9],
    touched' = Set(),
    commit' = [9, 9, 9],
    blobs' = Set(),
    keep' = Set(),
    gcKept' = Set(),
    gcRemoved' = Set(),
    picked' = false,
    done' = false,
  }

  action PickStep = {
    nondet b = oneOf(allTriples)
    nondet c = oneOf(allTriples)
    nondet bl = oneOf(allHashSubsets)
    nondet kp = oneOf(allHashSubsets)
    all {
      not(picked),
      base' = b,
      cur' = c,
      touched' = Set(),
      commit' = [9, 9, 9],
      blobs' = bl,
      keep' = kp,
      gcKept' = Set(),
      gcRemoved' = Set(),
      picked' = true,
      done' = false,
    }
  }

  action ComputeStep = all {
    picked and not(done),
    touched' = diffIdx(base, cur),
    commit' = applyTouched(base, cur, diffIdx(base, cur)),
    gcKept' = gcKeptOf(blobs, keep),
    gcRemoved' = gcRemovedOf(blobs, keep),
    done' = true,
    base' = base,
    cur' = cur,
    blobs' = blobs,
    keep' = keep,
    picked' = picked,
  }

  action StutterStep = all {
    done,
    base' = base,
    cur' = cur,
    touched' = touched,
    commit' = commit,
    blobs' = blobs,
    keep' = keep,
    gcKept' = gcKept,
    gcRemoved' = gcRemoved,
    picked' = picked,
    done' = done,
  }

  action step = any {
    PickStep,
    ComputeStep,
    StutterStep,
  }

  invariant touchedExactlyDiff =
    (done implies touched == diffIdx(base, cur))

  invariant commitEqualsCurrent =
    (done implies Set(0, 1, 2).forall(i =>
      (cur[i] == 9 implies commit[i] == 9) and
      (cur[i] != 9 implies commit[i] == cur[i])))

  invariant touchedCharacterization =
    (done implies Set(0, 1, 2).forall(i =>
      touched.contains(i) == (base[i] != cur[i])))

  invariant gcKeepsReferenced =
    (done implies gcKept == gcKeptOf(blobs, keep))

  invariant gcRemovesExactlyUnreferenced =
    (done implies gcRemoved == gcRemovedOf(blobs, keep))

  invariant gcKeepsOnlyReferenced =
    (done implies gcKept.forall(b => keep.contains(b) and blobs.contains(b)))

  invariant gcRemovedOnlyUnreferenced =
    (done implies gcRemoved.forall(b => not(keep.contains(b)) and blobs.contains(b)))

  run emptyTouchedTest = {
    init
      .then(all {
        base' = [0, 1, 9],
        cur' = [0, 1, 9],
        touched' = diffIdx([0, 1, 9], [0, 1, 9]),
        commit' = applyTouched([0, 1, 9], [0, 1, 9], diffIdx([0, 1, 9], [0, 1, 9])),
        blobs' = Set(0),
        keep' = Set(0),
        gcKept' = gcKeptOf(Set(0), Set(0)),
        gcRemoved' = gcRemovedOf(Set(0), Set(0)),
        picked' = true,
        done' = true,
      })
      .then(all {
        assert(
          touched == Set() and commit == cur and
          gcKept == Set(0) and gcRemoved == Set()
        ),
        base' = base,
        cur' = cur,
        touched' = touched,
        commit' = commit,
        blobs' = blobs,
        keep' = keep,
        gcKept' = gcKept,
        gcRemoved' = gcRemoved,
        picked' = picked,
        done' = done,
      })
  }

  run fullTouchedTest = {
    init
      .then(all {
        base' = [9, 0, 1],
        cur' = [0, 1, 9],
        touched' = diffIdx([9, 0, 1], [0, 1, 9]),
        commit' = applyTouched([9, 0, 1], [0, 1, 9], diffIdx([9, 0, 1], [0, 1, 9])),
        blobs' = Set(0, 1),
        keep' = Set(1),
        gcKept' = gcKeptOf(Set(0, 1), Set(1)),
        gcRemoved' = gcRemovedOf(Set(0, 1), Set(1)),
        picked' = true,
        done' = true,
      })
      .then(all {
        assert(
          touched == Set(0, 1, 2) and commit == cur and
          gcKept == Set(1) and gcRemoved == Set(0)
        ),
        base' = base,
        cur' = cur,
        touched' = touched,
        commit' = commit,
        blobs' = blobs,
        keep' = keep,
        gcKept' = gcKept,
        gcRemoved' = gcRemoved,
        picked' = picked,
        done' = done,
      })
  }
}

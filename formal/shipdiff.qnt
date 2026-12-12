module shipdiff {
  // Touched set is exactly the indices whose hash differs between the
  // baseline manifest and the current manifest; applying the touched
  // set to the baseline reproduces the current manifest.

  pure def allMasks: Set[List[int]] =
    Set([0, 0, 0], [0, 0, 1], [0, 1, 0], [0, 1, 1], [1, 0, 0], [1, 0, 1], [1, 1, 0], [1, 1, 1])

  pure def diffIdx(base: List[int], cur: List[int]): Set[int] =
    Set(0, 1, 2).filter(i => base[i] != cur[i])

  pure def applyTouched(base: List[int], cur: List[int], t: Set[int]): List[int] =
    [
      if (t.contains(0)) cur[0] else base[0],
      if (t.contains(1)) cur[1] else base[1],
      if (t.contains(2)) cur[2] else base[2],
    ]

  var base: List[int]
  var cur: List[int]
  var touched: Set[int]
  var commit: List[int]
  var picked: bool
  var done: bool

  action init = all {
    base' = [0, 0, 0],
    cur' = [0, 0, 0],
    touched' = Set(),
    commit' = [0, 0, 0],
    picked' = false,
    done' = false,
  }

  action PickStep = {
    nondet b = oneOf(allMasks)
    nondet c = oneOf(allMasks)
    all {
      not(picked),
      base' = b,
      cur' = c,
      touched' = Set(),
      commit' = [0, 0, 0],
      picked' = true,
      done' = false,
    }
  }

  action ComputeStep = all {
    picked and not(done),
    touched' = diffIdx(base, cur),
    commit' = applyTouched(base, cur, diffIdx(base, cur)),
    done' = true,
    base' = base,
    cur' = cur,
    picked' = picked,
  }

  action StutterStep = all {
    done,
    base' = base,
    cur' = cur,
    touched' = touched,
    commit' = commit,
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
    (done implies commit == cur)

  invariant touchedCharacterization =
    (done implies Set(0, 1, 2).forall(i =>
      touched.contains(i) == (base[i] != cur[i])))
}

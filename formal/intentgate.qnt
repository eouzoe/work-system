module intentgate {
  // Intent gate truth table (mirror of tools/work/intent.ts gate).
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - Rust intent::gate is a direct translation of gateOf below
  //   plus the problems() predicate list in src/intent.rs. The
  //   gate state is a pure function of two booleans: whether any
  //   problem exists, and whether any explicit ambiguity is open.
  // - blocked dominates defer: any problem blocks, regardless of
  //   open asks. defer requires no problems and at least one ask.
  // - ready requires no problems and no asks. Autonomous
  //   ambiguities with recorded assumptions never produce asks.

  pure def gateOf(hasIssues: bool, hasAsks: bool): str =
    if (hasIssues) "blocked" else if (hasAsks) "defer" else "ready"

  var hasIssues: bool
  var asksCount: int
  var gate: str
  var done: bool

  action init = all {
    hasIssues' = false,
    asksCount' = 0,
    gate' = "",
    done' = false,
  }

  action PickStep = {
    nondet combo = oneOf(Set(
      { issues: false, asks: 0 },
      { issues: false, asks: 1 },
      { issues: false, asks: 2 },
      { issues: true, asks: 0 },
      { issues: true, asks: 1 },
      { issues: true, asks: 2 },
    ))
    all {
      not(done),
      hasIssues' = combo.issues,
      asksCount' = combo.asks,
      gate' = gateOf(combo.issues, combo.asks > 0),
      done' = true,
    }
  }

  action StutterStep = all {
    done,
    hasIssues' = hasIssues,
    asksCount' = asksCount,
    gate' = gate,
    done' = done,
  }

  action step = any {
    PickStep,
    StutterStep,
  }

  invariant blockedIffIssues =
    done implies (gate == "blocked" == hasIssues)

  invariant deferIffNoIssuesAndAsks =
    done implies (gate == "defer" == (not(hasIssues) and asksCount > 0))

  invariant readyIffNeither =
    done implies (gate == "ready" == (not(hasIssues) and asksCount == 0))

  invariant exactlyOneState =
    done implies (gate == "blocked" or gate == "defer" or gate == "ready")

  invariant readyHasNoAsks =
    (done and gate == "ready") implies asksCount == 0

  invariant deferHasAsks =
    (done and gate == "defer") implies asksCount > 0
}

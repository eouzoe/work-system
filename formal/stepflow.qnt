module stepflow {
  // Effect-step lifecycle, implementation-complete specification.
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - The pure core is `next(state, goal) -> Step::Do(Effect) |
  //   Step::Finish(Event)`. This spec models the same machine as an
  //   append-only event history with an independent fold; the Rust
  //   `apply_fold` must produce exactly `foldState` below over the same
  //   history (checked by differential tests in the cmdlayer stage).
  // - `Proven<ChangeId>` exists only as a fold-derived token: during
  //   replay the fold mints it when it sees a ProofPassed event, never
  //   from wire input (the Rust type has no Deserialize). The HandIn
  //   action's guard below is that type-level requirement expressed as
  //   a state precondition.
  // - Effects are executed only by the interpreter loop shown in the
  //   Rust design: Do(RunProof) -> ProofOutcome event -> Do(Examine)
  //   -> Do(Commit) -> Finish(HandIn). Direct HandIn without a passing
  //   ProofPassed in history is unreachable by construction.

  type Ev = { t: str, order: str, stage: str }

  pure def ev(t: str): Ev = { t: t, order: "133", stage: "cmdlayer" }

  // Independent fold: replay the whole history. Latest proof outcome wins.
  pure def foldState(history: List[Ev]): str =
    history.foldl("ready", (st, e) =>
      if (e.t == "Offered" and st == "ready") "offered"
      else if (e.t == "Taken" and st == "offered") "taken"
      else if (e.t == "Rejected") "rejected"
      else if (e.t == "HandedIn" and st == "taken") "handed_in"
      else if (e.t == "Accepted" and st == "handed_in") "accepted"
      else if (e.t == "Archived" and st == "accepted") "archived"
      else st)

  pure def proofPassed(history: List[Ev]): bool =
    val lastProof = history.foldl("", (acc, e) =>
      if (e.t == "ProofPassed" or e.t == "ProofFailed") e.t else acc)
    lastProof == "ProofPassed"

  pure def hasEvent(history: List[Ev], t: str): bool =
    history.foldl(false, (acc, e) => acc or e.t == t)

  var history: List[Ev]
  var stageState: str
  var emitted: str
  var done: bool

  action init = all {
    history' = [],
    stageState' = "ready",
    emitted' = "",
    done' = false,
  }

  action OfferStep = all {
    not(done),
    stageState == "ready",
    history' = history.concat([ev("Offered")]),
    stageState' = "offered",
    emitted' = emitted,
    done' = done,
  }

  action TakeStep = all {
    not(done),
    stageState == "offered",
    history' = history.concat([ev("Taken")]),
    stageState' = "taken",
    emitted' = emitted,
    done' = done,
  }

  action RequestProofStep = all {
    not(done),
    stageState == "taken",
    emitted' = "Do(RunProof)",
    history' = history,
    stageState' = stageState,
    done' = done,
  }

  action ProofPassStep = all {
    not(done),
    emitted == "Do(RunProof)",
    history' = history.concat([ev("ProofPassed")]),
    emitted' = "Do(Commit)",
    stageState' = stageState,
    done' = done,
  }

  action ProofFailStep = all {
    not(done),
    emitted == "Do(RunProof)",
    history' = history.concat([ev("ProofFailed"), ev("Rejected")]),
    emitted' = "Reject",
    stageState' = "rejected",
    done' = true,
  }

  action CommitStep = all {
    not(done),
    emitted == "Do(Commit)",
    proofPassed(history),
    history' = history.concat([ev("Committed")]),
    emitted' = "Finish(HandIn)",
    stageState' = stageState,
    done' = done,
  }

  // The guard is the Proven requirement: latest proof outcome must be a
  // pass recorded in history. Without it this action is disabled.
  action HandInStep = all {
    not(done),
    emitted == "Finish(HandIn)",
    proofPassed(history),
    history' = history.concat([ev("HandedIn")]),
    stageState' = "handed_in",
    emitted' = "Done",
    done' = true,
  }

  action AcceptStep = all {
    not(done),
    stageState == "handed_in",
    foldState(history) == stageState,
    history' = history.concat([ev("Accepted")]),
    stageState' = "accepted",
    emitted' = emitted,
    done' = done,
  }

  action ArchiveStep = all {
    not(done),
    stageState == "accepted",
    foldState(history) == stageState,
    history' = history.concat([ev("Archived")]),
    stageState' = "archived",
    emitted' = "Done",
    done' = true,
  }

  action StutterStep = all {
    done,
    history' = history,
    stageState' = stageState,
    emitted' = emitted,
    done' = done,
  }

  action step = any {
    OfferStep,
    TakeStep,
    RequestProofStep,
    ProofPassStep,
    ProofFailStep,
    CommitStep,
    HandInStep,
    AcceptStep,
    ArchiveStep,
    StutterStep,
  }

  // History property, not a token restatement: handed_in is reachable
  // only with a ProofPassed recorded before the HandedIn event.
  invariant handedInImpliesProven =
    (stageState == "handed_in" or stageState == "accepted" or stageState == "archived" implies
      hasEvent(history, "ProofPassed"))

  invariant foldAgreesWithIncremental =
    foldState(history) == stageState

  invariant rejectedIsTerminal =
    (stageState == "rejected" implies done and hasEvent(history, "ProofFailed"))

  invariant handInEventOnlyAfterProof =
    (hasEvent(history, "HandedIn") implies proofPassed(history))
}

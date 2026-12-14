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
  // - Prove failure and prove timeout are non-terminal. In production
  //   a synchronous failure or timeout returns a refusal reason with
  //   no journal event and no state change: the segment stays taken
  //   and may be proven again. ProofFailed and ProofTimedOut above are
  //   outcome-log events for that return, not journal records (the
  //   production journal holds no ProofPassed event either; the token
  //   is minted in memory on completion and the hand-in fold guard is
  //   the production checkpoint). Neither event moves `foldState`.
  // - Spawn failure folds into ProofFailed; only a deadline kill is
  //   ProofTimedOut. The spec has no clock: timeout is an outcome
  //   label, and the 120s production prove deadline is not modelled.
  // - Retry bound: at most 2 proof requests per trace here, an
  //   observation bound only. Production retries are unbounded (a
  //   taken segment is offered Prove again); `latestOutcomeWins` is
  //   the retry semantics that must survive removing the bound.
  // - Rejected is a user decision from handed_in only (the dispatch
  //   table's RejectStage edge), modelled by the independent
  //   RejectStep. A proof failure never appends Rejected.
  // - Production obligations carried by this spec: the asynchronous
  //   completion path must not silently drop a failure at its purify,
  //   quality-record or commit returns; each must surface through the
  //   stats prove-failure observation or a refusal. A stale-envelope
  //   drop (board state/owner/attempt mismatch) is the one permitted
  //   silence, because a newer attempt supersedes the stale one.

  type Ev = { t: str, order: str, stage: str }

  pure def ev(t: str): Ev = { t: t, order: "133", stage: "cmdlayer" }

  // Independent fold: replay the whole history. Latest proof outcome
  // wins for the token; Rejected applies only from handed_in, exactly
  // the dispatch table's RejectStage edge. ProofFailed and
  // ProofTimedOut never move the fold (the segment stays taken).
  pure def foldState(history: List[Ev]): str =
    history.foldl("ready", (st, e) =>
      if (e.t == "Offered" and st == "ready") "offered"
      else if (e.t == "Taken" and st == "offered") "taken"
      else if (e.t == "Rejected" and st == "handed_in") "rejected"
      else if (e.t == "HandedIn" and st == "taken") "handed_in"
      else if (e.t == "Accepted" and st == "handed_in") "accepted"
      else if (e.t == "Archived" and st == "accepted") "archived"
      else st)

  pure def proofPassed(history: List[Ev]): bool =
    val lastProof = history.foldl("", (acc, e) =>
      if (e.t == "ProofPassed" or e.t == "ProofFailed" or e.t == "ProofTimedOut") e.t else acc)
    lastProof == "ProofPassed"

  pure def hasEvent(history: List[Ev], t: str): bool =
    history.foldl(false, (acc, e) => acc or e.t == t)

  var history: List[Ev]
  var stageState: str
  var emitted: str
  var done: bool
  var proofOutcome: str
  var retries: int

  action init = all {
    history' = [],
    stageState' = "ready",
    emitted' = "",
    done' = false,
    proofOutcome' = "",
    retries' = 0,
  }

  action OfferStep = all {
    not(done),
    stageState == "ready",
    history' = history.concat([ev("Offered")]),
    stageState' = "offered",
    emitted' = emitted,
    done' = done,
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  action TakeStep = all {
    not(done),
    stageState == "offered",
    history' = history.concat([ev("Taken")]),
    stageState' = "taken",
    emitted' = emitted,
    done' = done,
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  action RequestProofStep = all {
    not(done),
    stageState == "taken",
    retries < 2,
    emitted' = "Do(RunProof)",
    retries' = retries + 1,
    history' = history,
    stageState' = stageState,
    done' = done,
    proofOutcome' = proofOutcome,
  }

  action ProofPassStep = all {
    not(done),
    emitted == "Do(RunProof)",
    history' = history.concat([ev("ProofPassed")]),
    emitted' = "Do(Commit)",
    stageState' = stageState,
    done' = done,
    proofOutcome' = "pass",
    retries' = retries,
  }

  // Failure is not terminal: no Rejected event, the fold stays taken,
  // and the machine returns to the idle emission so the caller may
  // request proof again (bounded here by retries < 2).
  action ProofFailStep = all {
    not(done),
    emitted == "Do(RunProof)",
    history' = history.concat([ev("ProofFailed")]),
    emitted' = "",
    stageState' = stageState,
    done' = done,
    proofOutcome' = "fail",
    retries' = retries,
  }

  action ProofTimeoutStep = all {
    not(done),
    emitted == "Do(RunProof)",
    history' = history.concat([ev("ProofTimedOut")]),
    emitted' = "",
    stageState' = stageState,
    done' = done,
    proofOutcome' = "timeout",
    retries' = retries,
  }

  action CommitStep = all {
    not(done),
    emitted == "Do(Commit)",
    proofPassed(history),
    history' = history.concat([ev("Committed")]),
    emitted' = "Finish(HandIn)",
    stageState' = stageState,
    done' = done,
    proofOutcome' = proofOutcome,
    retries' = retries,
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
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  // Explicit user rejection, reachable only from handed_in (the
  // dispatch table's RejectStage edge). HandInStep already set done,
  // so this action is deliberately not guarded by not(done).
  action RejectStep = all {
    stageState == "handed_in",
    foldState(history) == stageState,
    history' = history.concat([ev("Rejected")]),
    stageState' = "rejected",
    emitted' = "Done",
    done' = true,
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  action AcceptStep = all {
    not(done),
    stageState == "handed_in",
    foldState(history) == stageState,
    history' = history.concat([ev("Accepted")]),
    stageState' = "accepted",
    emitted' = emitted,
    done' = done,
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  action ArchiveStep = all {
    not(done),
    stageState == "accepted",
    foldState(history) == stageState,
    history' = history.concat([ev("Archived")]),
    stageState' = "archived",
    emitted' = "Done",
    done' = true,
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  action StutterStep = all {
    done,
    history' = history,
    stageState' = stageState,
    emitted' = emitted,
    done' = done,
    proofOutcome' = proofOutcome,
    retries' = retries,
  }

  action step = any {
    OfferStep,
    TakeStep,
    RequestProofStep,
    ProofPassStep,
    ProofFailStep,
    ProofTimeoutStep,
    CommitStep,
    HandInStep,
    RejectStep,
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

  // Rejected is terminal and reachable only via RejectStep from
  // handed_in: a rejected state always carries both the HandedIn and
  // the Rejected events, and no proof outcome leads there.
  invariant rejectedOnlyFromHandedIn =
    (stageState == "rejected" implies
      done and hasEvent(history, "Rejected") and hasEvent(history, "HandedIn"))

  invariant failIsNonTerminal =
    ((proofOutcome == "fail" or proofOutcome == "timeout") implies
      stageState == "taken" and not(hasEvent(history, "Rejected")))

  invariant commitNeedsPass =
    ((emitted == "Do(Commit)" or emitted == "Finish(HandIn)") implies proofPassed(history))

  // The recorded outcome is exactly the fold's latest-proof verdict:
  // a pass after a failure is a legal retry, a failure after a pass
  // revokes the token before commit.
  invariant latestOutcomeWins =
    ((proofOutcome == "pass") == proofPassed(history))

  invariant retriesBound =
    (retries >= 0 and retries <= 2)

  invariant handInEventOnlyAfterProof =
    (hasEvent(history, "HandedIn") implies proofPassed(history))

  run failThenPassTest = {
    init
      .then(OfferStep)
      .then(TakeStep)
      .then(RequestProofStep)
      .then(ProofFailStep)
      .then(RequestProofStep)
      .then(ProofPassStep)
      .then(CommitStep)
      .then(HandInStep)
      .then(all {
        assert(
          stageState == "handed_in" and proofOutcome == "pass" and retries == 2 and
          hasEvent(history, "ProofFailed") and hasEvent(history, "ProofPassed") and
          hasEvent(history, "HandedIn") and not(hasEvent(history, "Rejected"))
        ),
        history' = history,
        stageState' = stageState,
        emitted' = emitted,
        done' = done,
        proofOutcome' = proofOutcome,
        retries' = retries,
      })
  }

  run timeoutStopsTakenTest = {
    init
      .then(OfferStep)
      .then(TakeStep)
      .then(RequestProofStep)
      .then(ProofTimeoutStep)
      .then(all {
        assert(
          stageState == "taken" and proofOutcome == "timeout" and not(done) and
          emitted == "" and hasEvent(history, "ProofTimedOut") and
          not(hasEvent(history, "Rejected"))
        ),
        history' = history,
        stageState' = stageState,
        emitted' = emitted,
        done' = done,
        proofOutcome' = proofOutcome,
        retries' = retries,
      })
  }
}

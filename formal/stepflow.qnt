module stepflow {
  // Effect-step protocol: pure core emits Step::Do(Effect) or
  // Step::Finish(Event). A HandIn Finishes only with a Proven token,
  // minted solely by a passing proof effect. Direct finish attempts
  // without the token can never reach handed_in.

  var stageState: str
  var proofToken: bool
  var emitted: str
  var rejected: bool
  var done: bool

  action init = all {
    stageState' = "ready",
    proofToken' = false,
    emitted' = "",
    rejected' = false,
    done' = false,
  }

  action OfferStep = all {
    not(done),
    stageState == "ready",
    stageState' = "offered",
    proofToken' = proofToken,
    emitted' = emitted,
    rejected' = rejected,
    done' = done,
  }

  action TakeStep = all {
    not(done),
    stageState == "offered",
    stageState' = "taken",
    proofToken' = proofToken,
    emitted' = emitted,
    rejected' = rejected,
    done' = done,
  }

  action RequestHandInStep = all {
    not(done),
    stageState == "taken",
    emitted' = "Do(RunProof)",
    stageState' = stageState,
    proofToken' = proofToken,
    rejected' = rejected,
    done' = done,
  }

  action DirectHandInStep = all {
    not(done),
    stageState == "taken",
    emitted' = "Finish(HandIn)",
    stageState' = stageState,
    proofToken' = proofToken,
    rejected' = rejected,
    done' = done,
  }

  action ProofPassStep = all {
    not(done),
    emitted == "Do(RunProof)",
    proofToken' = true,
    emitted' = "Do(Commit)",
    stageState' = stageState,
    rejected' = rejected,
    done' = done,
  }

  action ProofFailStep = all {
    not(done),
    emitted == "Do(RunProof)",
    rejected' = true,
    emitted' = "Reject",
    done' = true,
    stageState' = stageState,
    proofToken' = proofToken,
  }

  action CommitStep = all {
    not(done),
    emitted == "Do(Commit)",
    proofToken,
    emitted' = "Finish(HandIn)",
    stageState' = stageState,
    proofToken' = proofToken,
    rejected' = rejected,
    done' = done,
  }

  action FinishHandInStep = all {
    not(done),
    emitted == "Finish(HandIn)",
    proofToken,
    stageState' = "handed_in",
    emitted' = "Done",
    done' = true,
    proofToken' = proofToken,
    rejected' = rejected,
  }

  action StutterStep = all {
    done,
    stageState' = stageState,
    proofToken' = proofToken,
    emitted' = emitted,
    rejected' = rejected,
    done' = done,
  }

  action step = any {
    OfferStep,
    TakeStep,
    RequestHandInStep,
    DirectHandInStep,
    ProofPassStep,
    ProofFailStep,
    CommitStep,
    FinishHandInStep,
    StutterStep,
  }

  invariant handedInImpliesProven =
    (stageState == "handed_in" implies proofToken)

  invariant rejectedIsTerminal =
    (rejected implies done and stageState != "handed_in")

  invariant tokenOnlyFromProof =
    (proofToken implies stageState == "taken" or stageState == "handed_in")
}

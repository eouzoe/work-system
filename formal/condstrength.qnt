module condstrength {
  // Condition-strength constitution, abstracted over one deliverable's
  // condition kinds. Kinds: docCount (a measure whose run counts words
  // in docs), measure (executed system output parsed, not doc-count),
  // example, property, invariant, trace (execution conditions),
  // absence (forbidden scan), manual (human judgement).
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - This spec covers ONE owner: the condition-id set of a single
  //   deliverable or change_def in `decide_stage` (`covers_execution`
  //   in src/orderdef.rs), after ids are resolved to kinds. The
  //   per-owner execution question is `hasExecution` below.
  // - Spec kind strings are post-classification labels. Production
  //   has seven ConditionKind variants; `measure` here is a Measure
  //   whose run is NOT a doc count, and `docCount` is a Measure whose
  //   run IS a doc count under `is_doc_count_run`. The run string
  //   itself is not modelled: that predicate is production-side, and
  //   this spec only does set algebra over already-classified kinds.
  //   In production `is_execution(Measure)` is exactly
  //   `not(is_doc_count_run(run))`, so a docCount measure never sets
  //   `hasExecution` through the measure slot.
  // - `absence` and `manual` never count as execution evidence
  //   (production `is_execution` returns false for both).
  // - The two outputs are independent in production and must not be
  //   collapsed into one boolean: a set holding a docCount measure
  //   plus an example is refused as a whole (`DocCountMeasure`) yet
  //   `covers_execution` is true for it (no `NoExecutionCondition`).
  //   `admissible` here is the conjunction (execution present and no
  //   docCount), kept for the refusal-as-a-whole reading.
  // - Out of scope: the per-condition field checks of `decide_stage`
  //   (empty fields, runs bounds, duplicate or unknown condition ids,
  //   manual-without-why) and all quality/ratchet logic. Each kind
  //   appears at most once per owner set here; production may list
  //   several conditions of one kind, which `exists` semantics makes
  //   indistinguishable for the two outputs.

  pure def isExecution(k: str): bool =
    k == "measure" or k == "example" or k == "property" or k == "invariant" or k == "trace"

  pure def hasExecutionOf(kinds: Set[str]): bool =
    kinds.exists(k => isExecution(k))

  pure def hasDocCountOf(kinds: Set[str]): bool =
    kinds.contains("docCount")

  pure def admissible(kinds: Set[str]): bool =
    // docCount is never admissible evidence; absence/manual alone
    // never suffice; at least one execution condition is required.
    hasExecutionOf(kinds) and not(hasDocCountOf(kinds))

  val ALL_KINDS: Set[str] =
    Set("docCount", "measure", "example", "property", "invariant", "trace", "absence", "manual")

  var kinds: Set[str]
  var picked: bool
  var hasExecution: bool
  var hasDocCount: bool
  var admitted: bool
  var done: bool

  action init = all {
    kinds' = Set(),
    picked' = false,
    hasExecution' = false,
    hasDocCount' = false,
    admitted' = false,
    done' = false,
  }

  action PickStep = {
    nondet ks = oneOf(ALL_KINDS.powerset())
    all {
      not(picked),
      kinds' = ks,
      picked' = true,
      hasExecution' = hasExecutionOf(ks),
      hasDocCount' = hasDocCountOf(ks),
      admitted' = admissible(ks),
      done' = true,
    }
  }

  action StutterStep = all {
    done,
    kinds' = kinds,
    picked' = picked,
    hasExecution' = hasExecution,
    hasDocCount' = hasDocCount,
    admitted' = admitted,
    done' = done,
  }

  action step = any {
    PickStep,
    StutterStep,
  }

  invariant hasExecutionMatchesKinds =
    (done implies hasExecution == hasExecutionOf(kinds))

  invariant hasDocCountMatchesKinds =
    (done implies hasDocCount == hasDocCountOf(kinds))

  invariant admittedHasExecution =
    (done and admitted implies hasExecution)

  invariant admittedNeverDocCount =
    (done and admitted implies not(hasDocCount))

  invariant docCountNeverAdmitted =
    (done and hasDocCount implies not(admitted))

  invariant absenceManualOnlyNeverExecution =
    (done and kinds.forall(k => k == "absence" or k == "manual")
      implies not(hasExecution))

  invariant absenceAloneNeverAdmitted =
    (done and kinds == Set("absence") implies not(admitted))

  invariant docCountAloneNeverAdmitted =
    (done and kinds == Set("docCount") implies not(admitted))

  run admittedTwoPolesTest = {
    init
      .then(all {
        kinds' = Set("example"),
        picked' = true,
        hasExecution' = hasExecutionOf(Set("example")),
        hasDocCount' = hasDocCountOf(Set("example")),
        admitted' = admissible(Set("example")),
        done' = true,
      })
      .then(all {
        assert(
          admitted and hasExecution and not(hasDocCount) and
          hasExecutionOf(Set("docCount", "example")) and
          hasDocCountOf(Set("docCount", "example")) and
          not(admissible(Set("docCount", "example"))) and
          not(hasExecutionOf(Set("absence", "manual"))) and
          admissible(Set("measure")) and
          not(admissible(Set("docCount")))
        ),
        kinds' = kinds,
        picked' = picked,
        hasExecution' = hasExecution,
        hasDocCount' = hasDocCount,
        admitted' = admitted,
        done' = done,
      })
  }
}

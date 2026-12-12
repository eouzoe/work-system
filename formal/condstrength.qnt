module condstrength {
  // Condition-strength constitution, abstracted over one deliverable's
  // condition kinds. Kinds: docCount (keyword counting in docs),
  // measure (executed system output parsed), example, property,
  // invariant, trace (execution conditions), absence (forbidden scan).

  pure def isExecution(k: str): bool =
    k == "measure" or k == "example" or k == "property" or k == "invariant" or k == "trace"

  pure def admissible(kinds: Set[str]): bool =
    // docCount is never admissible evidence; absence alone never suffices;
    // at least one execution condition is required.
    not(kinds.contains("docCount")) and kinds.exists(k => isExecution(k))

  var kinds: Set[str]
  var picked: bool
  var admitted: bool
  var done: bool

  action init = all {
    kinds' = Set(),
    picked' = false,
    admitted' = false,
    done' = false,
  }

  action PickStep = {
    nondet ks = oneOf(Set(
      Set("docCount"),
      Set("absence"),
      Set("docCount", "absence"),
      Set("example"),
      Set("docCount", "example"),
      Set("absence", "trace"),
      Set("measure"),
      Set("property", "invariant"),
    ))
    all {
      not(picked),
      kinds' = ks,
      picked' = true,
      admitted' = admissible(ks),
      done' = true,
    }
  }

  action StutterStep = all {
    done,
    kinds' = kinds,
    picked' = picked,
    admitted' = admitted,
    done' = done,
  }

  action step = any {
    PickStep,
    StutterStep,
  }

  invariant admittedHasExecution =
    (done and admitted implies kinds.exists(k => isExecution(k)))

  invariant admittedNeverDocCount =
    (done and admitted implies not(kinds.contains("docCount")))

  invariant absenceAloneNeverAdmitted =
    (done and kinds == Set("absence") implies not(admitted))

  invariant docCountAloneNeverAdmitted =
    (done and kinds == Set("docCount") implies not(admitted))
}

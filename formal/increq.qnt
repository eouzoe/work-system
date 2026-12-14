module increq {
  // Verification cache soundness + merge-queue batch verdict.
  // Cache: a cached result may be reused only when the cache key
  // equals the current input hash (tree+check+toolchain).
  // Batch: the queue verdict is the conjunction of member results;
  // when it fails, blame points at a failing member.
  //
  // ASSUMPTIONS (binding for a future Rust implementation):
  // - This spec has NO production counterpart today: src/ holds no
  //   verification cache, no merge-queue batch verdict and no blame
  //   field. It is the forward design for the incremental-verification
  //   pipeline, so its invariants are internal-consistency obligations
  //   on that future implementation; they must not be counted as
  //   coverage of src/orderdef.rs.
  // - Cache soundness rests on the ReuseStep guard form: reuse is
  //   allowed only when the cache key equals the current input. The
  //   toy hash f(x) = 10x+1 is injective, so key equality and input
  //   equality coincide on the {0, 1} input domain modelled here.
  // - ChangeInputStep may toggle any number of times: retry counts
  //   are unbounded in this spec (the input bit keeps the state
  //   finite), and the theorems say reuse stays sound after any
  //   number of flips. A future implementation that adds a retry
  //   counter must re-check this point against its counter bound.
  // - Batch blame follows the priority order in RunBatchStep (index
  //   1, then 2, then 0); a future implementation adopting this spec
  //   must reproduce that priority exactly. The empty batch passes
  //   vacuously with blame -1. Batch length at most 3 is an
  //   observation bound for exhaustive checking.

  pure def f(x: int): int = x * 10 + 1

  var curInput: int
  var cacheInput: int
  var cacheOutput: int
  var hasCache: bool
  var reused: bool
  var output: int
  var done: bool

  var batch: List[bool]
  var batchPicked: bool
  var queuePass: bool
  var blame: int
  var batchDone: bool

  action init = all {
    curInput' = 0,
    cacheInput' = 0,
    cacheOutput' = 0,
    hasCache' = false,
    reused' = false,
    output' = 0,
    done' = false,
    batch' = [true],
    batchPicked' = false,
    queuePass' = false,
    blame' = -1,
    batchDone' = false,
  }

  action ComputeStep = all {
    not(done),
    hasCache' = true,
    cacheInput' = curInput,
    cacheOutput' = f(curInput),
    reused' = false,
    output' = f(curInput),
    // Not done: computing the cache entry must leave ReuseStep
    // reachable (done marks the terminal reuse, set by ReuseStep).
    done' = false,
    curInput' = curInput,
    batch' = batch,
    batchPicked' = batchPicked,
    queuePass' = queuePass,
    blame' = blame,
    batchDone' = batchDone,
  }

  action ChangeInputStep = all {
    not(done),
    curInput' = 1 - curInput,
    cacheInput' = cacheInput,
    cacheOutput' = cacheOutput,
    hasCache' = hasCache,
    reused' = reused,
    output' = output,
    done' = done,
    batch' = batch,
    batchPicked' = batchPicked,
    queuePass' = queuePass,
    blame' = blame,
    batchDone' = batchDone,
  }

  action ReuseStep = all {
    not(done),
    hasCache,
    cacheInput == curInput,
    reused' = true,
    output' = cacheOutput,
    done' = true,
    curInput' = curInput,
    cacheInput' = cacheInput,
    cacheOutput' = cacheOutput,
    hasCache' = hasCache,
    batch' = batch,
    batchPicked' = batchPicked,
    queuePass' = queuePass,
    blame' = blame,
    batchDone' = batchDone,
  }

  action PickBatchStep = {
    nondet b = oneOf(Set(
      [],
      [true], [false],
      [true, true], [true, false], [false, true], [false, false],
      [true, true, true], [true, true, false], [true, false, true], [true, false, false],
      [false, true, true], [false, true, false], [false, false, true], [false, false, false],
    ))
    all {
      not(batchPicked),
      batch' = b,
      batchPicked' = true,
      queuePass' = queuePass,
      blame' = blame,
      batchDone' = batchDone,
      curInput' = curInput,
      cacheInput' = cacheInput,
      cacheOutput' = cacheOutput,
      hasCache' = hasCache,
      reused' = reused,
      output' = output,
      done' = done,
    }
  }

  action RunBatchStep = all {
    batchPicked and not(batchDone),
    queuePass' = batch.foldl(true, (acc, x) => acc and x),
    blame' =
      if (batch.length() > 1 and not(batch[1])) 1
      else if (batch.length() > 2 and not(batch[2])) 2
      else if (batch.length() > 0 and not(batch[0])) 0
      else -1,
    batchDone' = true,
    batch' = batch,
    batchPicked' = batchPicked,
    curInput' = curInput,
    cacheInput' = cacheInput,
    cacheOutput' = cacheOutput,
    hasCache' = hasCache,
    reused' = reused,
    output' = output,
    done' = done,
  }

  action StutterStep = all {
    done and batchDone,
    curInput' = curInput,
    cacheInput' = cacheInput,
    cacheOutput' = cacheOutput,
    hasCache' = hasCache,
    reused' = reused,
    output' = output,
    done' = done,
    batch' = batch,
    batchPicked' = batchPicked,
    queuePass' = queuePass,
    blame' = blame,
    batchDone' = batchDone,
  }

  action step = any {
    ComputeStep,
    ChangeInputStep,
    ReuseStep,
    PickBatchStep,
    RunBatchStep,
    StutterStep,
  }

  invariant reuseIsSound =
    (reused implies output == f(curInput))

  invariant freshIsSound =
    (done and not(reused) implies output == f(curInput))

  invariant batchVerdict =
    (batchDone implies
      queuePass == batch.foldl(true, (acc, x) => acc and x))

  invariant blamePointsAtFailure =
    (batchDone and not(queuePass) implies blame >= 0 and blame < batch.length() and not(batch[blame]))

  invariant blameMinusOneWhenPass =
    (batchDone and queuePass implies blame == -1)

  run reusedTest = {
    init
      .then(ComputeStep)
      .then(ReuseStep)
      .then(PickBatchStep)
      .then(RunBatchStep)
      .then(all {
        assert(
          reused and output == f(curInput) and batchDone and
          (queuePass implies blame == -1) and
          (not(queuePass) implies blame >= 0 and blame < batch.length() and not(batch[blame]))
        ),
        curInput' = curInput,
        cacheInput' = cacheInput,
        cacheOutput' = cacheOutput,
        hasCache' = hasCache,
        reused' = reused,
        output' = output,
        done' = done,
        batch' = batch,
        batchPicked' = batchPicked,
        queuePass' = queuePass,
        blame' = blame,
        batchDone' = batchDone,
      })
  }
}

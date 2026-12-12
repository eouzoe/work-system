module increq {
  // Verification cache soundness + merge-queue batch verdict.
  // Cache: a cached result may be reused only when the cache key
  // equals the current input hash (tree+check+toolchain).
  // Batch: the queue verdict is the conjunction of member results;
  // when it fails, blame points at a failing member.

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
    done' = true,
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
    nondet b = oneOf(Set([true], [false], [true, true], [true, false], [false, true], [true, true, false]))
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
      else if (not(batch[0])) 0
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
}

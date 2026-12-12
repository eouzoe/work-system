module mmaplog {
  // Append-only mapped log with dual header slots (LMDB-style meta flip).
  // Process crash: page cache survives, log and headers unchanged.
  // Power loss: log may revert to any prefix at or after the synced
  // watermark; completed header publishes survive (they were msynced);
  // a torn publish leaves its slot checksum-invalid.

  pure def sumTo(xs: List[int], n: int): int =
    xs.slice(0, n).foldl(0, (acc, x) => acc + x)

  var log: List[int]
  var badTail: bool
  var durable: int
  var head0Gen: int
  var head0Upto: int
  var head0Valid: bool
  var head1Gen: int
  var head1Upto: int
  var head1Valid: bool
  var nextGen: int
  var bestGen: int
  var bestUpto: int
  var recoveredUpto: int
  var recoveredSum: int
  var done: bool

  action init = all {
    log' = [],
    badTail' = false,
    durable' = 0,
    head0Gen' = 0,
    head0Upto' = 0,
    head0Valid' = false,
    head1Gen' = 0,
    head1Upto' = 0,
    head1Valid' = false,
    nextGen' = 1,
    bestGen' = 0,
    bestUpto' = 0,
    recoveredUpto' = 0,
    recoveredSum' = 0,
    done' = false,
  }

  action AppendStep = {
    nondet v = oneOf(Set(0, 1))
    nondet torn = oneOf(Set(true, false))
    all {
      not(done),
      log.length() < 5,
      log' = log.concat([v]),
      badTail' = torn,
      durable' = durable,
      head0Gen' = head0Gen,
      head0Upto' = head0Upto,
      head0Valid' = head0Valid,
      head1Gen' = head1Gen,
      head1Upto' = head1Upto,
      head1Valid' = head1Valid,
      nextGen' = nextGen,
      bestGen' = bestGen,
      bestUpto' = bestUpto,
      recoveredUpto' = recoveredUpto,
      recoveredSum' = recoveredSum,
      done' = done,
    }
  }

  action SyncStep = all {
    not(done),
    durable > 0 or log.length() > 0 or true,
    durable' = log.length(),
    badTail' = false,
    log' = log,
    head0Gen' = head0Gen,
    head0Upto' = head0Upto,
    head0Valid' = head0Valid,
    head1Gen' = head1Gen,
    head1Upto' = head1Upto,
    head1Valid' = head1Valid,
    nextGen' = nextGen,
    bestGen' = bestGen,
    bestUpto' = bestUpto,
    recoveredUpto' = recoveredUpto,
    recoveredSum' = recoveredSum,
    done' = done,
  }

  action PublishStep = {
    nondet torn = oneOf(Set(true, false))
    val slot0 = nextGen % 2 == 0
    all {
      not(done),
      nextGen <= 4,
      log' = log,
      badTail' = badTail,
      durable' = durable,
      head0Gen' = if (slot0) (if (torn) 0 else nextGen) else head0Gen,
      head0Upto' = if (slot0) (if (torn) 0 else durable) else head0Upto,
      head0Valid' = if (slot0) not(torn) else head0Valid,
      head1Gen' = if (not(slot0)) (if (torn) 0 else nextGen) else head1Gen,
      head1Upto' = if (not(slot0)) (if (torn) 0 else durable) else head1Upto,
      head1Valid' = if (not(slot0)) not(torn) else head1Valid,
      nextGen' = if (torn) nextGen else nextGen + 1,
      bestGen' = if (torn) bestGen else nextGen,
      bestUpto' = if (torn) bestUpto else durable,
      recoveredUpto' = recoveredUpto,
      recoveredSum' = recoveredSum,
      done' = done,
    }
  }

  action PowerLossStep = {
    nondet k = oneOf(Set(0, 1, 2, 3, 4, 5).filter(n => n >= durable and n <= log.length()))
    all {
      not(done),
      log' = log.slice(0, k),
      badTail' = if (k < log.length()) false else badTail,
      durable' = durable,
      head0Gen' = head0Gen,
      head0Upto' = head0Upto,
      head0Valid' = head0Valid,
      head1Gen' = head1Gen,
      head1Upto' = head1Upto,
      head1Valid' = head1Valid,
      nextGen' = nextGen,
      bestGen' = bestGen,
      bestUpto' = bestUpto,
      recoveredUpto' = recoveredUpto,
      recoveredSum' = recoveredSum,
      done' = done,
    }
  }

  action ProcessCrashStep = all {
    // Page cache survives process death: nothing changes.
    log' = log,
    badTail' = badTail,
    durable' = durable,
    head0Gen' = head0Gen,
    head0Upto' = head0Upto,
    head0Valid' = head0Valid,
    head1Gen' = head1Gen,
    head1Upto' = head1Upto,
    head1Valid' = head1Valid,
    nextGen' = nextGen,
    bestGen' = bestGen,
    bestUpto' = bestUpto,
    recoveredUpto' = recoveredUpto,
    recoveredSum' = recoveredSum,
    done' = done,
  }

  action RecoverStep = {
    val scanEnd = if (badTail and log.length() > 0) log.length() - 1 else log.length()
    all {
      not(done),
      log' = log,
      badTail' = badTail,
      durable' = durable,
      head0Gen' = head0Gen,
      head0Upto' = head0Upto,
      head0Valid' = head0Valid,
      head1Gen' = head1Gen,
      head1Upto' = head1Upto,
      head1Valid' = head1Valid,
      nextGen' = nextGen,
      bestGen' = bestGen,
      bestUpto' = bestUpto,
      recoveredUpto' = scanEnd,
      recoveredSum' = sumTo(log, scanEnd),
      done' = true,
    }
  }

  action StutterStep = all {
    done,
    log' = log,
    badTail' = badTail,
    durable' = durable,
    head0Gen' = head0Gen,
    head0Upto' = head0Upto,
    head0Valid' = head0Valid,
    head1Gen' = head1Gen,
    head1Upto' = head1Upto,
    head1Valid' = head1Valid,
    nextGen' = nextGen,
    bestGen' = bestGen,
    bestUpto' = bestUpto,
    recoveredUpto' = recoveredUpto,
    recoveredSum' = recoveredSum,
    done' = done,
  }

  action step = any {
    AppendStep,
    SyncStep,
    PublishStep,
    PowerLossStep,
    ProcessCrashStep,
    RecoverStep,
    StutterStep,
  }

  invariant durableWithinLog =
    durable <= log.length()

  invariant committedWithinDurable =
    bestUpto <= durable

  invariant bestHeaderIsPublished =
    if (bestGen == 0) true
    else if (head0Valid and head0Gen == bestGen) head0Upto == bestUpto
    else if (head1Valid and head1Gen == bestGen) head1Upto == bestUpto
    else false

  invariant otherHeaderNotNewer =
    (not(head0Valid) or head0Gen <= bestGen) and (not(head1Valid) or head1Gen <= bestGen)

  invariant recoveredKeepsCommitted =
    (done implies recoveredUpto >= bestUpto)

  invariant recoveredIsPrefix =
    (done implies recoveredUpto <= log.length())

  invariant recoveredSumIsPrefixSum =
    (done implies recoveredSum == sumTo(log, recoveredUpto))

  invariant tornTailExcluded =
    (done and badTail and log.length() > 0) implies recoveredUpto == log.length() - 1
}

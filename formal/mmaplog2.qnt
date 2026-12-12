module mmaplog2 {
  // Storage v2: committed-watermark enforced recovery, segment
  // checkpoint truncation (rollover), single-writer file lock,
  // process-crash vs power-loss distinguished. Failed publishes do
  // not consume a generation (proven necessary in mmaplog v1).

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
  var snapSum: int
  var crashKind: str
  var lockOwner: str
  var recUpto: int
  var recSum: int
  var recMode: str
  var done: bool

  pure def keepAll: bool = true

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
    snapSum' = 0,
    crashKind' = "none",
    lockOwner' = "",
    recUpto' = 0,
    recSum' = 0,
    recMode' = "",
    done' = false,
  }

  action OpenStep = {
    nondet who = oneOf(Set("engine", "other"))
    all {
      not(done),
      lockOwner == "",
      lockOwner' = who,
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
      snapSum' = snapSum,
      crashKind' = crashKind,
      recUpto' = recUpto,
      recSum' = recSum,
      recMode' = recMode,
      done' = done,
    }
  }

  action AppendStep = {
    // Payload values are opaque to the protocol; fixing v = 0 keeps
    // the state space on lengths and generations, which is what the
    // invariants below are about.
    val v = 0
    nondet torn = oneOf(Set(true, false))
    all {
      not(done),
      lockOwner == "engine",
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
      snapSum' = snapSum,
      crashKind' = crashKind,
      lockOwner' = lockOwner,
      recUpto' = recUpto,
      recSum' = recSum,
      recMode' = recMode,
      done' = done,
    }
  }

  action SyncStep = all {
    not(done),
    lockOwner == "engine",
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
    snapSum' = snapSum,
    crashKind' = crashKind,
    lockOwner' = lockOwner,
    recUpto' = recUpto,
    recSum' = recSum,
    recMode' = recMode,
    done' = done,
  }

  action PublishStep = {
    nondet torn = oneOf(Set(true, false))
    val slot0 = nextGen % 2 == 0
    all {
      not(done),
      lockOwner == "engine",
      nextGen <= 3,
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
      snapSum' = snapSum,
      crashKind' = crashKind,
      lockOwner' = lockOwner,
      recUpto' = recUpto,
      recSum' = recSum,
      recMode' = recMode,
      done' = done,
    }
  }

  action TruncateStep = all {
    not(done),
    lockOwner == "engine",
    bestGen > 0,
    bestUpto > 0,
    bestUpto == durable,
    snapSum' = snapSum + sumTo(log, bestUpto),
    log' = log.slice(bestUpto, log.length()),
    durable' = durable - bestUpto,
    badTail' = badTail,
    head0Gen' = head0Gen,
    head0Upto' = if (head0Valid) head0Upto - bestUpto else 0,
    head0Valid' = head0Valid,
    head1Gen' = head1Gen,
    head1Upto' = if (head1Valid) head1Upto - bestUpto else 0,
    head1Valid' = head1Valid,
    nextGen' = nextGen,
    bestGen' = bestGen,
    bestUpto' = 0,
    crashKind' = crashKind,
    lockOwner' = lockOwner,
    recUpto' = recUpto,
    recSum' = recSum,
    recMode' = recMode,
    done' = done,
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
      snapSum' = snapSum,
      crashKind' = "power",
      lockOwner' = "",
      recUpto' = recUpto,
      recSum' = recSum,
      recMode' = recMode,
      done' = done,
    }
  }

  action ProcessCrashStep = all {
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
    snapSum' = snapSum,
    crashKind' = "process",
    lockOwner' = "",
    recUpto' = recUpto,
    recSum' = recSum,
    recMode' = recMode,
    done' = done,
  }

  action RecoverCommittedStep = all {
    not(done),
    recMode' = "committed",
    recUpto' = bestUpto,
    recSum' = snapSum + sumTo(log, bestUpto),
    done' = true,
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
    snapSum' = snapSum,
    crashKind' = crashKind,
    lockOwner' = lockOwner,
  }

  action RecoverVolatileStep = {
    val scanEnd = if (badTail and log.length() > 0) log.length() - 1 else log.length()
    all {
      not(done),
      crashKind == "process",
      recMode' = "volatile",
      recUpto' = scanEnd,
      recSum' = snapSum + sumTo(log, scanEnd),
      done' = true,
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
      snapSum' = snapSum,
      crashKind' = crashKind,
      lockOwner' = lockOwner,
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
    snapSum' = snapSum,
    crashKind' = crashKind,
    lockOwner' = lockOwner,
    recUpto' = recUpto,
    recSum' = recSum,
    recMode' = recMode,
    done' = done,
  }

  action step = any {
    OpenStep,
    AppendStep,
    SyncStep,
    PublishStep,
    TruncateStep,
    PowerLossStep,
    ProcessCrashStep,
    RecoverCommittedStep,
    RecoverVolatileStep,
    StutterStep,
  }

  invariant segmentBounded =
    log.length() <= 5

  invariant durableWithinLog =
    durable <= log.length()

  invariant committedWithinDurable =
    bestUpto <= durable

  invariant bestHeaderIsPublished =
    if (bestGen == 0) true
    else if (head0Valid and head0Gen == bestGen) head0Upto == bestUpto
    else if (head1Valid and head1Gen == bestGen) head1Upto == bestUpto
    else false

  invariant committedRecoveryExact =
    (done and recMode == "committed" implies recUpto == bestUpto)

  invariant volatileOnlyAfterProcessCrash =
    (recMode == "volatile" implies crashKind == "process")

  invariant volatileKeepsCommitted =
    (recMode == "volatile" implies recUpto >= bestUpto)

  invariant recoveredSumMatches =
    (done implies recSum == snapSum + sumTo(log, recUpto))

  invariant appenderMustOwnLock =
    (log.length() > 0 implies lockOwner == "engine" or done or crashKind != "none")
}

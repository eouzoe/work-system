module eventchain {
  // Event chain: hash = H(prev || seq || kind || canonical(payload)).
  // Checkpoint records state_hash = Hstate(fold of prefix).
  // Verification recomputes both; any single tamper (stored hash or
  // payload) must be detected.

  pure def evHash(prev: int, seq: int, kind: int, payload: int): int =
    (prev * 31 + seq * 7 + kind * 3 + payload + 42) % 1000003

  pure def stateHashOf(sum: int, upto: int): int =
    (sum * 31 + upto * 7 + 1) % 1000003

  pure def sumFirst(xs: List[int], n: int): int =
    xs.slice(0, n).foldl(0, (acc, x) => acc + x)

  var payloads: List[int]
  var kinds: List[int]
  var hashes: List[int]
  var checkpointSeq: int
  var recordedStateHash: int
  var tampered: bool
  var verifyOk: bool
  var done: bool

  action init = all {
    payloads' = [],
    kinds' = [],
    hashes' = [],
    checkpointSeq' = 0,
    recordedStateHash' = 0,
    tampered' = false,
    verifyOk' = false,
    done' = false,
  }

  action AppendStep = {
    nondet kind = oneOf(Set(0, 1))
    nondet payload = oneOf(Set(0, 1))
    val prev = hashes.foldl(0, (acc, x) => x)
    val seq = payloads.length()
    all {
      not(done),
      payloads.length() < 5,
      payloads' = payloads.concat([payload]),
      kinds' = kinds.concat([kind]),
      hashes' = hashes.concat([evHash(prev, seq, kind, payload)]),
      checkpointSeq' = checkpointSeq,
      recordedStateHash' = recordedStateHash,
      tampered' = tampered,
      verifyOk' = verifyOk,
      done' = done,
    }
  }

  action CheckpointStep = all {
    not(done),
    payloads.length() > 0,
    checkpointSeq' = payloads.length(),
    recordedStateHash' = stateHashOf(sumFirst(payloads, payloads.length()), payloads.length()),
    payloads' = payloads,
    kinds' = kinds,
    hashes' = hashes,
    tampered' = tampered,
    verifyOk' = verifyOk,
    done' = done,
  }

  action TamperHashStep = {
    nondet i = oneOf(Set(0, 1, 2, 3, 4).filter(n => n < hashes.length()))
    all {
      not(done),
      not(tampered),
      hashes' = hashes.slice(0, i).concat([hashes[i] + 999]).concat(hashes.slice(i + 1, hashes.length())),
      tampered' = true,
      payloads' = payloads,
      kinds' = kinds,
      checkpointSeq' = checkpointSeq,
      recordedStateHash' = recordedStateHash,
      verifyOk' = verifyOk,
      done' = done,
    }
  }

  action TamperPayloadStep = {
    nondet i = oneOf(Set(0, 1, 2, 3, 4).filter(n => n < payloads.length()))
    all {
      not(done),
      not(tampered),
      payloads' = payloads.slice(0, i).concat([1 - payloads[i]]).concat(payloads.slice(i + 1, payloads.length())),
      tampered' = true,
      kinds' = kinds,
      hashes' = hashes,
      checkpointSeq' = checkpointSeq,
      recordedStateHash' = recordedStateHash,
      verifyOk' = verifyOk,
      done' = done,
    }
  }

  action VerifyStep = {
    val chainValid = Set(0, 1, 2, 3, 4).forall(i =>
      if (i >= hashes.length()) true
      else hashes[i] == evHash(if (i == 0) 0 else hashes[i - 1], i, kinds[i], payloads[i]))
    val stateOk =
      if (checkpointSeq == 0) true
      else recordedStateHash == stateHashOf(sumFirst(payloads, checkpointSeq), checkpointSeq)
    all {
      not(done),
      verifyOk' = (chainValid and stateOk),
      done' = true,
      payloads' = payloads,
      kinds' = kinds,
      hashes' = hashes,
      checkpointSeq' = checkpointSeq,
      recordedStateHash' = recordedStateHash,
      tampered' = tampered,
    }
  }

  action StutterStep = all {
    done,
    payloads' = payloads,
    kinds' = kinds,
    hashes' = hashes,
    checkpointSeq' = checkpointSeq,
    recordedStateHash' = recordedStateHash,
    tampered' = tampered,
    verifyOk' = verifyOk,
    done' = done,
  }

  action step = any {
    AppendStep,
    CheckpointStep,
    TamperHashStep,
    TamperPayloadStep,
    VerifyStep,
    StutterStep,
  }

  invariant cleanChainVerifies =
    (done and not(tampered) implies verifyOk)

  invariant tamperAlwaysDetected =
    (done and tampered implies not(verifyOk))

  invariant checkpointMatchesPrefix =
    (done and checkpointSeq > 0 and not(tampered) implies
      recordedStateHash == stateHashOf(sumFirst(payloads, checkpointSeq), checkpointSeq))
}

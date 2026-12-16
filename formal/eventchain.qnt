module eventchain {
  // Event chain protocol, implementation-complete specification.
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - The production hash is BLAKE3 over canonical bytes. This spec models
  //   the hash as `pack`, a length-seeded base-257 packing of byte lists.
  //   Packing is injective by construction for all finite byte lists, so
  //   every tamper theorem below is proved for the whole class of
  //   injective hashes; BLAKE3 on the bounded domain used here is joined
  //   to this spec by Rust test vectors over the same canonical bytes
  //   (storageroot stage). Collision resistance beyond the bounded
  //   domain is the standard cryptographic assumption on BLAKE3.
  // - Canonical bytes are the length-prefixed UTF-8 fields of the journal
  //   payload shape seq|order|stage|kind|prev-bytes. The implementation
  //   serializes the payload with serde_jcs (RFC 8785) and feeds the
  //   resulting bytes to BLAKE3; this spec pins the field order and the
  //   length-prefix framing so the byte layout cannot drift silently.
  // - Payload domain is the journal's real domain below (finite orders,
  //   stages and kinds). Strings stay inside the ASCII alphabet that
  //   codeOf defines; values outside it are rejected by the schema.
  // - Journal v3 (production `epoch_key`/`hash_v3`/`hash_for` in
  //   src/engine.rs): the epoch key is SHA256 over the domain string
  //   "work-system/journal-chain/v3", then the secret, then the epoch as
  //   little-endian bytes; the v3 hash material is key, then seq as
  //   little-endian, then prev, then the JSON bytes. `canonBytes3` here
  //   abstracts that material as an injective epoch token (1000+epoch)
  //   prefixed to the v2 canonical bytes, under the same identity-hash
  //   assumption as above; key-derivation details bind via Rust tests.
  // - Version dispatch: records with v >= 3 recompute through the v3
  //   form, older records through the v2 `record_hash` form. The epoch
  //   field serializes with default 0 (omitted when zero), so v2
  //   records carry epoch 0 and never participate in the ring check.
  // - The accepted key ring is anchored at the checkpoint epoch: replay
  //   restores the engine epoch from the checkpoint file (0 when there
  //   is none) and accepts an epoch iff it equals the anchor or its
  //   predecessor (`epoch_in_ring`). An out-of-ring epoch is refused
  //   (UnverifiableEpoch) before any hash comparison. Rotating the
  //   epoch without a fresh checkpoint therefore strands v3 records
  //   written under the new epoch; that is modelled, not assumed away.
  // - The checkpoint triple (seq, tip, fold) plus the anchor epoch is
  //   target semantics: the production `recover_from` currently skips
  //   records at or below the checkpoint seq without re-checking them
  //   and trusts the checkpoint values it reads. This spec's VerifyStep
  //   instead binds tip and fold over the whole chain. Aligning the
  //   production restore path is a separate follow-up, not this spec.
  // - Durability frontier (162 crash spec): appends land in a pending
  //   batch; a batch is synced (synced := length) and only then acked
  //   (acked := length), matching the production send_batch order after
  //   the F1 ruling (whole-batch sync before any ack). acked <= synced
  //   is therefore an invariant, not an assumption. An OS crash loses
  //   exactly the unsynced tail (CrashLoseUnsynced); a torn sync loses
  //   only records at or after the acked frontier (CrashTornSync). A
  //   checkpoint taken over unsynced records fails verification after
  //   truncation (checkpointMatches is false when seq > length), which
  //   is the honest signal, not a silent heal.
  // - Credential/session journal lines share this payload domain
  //   (gen7 sync): kinds SessionRegistered (production
  //   session_registered sparse line) and SealedCommit (production
  //   sealed_commit commitment line) are ordinary payload kinds here;
  //   the pubkey_fp and commitment bytes themselves are abstracted
  //   into the kind field, while capability.qnt models the
  //   epoch/pubkey_fp binding semantics on the capability slot.
  //   Sealed plaintext and salt never appear in payloads.
  // - Observation bounds for exhaustive checking: at most 3 payloads,
  //   epoch rotation at most twice and only once some payload exists,
  //   and migration at most once per trace. Tamper steps are restricted
  //   to clean-chain states, where localization is meaningful; tampering
  //   an already-rejected chain proves nothing extra. For the same
  //   reason, epoch rotation and checkpointing are disabled after a
  //   payload/hash/epoch tamper (a checkpoint may still heal a
  //   checkpoint-only tamper): otherwise a later honest rotation could
  //   move the first-bad index away from the tampered record.

  type Payload = { order: str, stage: str, kind: str }

  // Closed-domain byte encoding: every string in the journal domain maps
  // to an explicit byte list (digits are their values; letters follow
  // a=10, b=11, ... in alphabetical order skipping unused letters).
  // Anything outside the domain encodes as [250] and cannot collide
  // with a domain string because lengths are prefixed.
  pure def bytesOf(s: str): List[int] =
    if (s == "0") [0]
    else if (s == "1") [1]
    else if (s == "2") [2]
    else if (s == "3") [3]
    else if (s == "9") [9]
    else if (s == "133") [1, 3, 3]
    else if (s == "100") [1, 0, 0]
    else if (s == "cmdlayer") [12, 20, 13, 19, 10, 28, 14, 24]
    else if (s == "design") [13, 14, 25, 17, 15, 21]
    else if (s == "tech") [26, 14, 12, 16]
    else if (s == "Take") [34, 10, 18, 14]
    else if (s == "HandIn") [30, 10, 21, 13, 31, 21]
    else if (s == "Plan") [33, 19, 10, 21]
    else if (s == "Commit") [29, 22, 20, 20, 17, 26]
    else if (s == "SessionRegistered") [240, 241]
    else if (s == "SealedCommit") [240, 242]
    else [250]

  pure def lenField(s: str): List[int] =
    [bytesOf(s).length()].concat(bytesOf(s))

  // The hash is modeled as the identity on canonical bytes: stored
  // hashes ARE byte lists and equality is list equality. Identity is
  // injective by construction, which is the strongest case of the
  // implementation assumption (BLAKE3 collision resistance on this
  // bounded domain, bound to these exact bytes by Rust test vectors).
  // A numeric packing was tried first and overflowed TLC's integers
  // within four events; identity avoids inventing a fake digest.

  pure def seqStr(seq: int): str =
    if (seq == 0) "0"
    else if (seq == 1) "1"
    else if (seq == 2) "2"
    else if (seq == 3) "3"
    else "9"

  pure def canonBytes(seq: int, p: Payload, prevBytes: List[int]): List[int] =
    lenField(seqStr(seq)).concat(lenField(p.order)).concat(lenField(p.stage)).concat(lenField(p.kind)).concat([prevBytes.length()]).concat(prevBytes)

  pure def epochToken(epoch: int): int = 1000 + epoch

  pure def canonBytes3(seq: int, p: Payload, prevBytes: List[int], epoch: int): List[int] =
    [epochToken(epoch)].concat(canonBytes(seq, p, prevBytes))

  pure def inRing(cur: int, ep: int): bool =
    ep == cur or (cur > 0 and ep == cur - 1)

  // Independent fold used by verification (not shared with append code).
  pure def foldStateOf(events: List[Payload]): List[int] =
    events.foldl([], (acc, p) => acc.concat(lenField(p.order)).concat(lenField(p.stage)).concat(lenField(p.kind)))

  pure def expectedBytes(i: int, payloads: List[Payload], versions: List[int], epochs: List[int], prevBytes: List[int]): List[int] =
    if (versions[i] >= 3) canonBytes3(i, payloads[i], prevBytes, epochs[i])
    else canonBytes(i, payloads[i], prevBytes)

  pure def recomputeChain(payloads: List[Payload], stored: List[List[int]], versions: List[int], epochs: List[int]): bool =
    payloads.indices().forall(i => stored[i] == expectedBytes(i, payloads, versions, epochs, if (i == 0) [] else stored[i - 1]))

  pure def allEpochsInRing(versions: List[int], epochs: List[int], anchor: int): bool =
    versions.indices().forall(i => versions[i] < 3 or inRing(anchor, epochs[i]))

  pure def checkpointMatches(seq: int, tip: List[int], foldVal: List[int], payloads: List[Payload], stored: List[List[int]]): bool =
    if (seq == 0) true
    else if (seq > payloads.length() or seq > stored.length()) false
    else foldVal == foldStateOf(payloads.slice(0, seq)) and tip == stored[seq - 1]

  pure def recomputeAll3(payloads: List[Payload], epoch: int): List[List[int]] =
    val result = payloads.foldl({ out: [], idx: 0 }, (st, p) =>
      { out: st.out.concat([canonBytes3(st.idx, p, if (st.idx == 0) [] else st.out[st.idx - 1], epoch)]), idx: st.idx + 1 })
    result.out

  pure def migratedVersions(payloads: List[Payload]): List[int] =
    payloads.foldl([], (acc, p) => acc.concat([3]))

  pure def migratedEpochs(payloads: List[Payload], epoch: int): List[int] =
    payloads.foldl([], (acc, p) => acc.concat([epoch]))

  pure def firstBadIndex(payloads: List[Payload], stored: List[List[int]], versions: List[int], epochs: List[int], anchor: int): int =
    val result = payloads.foldl({ bad: -1, idx: 0, prev: [] }, (st, p) =>
      if (st.bad >= 0) { bad: st.bad, idx: st.idx + 1, prev: st.prev }
      else if (versions[st.idx] >= 3 and not(inRing(anchor, epochs[st.idx]))) { bad: st.idx, idx: st.idx + 1, prev: st.prev }
      else if (stored[st.idx] == expectedBytes(st.idx, payloads, versions, epochs, st.prev)) { bad: -1, idx: st.idx + 1, prev: stored[st.idx] }
      else { bad: st.idx, idx: st.idx + 1, prev: st.prev })
    result.bad

  var payloads: List[Payload]
  var stored: List[List[int]]
  var versions: List[int]
  var epochs: List[int]
  var curEpoch: int
  var anchorEpoch: int
  var checkpointSeq: int
  var checkpointTip: List[int]
  var checkpointFold: List[int]
  var tampered: bool
  var tamperKind: str
  var tamperIndex: int
  var verifyOk: bool
  var firstBad: int
  var done: bool
  var migrated: bool
  var migrateEpoch: int
  var migrateLen: int
  var acked: int
  var synced: int

  action init = all {
    payloads' = [],
    stored' = [],
    versions' = [],
    epochs' = [],
    curEpoch' = 0,
    anchorEpoch' = 0,
    checkpointSeq' = 0,
    checkpointTip' = [],
    checkpointFold' = [],
    tampered' = false,
    tamperKind' = "",
    tamperIndex' = -1,
    verifyOk' = false,
    firstBad' = -2,
    done' = false,
    migrated' = false,
    migrateEpoch' = -1,
    migrateLen' = 0,
    acked' = 0,
    synced' = 0,
  }

  action AppendV2Step = {
    nondet p = oneOf(Set(
      { order: "133", stage: "cmdlayer", kind: "Take" },
      { order: "133", stage: "design", kind: "HandIn" },
      { order: "100", stage: "tech", kind: "Plan" },
      { order: "133", stage: "cmdlayer", kind: "SessionRegistered" },
      { order: "133", stage: "design", kind: "SealedCommit" },
    ))
    val prevB = if (stored.length() == 0) [] else stored[stored.length() - 1]
    all {
      not(done),
      payloads.length() < 3,
      payloads' = payloads.concat([p]),
      stored' = stored.concat([canonBytes(payloads.length(), p, prevB)]),
      versions' = versions.concat([2]),
      epochs' = epochs.concat([0]),
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  action AppendV3Step = {
    nondet p = oneOf(Set(
      { order: "133", stage: "cmdlayer", kind: "Take" },
      { order: "133", stage: "design", kind: "HandIn" },
      { order: "100", stage: "tech", kind: "Plan" },
      { order: "133", stage: "cmdlayer", kind: "SessionRegistered" },
      { order: "133", stage: "design", kind: "SealedCommit" },
    ))
    val prevB = if (stored.length() == 0) [] else stored[stored.length() - 1]
    all {
      not(done),
      payloads.length() < 3,
      payloads' = payloads.concat([p]),
      stored' = stored.concat([canonBytes3(payloads.length(), p, prevB, curEpoch)]),
      versions' = versions.concat([3]),
      epochs' = epochs.concat([curEpoch]),
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  action RotateEpochStep = all {
    not(done),
    not(tampered),
    payloads.length() > 0,
    curEpoch < 2,
    curEpoch' = curEpoch + 1,
    payloads' = payloads,
    stored' = stored,
    versions' = versions,
    epochs' = epochs,
    anchorEpoch' = anchorEpoch,
    checkpointSeq' = checkpointSeq,
    checkpointTip' = checkpointTip,
    checkpointFold' = checkpointFold,
    tampered' = tampered,
    tamperKind' = tamperKind,
    tamperIndex' = tamperIndex,
    verifyOk' = verifyOk,
    firstBad' = firstBad,
    done' = done,
    migrated' = migrated,
    migrateEpoch' = migrateEpoch,
    migrateLen' = migrateLen,
    acked' = acked,
    synced' = synced,
  }

  // An honest re-checkpoint recomputes from the payloads, so a tamper
  // confined to the old checkpoint values is healed by rewriting them.
  // Payload, hash and epoch tampers are not healed: they live in
  // payloads, stored and epochs, which this action does not touch.
  action CheckpointStep = all {
    not(done),
    (not(tampered) or tamperKind == "checkpoint"),
    payloads.length() > 0,
    checkpointSeq' = payloads.length(),
    checkpointTip' = stored[payloads.length() - 1],
    checkpointFold' = foldStateOf(payloads),
    anchorEpoch' = curEpoch,
    payloads' = payloads,
    stored' = stored,
    versions' = versions,
    epochs' = epochs,
    curEpoch' = curEpoch,
    tampered' = if (tamperKind == "checkpoint") false else tampered,
    tamperKind' = if (tamperKind == "checkpoint") "" else tamperKind,
    tamperIndex' = if (tamperKind == "checkpoint") -1 else tamperIndex,
    verifyOk' = verifyOk,
    firstBad' = firstBad,
    done' = done,
    migrated' = migrated,
    migrateEpoch' = migrateEpoch,
    migrateLen' = migrateLen,
    acked' = acked,
    synced' = synced,
  }

  action TamperPayloadStep = {
    nondet i = oneOf(Set(0, 1, 2, 3).filter(n => n < payloads.length()))
    val orig = payloads[i]
    val forged = { order: orig.order, stage: orig.stage, kind: if (orig.kind == "Take") "HandIn" else "Take" }
    all {
      not(done),
      not(tampered),
      firstBadIndex(payloads, stored, versions, epochs, anchorEpoch) == -1,
      payloads' = payloads.slice(0, i).concat([forged]).concat(payloads.slice(i + 1, payloads.length())),
      stored' = stored,
      versions' = versions,
      epochs' = epochs,
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = true,
      tamperKind' = "payload",
      tamperIndex' = i,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  action TamperHashStep = {
    nondet i = oneOf(Set(0, 1, 2, 3).filter(n => n < stored.length()))
    all {
      not(done),
      not(tampered),
      firstBadIndex(payloads, stored, versions, epochs, anchorEpoch) == -1,
      stored' = stored.slice(0, i).concat([stored[i].concat([999])]).concat(stored.slice(i + 1, stored.length())),
      payloads' = payloads,
      versions' = versions,
      epochs' = epochs,
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = true,
      tamperKind' = "hash",
      tamperIndex' = i,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  action TamperEpochStep = {
    nondet i = oneOf(payloads.indices().filter(n => versions[n] >= 3))
    all {
      not(done),
      not(tampered),
      firstBadIndex(payloads, stored, versions, epochs, anchorEpoch) == -1,
      epochs' = epochs.slice(0, i).concat([curEpoch + 2]).concat(epochs.slice(i + 1, epochs.length())),
      payloads' = payloads,
      stored' = stored,
      versions' = versions,
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = true,
      tamperKind' = "epoch",
      tamperIndex' = i,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  action TamperCheckpointStep = {
    nondet comp = oneOf(Set("fold", "tip", "seq", "epoch"))
    all {
      not(done),
      not(tampered),
      checkpointSeq > 0,
      checkpointSeq == payloads.length(),
      firstBadIndex(payloads, stored, versions, epochs, anchorEpoch) == -1,
      comp != "epoch" or payloads.indices().exists(n => versions[n] >= 3),
      checkpointFold' = if (comp == "fold") checkpointFold.concat([999]) else checkpointFold,
      checkpointTip' = if (comp == "tip") checkpointTip.concat([999]) else checkpointTip,
      checkpointSeq' = if (comp == "seq") checkpointSeq + 1 else checkpointSeq,
      anchorEpoch' = if (comp == "epoch") anchorEpoch + 10 else anchorEpoch,
      payloads' = payloads,
      stored' = stored,
      versions' = versions,
      epochs' = epochs,
      curEpoch' = curEpoch,
      tampered' = true,
      tamperKind' = "checkpoint",
      tamperIndex' = checkpointSeq,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  // Migration re-stamps every record at the current epoch under v3.
  // It is enabled only on a clean, in-ring chain: production migration
  // first opens the engine and replays the whole journal, so a chain
  // that does not verify never reaches the rewrite. Recomputing over
  // tampered payloads would otherwise wash a tamper into a clean chain.
  action MigrateStep = all {
    not(done),
    not(tampered),
    not(migrated),
    payloads.length() > 0,
    recomputeChain(payloads, stored, versions, epochs),
    allEpochsInRing(versions, epochs, anchorEpoch),
    versions' = migratedVersions(payloads),
    epochs' = migratedEpochs(payloads, curEpoch),
    stored' = recomputeAll3(payloads, curEpoch),
    migrated' = true,
    migrateEpoch' = curEpoch,
    migrateLen' = payloads.length(),
    payloads' = payloads,
    curEpoch' = curEpoch,
    anchorEpoch' = anchorEpoch,
    checkpointSeq' = checkpointSeq,
    checkpointTip' = checkpointTip,
    checkpointFold' = checkpointFold,
    tampered' = tampered,
    tamperKind' = tamperKind,
    tamperIndex' = tamperIndex,
    verifyOk' = verifyOk,
    firstBad' = firstBad,
    done' = done,
    acked' = acked,
    synced' = synced,
  }

  action VerifyStep = {
    val chainOk = recomputeChain(payloads, stored, versions, epochs)
      and allEpochsInRing(versions, epochs, anchorEpoch)
    val stateOk = checkpointMatches(checkpointSeq, checkpointTip, checkpointFold, payloads, stored)
    all {
      not(done),
      verifyOk' = (chainOk and stateOk),
      firstBad' = firstBadIndex(payloads, stored, versions, epochs, anchorEpoch),
      done' = true,
      payloads' = payloads,
      stored' = stored,
      versions' = versions,
      epochs' = epochs,
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = synced,
    }
  }

  action StutterStep = all {
    done,
    payloads' = payloads,
    stored' = stored,
    versions' = versions,
    epochs' = epochs,
    curEpoch' = curEpoch,
    anchorEpoch' = anchorEpoch,
    checkpointSeq' = checkpointSeq,
    checkpointTip' = checkpointTip,
    checkpointFold' = checkpointFold,
    tampered' = tampered,
    tamperKind' = tamperKind,
    tamperIndex' = tamperIndex,
    verifyOk' = verifyOk,
    firstBad' = firstBad,
    done' = done,
    migrated' = migrated,
    migrateEpoch' = migrateEpoch,
    migrateLen' = migrateLen,
    acked' = acked,
    synced' = synced,
  }

  action SyncStep = all {
    not(done),
    payloads' = payloads,
    stored' = stored,
    versions' = versions,
    epochs' = epochs,
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = acked,
      synced' = payloads.length(),
  }

  action AckStep = all {
    not(done),
    synced == payloads.length(),
    payloads' = payloads,
    stored' = stored,
    versions' = versions,
    epochs' = epochs,
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = migrated,
      migrateEpoch' = migrateEpoch,
      migrateLen' = migrateLen,
      acked' = payloads.length(),
      synced' = synced,
  }

  action CrashLoseUnsyncedStep = all {
    not(done),
    not(tampered),
    payloads' = payloads.slice(0, synced),
    stored' = stored.slice(0, synced),
    versions' = versions.slice(0, synced),
    epochs' = epochs.slice(0, synced),
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = if (synced < migrateLen) false else migrated,
      migrateEpoch' = if (synced < migrateLen) -1 else migrateEpoch,
      migrateLen' = if (synced < migrateLen) 0 else migrateLen,
      acked' = acked,
      synced' = synced,
  }

  action CrashTornSyncStep = {
    nondet k = oneOf(Set(acked, acked + 1, acked + 2))
    all {
      not(done),
      not(tampered),
      k <= synced,
      payloads' = payloads.slice(0, k),
      stored' = stored.slice(0, k),
      versions' = versions.slice(0, k),
      epochs' = epochs.slice(0, k),
      curEpoch' = curEpoch,
      anchorEpoch' = anchorEpoch,
      checkpointSeq' = checkpointSeq,
      checkpointTip' = checkpointTip,
      checkpointFold' = checkpointFold,
      tampered' = tampered,
      tamperKind' = tamperKind,
      tamperIndex' = tamperIndex,
      verifyOk' = verifyOk,
      firstBad' = firstBad,
      done' = done,
      migrated' = if (k < migrateLen) false else migrated,
      migrateEpoch' = if (k < migrateLen) -1 else migrateEpoch,
      migrateLen' = if (k < migrateLen) 0 else migrateLen,
      acked' = acked,
      synced' = k,
    }
  }

  action step = any {
    AppendV2Step,
    AppendV3Step,
    RotateEpochStep,
    CheckpointStep,
    TamperPayloadStep,
    TamperHashStep,
    TamperEpochStep,
    TamperCheckpointStep,
    MigrateStep,
    VerifyStep,
    SyncStep,
    AckStep,
    CrashLoseUnsyncedStep,
    CrashTornSyncStep,
    StutterStep,
  }

  // Soundness: acceptance binds the checkpoint tip and fold and keeps
  // every v3 record inside the anchor's key ring.
  invariant checkpointBindsTipAndFold =
    (done and verifyOk implies
      checkpointMatches(checkpointSeq, checkpointTip, checkpointFold, payloads, stored))

  invariant epochAcceptedImpliesInRing =
    (done and verifyOk implies allEpochsInRing(versions, epochs, anchorEpoch))

  invariant unknownEpochFailsClosed =
    (done and payloads.indices().exists(i => versions[i] >= 3 and not(inRing(anchorEpoch, epochs[i])))
      implies not(verifyOk))

  invariant versionDispatchedRecompute =
    (done and verifyOk implies recomputeChain(payloads, stored, versions, epochs))

  // Completeness: any single tamper anywhere is detected. The first
  // bad index localizes a payload/hash/epoch tamper exactly (an
  // out-of-ring epoch counts as bad before its hash is compared,
  // matching the production check order); a checkpoint-only tamper
  // leaves the chain clean and is reported at the checkpoint instead.
  invariant tamperAlwaysDetected =
    (done and tampered implies not(verifyOk))

  invariant tamperLocalizes =
    (done and tampered and tamperKind != "checkpoint" and firstBad >= 0 implies firstBad == tamperIndex)

  // A clean chain verifies exactly when its v3 records are in the
  // anchor ring and the checkpoint triple matches: rotation without a
  // checkpoint is the one honest way to make verification fail.
  invariant cleanChainVerifies =
    (done and not(tampered) and allEpochsInRing(versions, epochs, anchorEpoch)
      and checkpointMatches(checkpointSeq, checkpointTip, checkpointFold, payloads, stored)
      implies verifyOk)

  invariant v2RecordsIgnoreEpoch =
    (done and not(tampered) and versions.indices().forall(i => versions[i] == 2)
      and checkpointMatches(checkpointSeq, checkpointTip, checkpointFold, payloads, stored)
      implies verifyOk)

  invariant migrateOnlyOnCleanChain =
    (migrated and not(tampered) and payloads.length() == migrateLen implies
      versions.indices().forall(i => versions[i] == 3) and epochs.indices().forall(i => epochs[i] == migrateEpoch)
      and stored == recomputeAll3(payloads, migrateEpoch))

  // F1 durability: an ack is only issued after its batch is synced, so
  // the acked frontier never passes the synced frontier, and no crash
  // truncation (unsynced-tail loss or torn sync) can drop an acked
  // record: both crash actions truncate at or above acked.
  invariant ackedNeverExceedsSynced = acked <= synced

  invariant ackedSurvivesCrash = acked <= payloads.length()

  invariant syncedWithinChain = synced <= payloads.length()

  run rotateWithoutCheckpointFailsTest = {
    init
      .then(AppendV3Step)
      .then(CheckpointStep)
      .then(RotateEpochStep)
      .then(AppendV3Step)
      .then(VerifyStep)
      .then(all {
        assert(
          done and not(verifyOk) and anchorEpoch == 0 and curEpoch == 1 and firstBad == 1
        ),
        payloads' = payloads,
        stored' = stored,
        versions' = versions,
        epochs' = epochs,
        curEpoch' = curEpoch,
        anchorEpoch' = anchorEpoch,
        checkpointSeq' = checkpointSeq,
        checkpointTip' = checkpointTip,
        checkpointFold' = checkpointFold,
        tampered' = tampered,
        tamperKind' = tamperKind,
        tamperIndex' = tamperIndex,
        verifyOk' = verifyOk,
        firstBad' = firstBad,
        done' = done,
        migrated' = migrated,
        migrateEpoch' = migrateEpoch,
        migrateLen' = migrateLen,
        acked' = acked,
        synced' = synced,
      })
  }

  run tamperBlocksMigrateTest = {
    init
      .then(AppendV2Step)
      .then(TamperPayloadStep)
      .then(all {
        assert(tampered and tamperKind == "payload" and not(migrated)),
        payloads' = payloads,
        stored' = stored,
        versions' = versions,
        epochs' = epochs,
        curEpoch' = curEpoch,
        anchorEpoch' = anchorEpoch,
        checkpointSeq' = checkpointSeq,
        checkpointTip' = checkpointTip,
        checkpointFold' = checkpointFold,
        tampered' = tampered,
        tamperKind' = tamperKind,
        tamperIndex' = tamperIndex,
        verifyOk' = verifyOk,
        firstBad' = firstBad,
        done' = done,
        migrated' = migrated,
        migrateEpoch' = migrateEpoch,
        migrateLen' = migrateLen,
        acked' = acked,
        synced' = synced,
      })
  }

  run crashKeepsAckedTest = {
    init
      .then(AppendV2Step)
      .then(AppendV2Step)
      .then(SyncStep)
      .then(AckStep)
      .then(AppendV2Step)
      .then(CrashLoseUnsyncedStep)
      .then(VerifyStep)
      .then(all {
        assert(done and verifyOk and acked == 2 and synced == 2 and payloads.length() == 2),
        payloads' = payloads,
        stored' = stored,
        versions' = versions,
        epochs' = epochs,
        curEpoch' = curEpoch,
        anchorEpoch' = anchorEpoch,
        checkpointSeq' = checkpointSeq,
        checkpointTip' = checkpointTip,
        checkpointFold' = checkpointFold,
        tampered' = tampered,
        tamperKind' = tamperKind,
        tamperIndex' = tamperIndex,
        verifyOk' = verifyOk,
        firstBad' = firstBad,
        done' = done,
        migrated' = migrated,
        migrateEpoch' = migrateEpoch,
        migrateLen' = migrateLen,
        acked' = acked,
        synced' = synced,
      })
  }

  run tornSyncKeepsAckedTest = {
    init
      .then(AppendV2Step)
      .then(SyncStep)
      .then(AckStep)
      .then(AppendV2Step)
      .then(CrashTornSyncStep)
      .then(VerifyStep)
      .then(all {
        assert(done and verifyOk and acked == 1 and synced == acked and payloads.length() >= acked),
        payloads' = payloads,
        stored' = stored,
        versions' = versions,
        epochs' = epochs,
        curEpoch' = curEpoch,
        anchorEpoch' = anchorEpoch,
        checkpointSeq' = checkpointSeq,
        checkpointTip' = checkpointTip,
        checkpointFold' = checkpointFold,
        tampered' = tampered,
        tamperKind' = tamperKind,
        tamperIndex' = tamperIndex,
        verifyOk' = verifyOk,
        firstBad' = firstBad,
        done' = done,
        migrated' = migrated,
        migrateEpoch' = migrateEpoch,
        migrateLen' = migrateLen,
        acked' = acked,
        synced' = synced,
      })
  }
}

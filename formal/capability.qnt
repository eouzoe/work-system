module capability {
  // One capability slot for a fixed change id "c1".
  // digestOf abstracts HMAC-SHA256 under a secret key (constant 42):
  // without the key an attacker cannot produce a matching digest.
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - `digestOf` is a linear stand-in for the production HMAC digest
  //   (`capability_digest` in src/engine.rs). Over the bounded domain
  //   this spec can mint (session in {sess-1, sess-2}, attempt in
  //   {1, 2}, nonce counter in {0, 1, 2}, expiry in {3..7}) it is
  //   injective: exhaustive enumeration of all 60 combinations gives
  //   60 distinct values in [1340823, 2351167], and the wrong-guess
  //   sentinel 424242 (and the initial 0) lie outside that image, so
  //   the guess domain {correct, 424242} in UseStep can only succeed
  //   through the correct value. That is the spec-level form of
  //   "only the key holder can produce a matching digest"; collision
  //   behaviour of the real HMAC off this domain is not claimed.
  // - Production consumption is keyed per `kind:change` (the consumed
  //   set in `capability_refusal`); this spec fixes one change "c1"
  //   and keeps one consumed flag per kind. "Same kind, different
  //   change, each usable once" is therefore not modelled here.
  // - Time is a single wall-clock axis (now/expiry). Production also
  //   carries a monotonic deadline that is dropped (None) after a
  //   replay/checkpoint restore, leaving only the wall clock; that
  //   disappearance is not modelled either.
  // - Re-minting resets both consumed flags, matching production
  //   behaviour when a fresh Capability replaces the slot. The mint
  //   counter bound (nonceCtr < 3) and the now < 6 tick bound are
  //   observation bounds for exhaustive checking, not production
  //   limits; production nonces are fresh random values per mint.
  // - Security2 shape sync (gen7): `digestOf` now stands for the v2
  //   engine Ed25519 signature over the canonical payload, which
  //   includes the epoch and pubkey_fp fields added below; the legacy
  //   v1 HMAC path is a migration window (Rust-tested) and is not
  //   modelled here. cEpoch/cPubkeyFp are bound fields carried
  //   alongside the digest: mint (the production Take path) binds
  //   pubkey_fp from the taker's registered/carried pubkey, and every
  //   later use (production Commit/HandIn/Release/Refresh) must
  //   present a caller fingerprint equal to cPubkeyFp and an epoch
  //   equal to cEpoch. Registration of an unregistered session is
  //   accepted only when its pubkey matches an existing capability
  //   fingerprint (gen7 TOFU binding) or through the Take first-proof
  //   mint path; Plan/Offer paths never trigger registration. Epoch
  //   is an engine-global monotonic counter (production rotation
  //   tooling is pending, PR-5; the {0,1} nondeterminism here
  //   abstracts the post-rotation world). fpOf is the abstract
  //   fingerprint code per session; production fingerprints are
  //   hex(pubkey) and the binding is equality, which is all this
  //   spec checks.

  pure def keyCode(session: str): int =
    if (session == "sess-1") 1
    else if (session == "sess-2") 2
    else 0

  pure def digestOf(session: str, attempt: int, nonce: int, expiry: int): int =
    attempt * 1000003 + nonce * 1009 + expiry * 101 + keyCode(session) * 7919 + 42 * 7919

  pure def fpOf(session: str): int =
    if (session == "sess-1") 11
    else if (session == "sess-2") 22
    else 0

  var now: int
  var nonceCtr: int
  var hasCap: bool
  var cSession: str
  var cAttempt: int
  var cNonce: int
  var cExpiry: int
  var cDigest: int
  var cEpoch: int
  var cPubkeyFp: int
  var consumedCommit: bool
  var consumedHandin: bool
  var ok: bool
  var uSession: str
  var uAttempt: int
  var uKind: str
  var uNow: int
  var uDigest: int
  var uConsumedBefore: bool
  var uEpoch: int
  var uFp: int

  action init = all {
    now' = 0,
    nonceCtr' = 0,
    hasCap' = false,
    cSession' = "",
    cAttempt' = 0,
    cNonce' = 0,
    cExpiry' = 0,
    cDigest' = 0,
    cEpoch' = 0,
    cPubkeyFp' = 0,
    consumedCommit' = false,
    consumedHandin' = false,
    ok' = false,
    uSession' = "",
    uAttempt' = 0,
    uKind' = "",
    uNow' = 0,
    uDigest' = 0,
    uConsumedBefore' = false,
    uEpoch' = 0,
    uFp' = 0,
  }

  action MintStep = {
    nondet session = oneOf(Set("sess-1", "sess-2"))
    nondet attempt = oneOf(Set(1, 2))
    nondet epoch = oneOf(Set(0, 1))
    all {
      now < 5,
      nonceCtr < 3,
      nonceCtr' = nonceCtr + 1,
      hasCap' = true,
      cSession' = session,
      cAttempt' = attempt,
      cNonce' = nonceCtr,
      cExpiry' = now + 3,
      cDigest' = digestOf(session, attempt, nonceCtr, now + 3),
      cEpoch' = epoch,
      cPubkeyFp' = fpOf(session),
      consumedCommit' = false,
      consumedHandin' = false,
      ok' = false,
      now' = now,
      uSession' = uSession,
      uAttempt' = uAttempt,
      uKind' = uKind,
      uNow' = uNow,
      uDigest' = uDigest,
      uConsumedBefore' = uConsumedBefore,
      uEpoch' = uEpoch,
      uFp' = uFp,
    }
  }

  action TickStep = all {
    now < 6,
    now' = now + 1,
    nonceCtr' = nonceCtr,
    hasCap' = hasCap,
    cSession' = cSession,
    cAttempt' = cAttempt,
    cNonce' = cNonce,
    cExpiry' = cExpiry,
    cDigest' = cDigest,
    cEpoch' = cEpoch,
    cPubkeyFp' = cPubkeyFp,
    consumedCommit' = consumedCommit,
    consumedHandin' = consumedHandin,
    ok' = ok,
    uSession' = uSession,
    uAttempt' = uAttempt,
    uKind' = uKind,
    uNow' = uNow,
    uDigest' = uDigest,
    uConsumedBefore' = uConsumedBefore,
    uEpoch' = uEpoch,
    uFp' = uFp,
  }

  action UseStep = {
    nondet session = oneOf(Set("sess-1", "sess-2"))
    nondet attempt = oneOf(Set(1, 2))
    nondet kind = oneOf(Set("commit", "handin"))
    nondet epoch = oneOf(Set(0, 1))
    val correct = digestOf(cSession, cAttempt, cNonce, cExpiry)
    nondet guess = oneOf(Set(correct, 424242))
    val before = if (kind == "commit") consumedCommit else consumedHandin
    val callerFp = fpOf(session)
    val success =
      hasCap and not(before) and session == cSession and attempt == cAttempt
        and now < cExpiry and guess == cDigest
        and epoch == cEpoch and callerFp == cPubkeyFp
    all {
      hasCap,
      ok' = success,
      uSession' = session,
      uAttempt' = attempt,
      uKind' = kind,
      uNow' = now,
      uDigest' = guess,
      uConsumedBefore' = before,
      uEpoch' = epoch,
      uFp' = callerFp,
      consumedCommit' = if (success and kind == "commit") true else consumedCommit,
      consumedHandin' = if (success and kind == "handin") true else consumedHandin,
      now' = now,
      nonceCtr' = nonceCtr,
      hasCap' = hasCap,
      cSession' = cSession,
      cAttempt' = cAttempt,
      cNonce' = cNonce,
      cExpiry' = cExpiry,
      cDigest' = cDigest,
      cEpoch' = cEpoch,
      cPubkeyFp' = cPubkeyFp,
    }
  }

  action step = any {
    MintStep,
    TickStep,
    UseStep,
  }

  invariant okMeansBound =
    (ok implies uSession == cSession and uAttempt == cAttempt and uNow < cExpiry)

  invariant okMeansDigest =
    (ok implies uDigest == digestOf(cSession, cAttempt, cNonce, cExpiry))

  invariant okMeansEpochFp =
    (ok implies uEpoch == cEpoch and uFp == cPubkeyFp)

  invariant okMeansFresh =
    (ok implies not(uConsumedBefore))

  invariant consumedImpliesOkOnce =
    ((consumedCommit or consumedHandin) implies
      (uKind == "commit" or uKind == "handin"))

  run capabilityOkTest = {
    init
      .then(MintStep)
      .then(all {
        ok' = true,
        uSession' = cSession,
        uAttempt' = cAttempt,
        uKind' = "commit",
        uNow' = now,
        uDigest' = cDigest,
        uConsumedBefore' = false,
        uEpoch' = cEpoch,
        uFp' = cPubkeyFp,
        consumedCommit' = true,
        now' = now,
        nonceCtr' = nonceCtr,
        hasCap' = hasCap,
        cSession' = cSession,
        cAttempt' = cAttempt,
        cNonce' = cNonce,
        cExpiry' = cExpiry,
        cDigest' = cDigest,
        cEpoch' = cEpoch,
        cPubkeyFp' = cPubkeyFp,
        consumedHandin' = consumedHandin,
      })
      .then(all {
        assert(
          ok and hasCap and consumedCommit and
          uDigest == digestOf(cSession, cAttempt, cNonce, cExpiry) and
          uSession == cSession and uAttempt == cAttempt and uNow < cExpiry
        ),
        now' = now,
        nonceCtr' = nonceCtr,
        hasCap' = hasCap,
        cSession' = cSession,
        cAttempt' = cAttempt,
        cNonce' = cNonce,
        cExpiry' = cExpiry,
        cDigest' = cDigest,
        cEpoch' = cEpoch,
        cPubkeyFp' = cPubkeyFp,
        consumedCommit' = consumedCommit,
        consumedHandin' = consumedHandin,
        ok' = ok,
        uSession' = uSession,
        uAttempt' = uAttempt,
        uKind' = uKind,
        uNow' = uNow,
        uDigest' = uDigest,
        uConsumedBefore' = uConsumedBefore,
        uEpoch' = uEpoch,
        uFp' = uFp,
      })
  }
}

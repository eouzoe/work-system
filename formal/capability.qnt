module capability {
  // One capability slot for a fixed change id "c1".
  // digestOf abstracts HMAC-SHA256 under a secret key (constant 42):
  // without the key an attacker cannot produce a matching digest.

  pure def keyCode(session: str): int =
    if (session == "sess-1") 1
    else if (session == "sess-2") 2
    else 0

  pure def digestOf(session: str, attempt: int, nonce: int, expiry: int): int =
    attempt * 1000003 + nonce * 1009 + expiry * 101 + keyCode(session) * 7919 + 42 * 7919

  var now: int
  var nonceCtr: int
  var hasCap: bool
  var cSession: str
  var cAttempt: int
  var cNonce: int
  var cExpiry: int
  var cDigest: int
  var consumedCommit: bool
  var consumedHandin: bool
  var ok: bool
  var uSession: str
  var uAttempt: int
  var uKind: str
  var uNow: int
  var uDigest: int
  var uConsumedBefore: bool

  action init = all {
    now' = 0,
    nonceCtr' = 0,
    hasCap' = false,
    cSession' = "",
    cAttempt' = 0,
    cNonce' = 0,
    cExpiry' = 0,
    cDigest' = 0,
    consumedCommit' = false,
    consumedHandin' = false,
    ok' = false,
    uSession' = "",
    uAttempt' = 0,
    uKind' = "",
    uNow' = 0,
    uDigest' = 0,
    uConsumedBefore' = false,
  }

  action MintStep = {
    nondet session = oneOf(Set("sess-1", "sess-2"))
    nondet attempt = oneOf(Set(1, 2))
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
    consumedCommit' = consumedCommit,
    consumedHandin' = consumedHandin,
    ok' = ok,
    uSession' = uSession,
    uAttempt' = uAttempt,
    uKind' = uKind,
    uNow' = uNow,
    uDigest' = uDigest,
    uConsumedBefore' = uConsumedBefore,
  }

  action UseStep = {
    nondet session = oneOf(Set("sess-1", "sess-2"))
    nondet attempt = oneOf(Set(1, 2))
    nondet kind = oneOf(Set("commit", "handin"))
    val correct = digestOf(cSession, cAttempt, cNonce, cExpiry)
    nondet guess = oneOf(Set(correct, 424242))
    val before = if (kind == "commit") consumedCommit else consumedHandin
    val success =
      hasCap and not(before) and session == cSession and attempt == cAttempt
        and now < cExpiry and guess == cDigest
    all {
      hasCap,
      ok' = success,
      uSession' = session,
      uAttempt' = attempt,
      uKind' = kind,
      uNow' = now,
      uDigest' = guess,
      uConsumedBefore' = before,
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

  invariant okMeansFresh =
    (ok implies not(uConsumedBefore))

  invariant consumedImpliesOkOnce =
    ((consumedCommit or consumedHandin) implies
      (uKind == "commit" or uKind == "handin"))
}

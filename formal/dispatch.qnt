module dispatch {
  // Command dispatch truth table.
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - This module is the single source of truth for which commands are
  //   legal from which task states. formal/transitions.json is derived
  //   from the dump below by scripts/gen_transitions_from_quint.mjs
  //   (quint run + ITF), and src/transitions.rs is derived from the JSON
  //   by scripts/gen_transitions.mjs. Hand edits to either artifact are
  //   forbidden; change this table and regenerate both.
  // - The legacy TypeScript table it replaced is kept only as a
  //   differential oracle in the predecessor repository; it can no
  //   longer veto this table.
  // - `from` lists are unordered membership sets. Row order in this
  //   file is the canonical order preserved through both generators.

  type Row = { command: str, event: str, from: List[str] }

  val STATES: List[str] = [
    "blocked",
    "ready",
    "offered",
    "taken",
    "handed_in",
    "merging",
    "done",
    "archived",
    "escalated",
  ]

  val TRANSITIONS: List[Row] = [
    { command: "OfferStage", event: "offer", from: ["ready"] },
    { command: "TakeStage", event: "take", from: ["offered"] },
    { command: "CommitChange", event: "commit", from: ["taken"] },
    { command: "HandIn", event: "done", from: ["taken"] },
    { command: "AcceptStage", event: "accept", from: ["handed_in"] },
    { command: "MergeStage", event: "merge", from: ["merging"] },
    { command: "ArchiveStage", event: "archive", from: ["done"] },
    { command: "RejectStage", event: "reject", from: ["handed_in"] },
    { command: "FailMerge", event: "merge-fail", from: ["merging"] },
    { command: "RepairStage", event: "repair", from: ["escalated"] },
    { command: "ReleaseStage", event: "release", from: ["taken", "offered"] },
    { command: "ExpireStage", event: "expire", from: ["offered", "taken"] },
    { command: "RetractStage", event: "retract", from: ["blocked", "ready"] },
  ]

  pure def memberOf(xs: List[str], s: str): bool =
    xs.foldl(false, (acc, x) => acc or x == s)

  pure def isLegal(cmd: str, s: str): bool =
    TRANSITIONS.foldl(false, (acc, t) =>
      acc or (t.command == cmd and memberOf(t.from, s)))

  pure def eventOf(cmd: str): str =
    TRANSITIONS.foldl("", (acc, t) => if (t.command == cmd) t.event else acc)

  pure def commandsFrom(s: str): List[str] =
    TRANSITIONS.foldl([], (acc, t) =>
      if (memberOf(t.from, s)) acc.concat([t.command]) else acc)

  // Dump state: init copies the tables into vars so the generator can
  // read evaluated values out of a one-step ITF trace.
  var tableDump: List[Row]
  var statesDump: List[str]

  action init = all {
    tableDump' = TRANSITIONS,
    statesDump' = STATES,
  }

  action step = all {
    tableDump' = tableDump,
    statesDump' = statesDump,
  }

  invariant dumps_match = all {
    tableDump == TRANSITIONS,
    statesDump == STATES,
  }

  run legalCasesTest = {
    init
      .then(step)
      .then(all {
        assert(
          isLegal("OfferStage", "ready") and
          not(isLegal("OfferStage", "taken")) and
          isLegal("ExpireStage", "taken") and
          isLegal("RetractStage", "blocked") and
          not(isLegal("ArchiveStage", "handed_in")) and
          eventOf("HandIn") == "done" and
          commandsFrom("merging").length() == 2
        ),
        tableDump' = tableDump,
        statesDump' = statesDump,
      })
  }
}

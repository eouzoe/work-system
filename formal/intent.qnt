module intent {
  // Intent fold truth table (mirror of tools/core/model.ts edges).
  //
  // ASSUMPTIONS (binding for the Rust implementation):
  // - The Rust intent module is a direct translation of the pure defs below:
  //   decide_* are the admission rules, evolve_* are the fold steps,
  //   EDGES is the single transition table. Hand edits that diverge
  //   from this spec are forbidden; change this file, re-verify,
  //   then regenerate the Rust table from the dump.
  // - The universe here is deliberately tiny (2 saids, 2 nodes) so
  //   TLC can exhaust it. The Rust implementation must hold for
  //   arbitrary finite inputs; that gap is covered by the fixture
  //   replay test over the full historical event log, not by TLC.
  // - Closure for cycle detection iterates twice, which is exact
  //   for a 2-node universe. Rust uses a general fixpoint.

  type Node = { id: str, kind: str, state: str, needs: List[str], said: List[str] }
  type Link = { said: str, node: str }

  val SAIDS: Set[str] = Set("s1", "s2")
  val NODE_IDS: Set[str] = Set("n1", "n2")
  val KINDS: Set[str] = Set("idea", "requirement", "decision", "correction", "question")
  val STEPS: Set[str] = Set(
    "researched", "refined", "promoted", "dropped",
    "specified", "ordered", "satisfied", "rejected",
    "recorded", "learned", "answered",
  )

  // EDGES rows: [kind, from, step, to]
  val EDGES: List[List[str]] = [
    ["idea", "open", "researched", "researched"],
    ["idea", "researched", "refined", "refined"],
    ["idea", "refined", "promoted", "promoted"],
    ["idea", "open", "dropped", "dropped"],
    ["idea", "researched", "dropped", "dropped"],
    ["idea", "refined", "dropped", "dropped"],
    ["requirement", "open", "specified", "specified"],
    ["requirement", "specified", "ordered", "ordered"],
    ["requirement", "ordered", "satisfied", "satisfied"],
    ["requirement", "open", "rejected", "rejected"],
    ["requirement", "specified", "rejected", "rejected"],
    ["requirement", "ordered", "rejected", "rejected"],
    ["decision", "open", "recorded", "recorded"],
    ["correction", "open", "learned", "learned"],
    ["question", "open", "answered", "answered"],
  ]

  pure def memberOf(xs: List[str], s: str): bool =
    xs.foldl(false, (acc, x) => acc or x == s)

  // Next state for (kind, from, step), "" when the edge does not exist.
  pure def nextState(kind: str, from: str, step: str): str =
    EDGES.foldl("", (acc, e) =>
      if (e[0] == kind and e[1] == from and e[2] == step) e[3] else acc)

  pure def isTerminal(state: str): bool =
    state == "promoted" or state == "dropped" or state == "satisfied"
      or state == "rejected" or state == "recorded" or state == "learned"
      or state == "answered"

  pure def isLegalState(kind: str, state: str): bool =
    state == "open" or EDGES.foldl(false, (acc, e) =>
      acc or (e[0] == kind and e[3] == state))

  pure def findNode(nodes: List[Node], id: str): Node =
    nodes.foldl({ id: "", kind: "", state: "", needs: [], said: [] }, (acc, n) =>
      if (n.id == id) n else acc)

  pure def hasNode(nodes: List[Node], id: str): bool =
    nodes.foldl(false, (acc, n) => acc or n.id == id)

  pure def isRequirement(nodes: List[Node], id: str): bool =
    hasNode(nodes, id) and findNode(nodes, id).kind == "requirement"

  // Two-step closure over needs edges (exact for the 2-node universe).
  pure def reach2(nodes: List[Node], seeds: List[str]): List[str] =
    seeds.foldl(seeds, (acc, id) =>
      if (hasNode(nodes, id)) acc.concat(findNode(nodes, id).needs) else acc)

  // Reachable in one or more needs steps (two steps cover the
  // 2-node universe). Zero-step reachability is not counted, so a
  // self-need is a cycle here, exactly as in the Rust fold where
  // dependsOn(from, from) is true before any edge is followed.
  pure def reaches(nodes: List[Node], from: str, target: str): bool =
    hasNode(nodes, from) and memberOf(reach2(nodes, findNode(nodes, from).needs), target)

  // ---- decide: admission rules (mirror of Rust decide_*) ----

  pure def decideClassifyOpen(nodes: List[Node], classified: List[str], said: str, node: str): bool =
    not(memberOf(classified, said)) and not(hasNode(nodes, node))

  pure def decideClassifyJoin(nodes: List[Node], classified: List[str], said: str, node: str): bool =
    not(memberOf(classified, said)) and hasNode(nodes, node)

  pure def decideClassifyNone(classified: List[str], said: str): bool =
    not(memberOf(classified, said))

  pure def decideAdvance(nodes: List[Node], node: str, step: str, target: str): bool =
    hasNode(nodes, node)
      and nextState(findNode(nodes, node).kind, findNode(nodes, node).state, step) != ""
      and (step != "promoted" or isRequirement(nodes, target))

  pure def decideNeeds(nodes: List[Node], node: str, on: str): bool =
    hasNode(nodes, node) and hasNode(nodes, on)
      and not(on == node or reaches(nodes, on, node))

  // ---- evolve: fold steps ----

  pure def evolveOpen(nodes: List[Node], node: str, kind: str, said: str): List[Node] =
    nodes.concat([{ id: node, kind: kind, state: "open", needs: [], said: [said] }])

  pure def evolveJoin(nodes: List[Node], node: str, said: str): List[Node] =
    nodes.foldl([], (acc, n) =>
      if (n.id == node) acc.concat([{ id: n.id, kind: n.kind, state: n.state, needs: n.needs, said: n.said.concat([said]) }])
      else acc.concat([n]))

  pure def evolveAdvance(nodes: List[Node], node: str, step: str): List[Node] =
    nodes.foldl([], (acc, n) =>
      if (n.id == node) acc.concat([{ id: n.id, kind: n.kind,
        state: nextState(n.kind, n.state, step), needs: n.needs, said: n.said }])
      else acc.concat([n]))

  pure def evolveNeeds(nodes: List[Node], node: str, on: str): List[Node] =
    nodes.foldl([], (acc, n) =>
      if (n.id == node) acc.concat([{ id: n.id, kind: n.kind, state: n.state,
        needs: if (memberOf(n.needs, on)) n.needs else n.needs.concat([on]), said: n.said }])
      else acc.concat([n]))

  var nodes: List[Node]
  var classified: List[str]
  var links: List[Link]

  action init = all {
    nodes' = [],
    classified' = [],
    links' = [],
  }

  action ClassifyOpenStep = {
    nondet said = oneOf(SAIDS)
    nondet node = oneOf(NODE_IDS)
    nondet kind = oneOf(KINDS)
    all {
      decideClassifyOpen(nodes, classified, said, node),
      nodes' = evolveOpen(nodes, node, kind, said),
      classified' = classified.concat([said]),
      links' = links.concat([{ said: said, node: node }]),
    }
  }

  action ClassifyJoinStep = {
    nondet said = oneOf(SAIDS)
    nondet node = oneOf(NODE_IDS)
    all {
      decideClassifyJoin(nodes, classified, said, node),
      nodes' = evolveJoin(nodes, node, said),
      classified' = classified.concat([said]),
      links' = links.concat([{ said: said, node: node }]),
    }
  }

  action ClassifyNoneStep = {
    nondet said = oneOf(SAIDS)
    all {
      decideClassifyNone(classified, said),
      nodes' = nodes,
      classified' = classified.concat([said]),
      links' = links,
    }
  }

  action AdvanceStep = {
    nondet node = oneOf(NODE_IDS)
    nondet stepName = oneOf(STEPS)
    nondet target = oneOf(NODE_IDS)
    all {
      decideAdvance(nodes, node, stepName, target),
      nodes' = evolveAdvance(nodes, node, stepName),
      classified' = classified,
      links' = links,
    }
  }

  action NeedsStep = {
    nondet node = oneOf(NODE_IDS)
    nondet on = oneOf(NODE_IDS)
    all {
      decideNeeds(nodes, node, on),
      nodes' = evolveNeeds(nodes, node, on),
      classified' = classified,
      links' = links,
    }
  }

  action step = any {
    ClassifyOpenStep,
    ClassifyJoinStep,
    ClassifyNoneStep,
    AdvanceStep,
    NeedsStep,
  }

  invariant legalStates =
    nodes.foldl(true, (acc, n) => acc and isLegalState(n.kind, n.state))

  invariant linkedNodesExist =
    links.foldl(true, (acc, l) => acc and hasNode(nodes, l.node))

  invariant needsExist =
    nodes.foldl(true, (acc, n) =>
      acc and n.needs.foldl(true, (a, m) => a and hasNode(nodes, m)))

  invariant needsAcyclic =
    nodes.foldl(true, (acc, n) => acc and not(reaches(nodes, n.id, n.id)))

  invariant everyNodeHasSaid =
    nodes.foldl(true, (acc, n) => acc and n.said.length() > 0)

  invariant classifiedUnique =
    classified.length() == classified.foldl(Set(), (acc, s) => acc.union(Set(s))).size()
}

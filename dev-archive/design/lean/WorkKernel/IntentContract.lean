import Init

/-!
Intent → Task Contract compiler core (MVP-0 formal spec, draft).

Formalizes the result contract of the intent-to-task-contract compiler:
- Raw contract types are closed structures (intent, requirements, acceptance, tasks).
- `check : RawContract → Bool` is the type checker (fail-closed).
- Soundness: check succeeds ⇒ source traceability, no unresolved ambiguity,
  every requirement has at least one executable acceptance, ids unique,
  task refs exist, dependency graph acyclic.

Hash/CA identity is abstract (`Cid := Nat`, opaque). Collision resistance is a
host TCB assumption, not modelled here. JSON parsing/serde is Rust-side and
bound to this IR by conformance vectors/tests.
-/

namespace WorkKernel.IntentContract

abbrev Cid := Nat
abbrev Id := Nat

inductive AcKind where
  | command (run : String)
  | manual (why : String)
  deriving DecidableEq, Repr

structure Acceptance where
  aid : Id
  kind : AcKind
  desc : String
  deriving DecidableEq, Repr

structure Requirement where
  rid : Id
  statement : String
  sources : List Cid
  acceptanceIds : List Id
  deriving DecidableEq, Repr

structure Intent where
  iid : Id
  sources : List Cid
  statement : String
  ambiguities : List String
  confirmed : Bool
  deriving DecidableEq, Repr

structure Task where
  tid : Id
  intentId : Id
  requirementIds : List Id
  acceptanceIds : List Id
  deps : List Id
  deriving DecidableEq, Repr

structure RawContract where
  intent : Intent
  reqs : List Requirement
  accs : List Acceptance
  tasks : List Task
  deriving DecidableEq, Repr

def countId (x : Id) : List Id → Nat
  | [] => 0
  | y :: ys => (if x = y then 1 else 0) + countId x ys

def noDup (xs : List Id) : Bool := xs.all (fun x => countId x xs == 1)

def findAcc? : List Acceptance → Id → Option Acceptance
  | [], _ => none
  | a :: as, aid => if a.aid = aid then some a else findAcc? as aid

def findReq? : List Requirement → Id → Option Requirement
  | [], _ => none
  | r :: rs, rid => if r.rid = rid then some r else findReq? rs rid

def findTask? : List Task → Id → Option Task
  | [], _ => none
  | t :: ts, tid => if t.tid = tid then some t else findTask? ts tid

/-- Whitespace = Unicode White_Space property (pinned set, mirrors
Rust `char::is_whitespace` / `str::trim`): TAB..CR, SPACE, NEL, NBSP,
ogham space, en/em spaces, line/paragraph separator, narrow NBSP,
medium mathematical space, ideographic space. -/
def isSpaceCp (n : Nat) : Bool :=
  (n == 9) || (n == 10) || (n == 11) || (n == 12) || (n == 13) ||
  (n == 32) || (n == 133) || (n == 160) || (n == 5760) ||
  (8192 <= n && n <= 8202) ||
  (n == 8232) || (n == 8233) || (n == 8239) || (n == 8287) || (n == 12288)

def executable : AcKind → Bool
  | .command run => run.toList.any (fun c => !isSpaceCp c.val.toNat)
  | .manual _ => false

def accExecutable (accs : List Acceptance) (aid : Id) : Bool :=
  match findAcc? accs aid with
  | some a => executable a.kind
  | none => false

def reqOk (c : RawContract) (r : Requirement) : Bool :=
  (r.sources.length > 0) &&
  r.acceptanceIds.all (fun aid => (findAcc? c.accs aid).isSome) &&
  r.acceptanceIds.any (fun aid => accExecutable c.accs aid)

def taskOk (c : RawContract) (t : Task) : Bool :=
  (t.intentId = c.intent.iid) &&
  (t.requirementIds.length > 0) &&
  t.requirementIds.all (fun rid => (findReq? c.reqs rid).isSome) &&
  t.acceptanceIds.all (fun aid => (findAcc? c.accs aid).isSome) &&
  t.deps.all (fun d => (findTask? c.tasks d).isSome)

def reaches (tasks : List Task) (fuel : Nat) (target : Id) (curr : Id) : Bool :=
  match fuel with
  | 0 => false
  | n + 1 =>
    match findTask? tasks curr with
    | none => false
    | some t => t.deps.any (fun d => d = target || reaches tasks n target d)

def acyclic (tasks : List Task) : Bool :=
  tasks.all (fun t => !(t.deps.any (fun d => reaches tasks (tasks.length + 1) t.tid d)))

def check (c : RawContract) : Bool :=
  c.intent.confirmed &&
  c.intent.ambiguities.isEmpty &&
  (c.intent.sources.length > 0) &&
  (c.reqs.length > 0) &&
  (c.tasks.length > 0) &&
  noDup (c.reqs.map (·.rid)) &&
  noDup (c.accs.map (·.aid)) &&
  noDup (c.tasks.map (·.tid)) &&
  c.reqs.all (reqOk c) &&
  c.tasks.all (taskOk c) &&
  acyclic c.tasks

/-! Soundness theorems extracted from `check c = true`. -/

private theorem band_left {a b : Bool} (h : (a && b) = true) : a = true := by
  cases a <;> cases b <;> simp_all

private theorem band_right {a b : Bool} (h : (a && b) = true) : b = true := by
  cases a <;> cases b <;> simp_all

theorem check_confirmed (c : RawContract) (h : check c = true) : c.intent.confirmed = true := by
  unfold check at h
  exact band_left (band_left (band_left (band_left (band_left (band_left (band_left (band_left (band_left (band_left (h))))))))))

theorem check_no_ambiguity (c : RawContract) (h : check c = true) : c.intent.ambiguities.isEmpty = true := by
  unfold check at h
  exact band_right (band_left (band_left (band_left (band_left (band_left (band_left (band_left (band_left (band_left (h))))))))))

theorem check_intent_has_source (c : RawContract) (h : check c = true) : c.intent.sources.length > 0 := by
  unfold check at h
  have hx : decide (c.intent.sources.length > 0) = true := band_right (band_left (band_left (band_left (band_left (band_left (band_left (band_left (band_left (h)))))))))
  simpa using hx

theorem check_has_requirements (c : RawContract) (h : check c = true) : c.reqs.length > 0 := by
  unfold check at h
  have hx : decide (c.reqs.length > 0) = true := band_right (band_left (band_left (band_left (band_left (band_left (band_left (band_left (h))))))))
  simpa using hx

theorem check_has_tasks (c : RawContract) (h : check c = true) : c.tasks.length > 0 := by
  unfold check at h
  have hx : decide (c.tasks.length > 0) = true := band_right (band_left (band_left (band_left (band_left (band_left (band_left (h)))))))
  simpa using hx

theorem check_no_dup_reqs (c : RawContract) (h : check c = true) : noDup (c.reqs.map (·.rid)) = true := by
  unfold check at h
  exact band_right (band_left (band_left (band_left (band_left (band_left (h))))))

theorem check_no_dup_accs (c : RawContract) (h : check c = true) : noDup (c.accs.map (·.aid)) = true := by
  unfold check at h
  exact band_right (band_left (band_left (band_left (band_left (h)))))

theorem check_no_dup_tasks (c : RawContract) (h : check c = true) : noDup (c.tasks.map (·.tid)) = true := by
  unfold check at h
  exact band_right (band_left (band_left (band_left (h))))

theorem check_reqs_ok (c : RawContract) (h : check c = true) : c.reqs.all (reqOk c) = true := by
  unfold check at h
  exact band_right (band_left (band_left (h)))

theorem check_tasks_ok (c : RawContract) (h : check c = true) : c.tasks.all (taskOk c) = true := by
  unfold check at h
  exact band_right (band_left (h))

theorem check_acyclic (c : RawContract) (h : check c = true) : acyclic c.tasks = true := by
  unfold check at h
  exact band_right (h)

/-! Concrete negative controls: each bad contract fails `check`. -/

def okAcc : Acceptance := { aid := 1, kind := .command "cargo test", desc := "tests pass" }
def okReq : Requirement := { rid := 1, statement := "do the thing", sources := [100], acceptanceIds := [1] }
def okIntent : Intent := { iid := 1, sources := [100], statement := "goal", ambiguities := [], confirmed := true }
def okTask : Task := { tid := 1, intentId := 1, requirementIds := [1], acceptanceIds := [1], deps := [] }
def okContract : RawContract := { intent := okIntent, reqs := [okReq], accs := [okAcc], tasks := [okTask] }

theorem ok_contract_passes : check okContract = true := by decide

theorem unconfirmed_rejected :
    check { okContract with intent := { okIntent with confirmed := false } } = false := by decide

theorem ambiguous_rejected :
    check { okContract with intent := { okIntent with ambiguities := ["who?"] } } = false := by decide

theorem req_without_source_rejected :
    check { okContract with reqs := [{ okReq with sources := [] }] } = false := by decide

theorem req_without_acceptance_rejected :
    check { okContract with reqs := [{ okReq with acceptanceIds := [] }], accs := [] } = false := by decide

theorem manual_only_rejected :
    check { okContract with accs := [{ okAcc with kind := .manual "trust me" }] } = false := by decide

theorem unknown_acceptance_rejected :
    check { okContract with tasks := [{ okTask with acceptanceIds := [99] }] } = false := by decide

theorem unknown_requirement_rejected :
    check { okContract with tasks := [{ okTask with requirementIds := [99] }] } = false := by decide

theorem task_wrong_intent_rejected :
    check { okContract with tasks := [{ okTask with intentId := 2 }] } = false := by decide

theorem dup_req_id_rejected :
    check { okContract with reqs := [okReq, okReq] } = false := by decide

theorem self_dep_rejected :
    check { okContract with tasks := [{ okTask with deps := [1] }] } = false := by decide

theorem two_cycle_rejected :
    check { okContract with
            tasks := [{ okTask with deps := [2] }, { okTask with tid := 2, deps := [1] }] } = false := by decide

theorem unknown_dep_rejected :
    check { okContract with tasks := [{ okTask with deps := [7] }] } = false := by decide

theorem three_cycle_rejected :
    check { okContract with
            tasks := [
              { okTask with deps := [2] },
              { okTask with tid := 2, deps := [3] },
              { okTask with tid := 3, deps := [1] }
            ] } = false := by decide

/-- Acyclic chain (1 depends on 2, 2 has no deps) passes. -/
theorem chain_acyclic_passes :
    check { okContract with
            tasks := [
              { okTask with deps := [2] },
              { okTask with tid := 2, deps := [] }
            ] } = true := by decide

/-! ## Run / Evidence / Verdict (T2)

Runtime model pinned by the evidence JSON schema
`intent-contract/evidence-v0` (see `vectors/evidence-example.json`):
each entry records one executed command acceptance: the exact `run`
string, its `exitCode`, captured `output`, and `outputDigest` binding
the output. The digest here is a model placeholder (host TCB); the
Rust mirror binds output with real SHA-256 and recomputes it at
verdict time. `duration` is informational only and not modelled.

`verdict` accepts iff the contract passes `check` AND every required
command acceptance has exactly one good evidence entry AND every
entry is good and belongs to a required command. Missing, duplicate,
tampered (digest/run mismatch), partial, failing-exit, unknown-aid
evidence, and manual-only contracts all reject (fail-closed).
Required means all executable command acceptances in the contract
(including ones no req/task references; whitespace-only runs are
not executable, hence not required).

Threat model / TCB: `verdict` proves evidence is internally
consistent with the contract (run string, exit code, digest of the
recorded output). It does NOT prove the command really executed:
a self-consistent fabricated bundle (correct run, exit 0, matching
digest) is accepted by this model. Honest runner execution is a
host TCB assumption, exactly like the abstract digest. Tampering
that breaks self-consistency (any single field of run/exit/output/
digest changed alone breaks `entryGood`) is rejected. -/

structure EvidenceEntry where
  aid : Id
  run : String
  exitCode : Int
  output : String
  outputDigest : Nat
  deriving DecidableEq, Repr

structure EvidenceBundle where
  schema : String
  entries : List EvidenceEntry
  deriving DecidableEq, Repr

/-- Model digest (placeholder; Rust uses SHA-256). -/
def digestOf (s : String) : Nat :=
  s.toList.foldl (fun acc c => acc * 31 + c.val.toNat) 0

def requiredCommands (c : RawContract) : List Id :=
  (c.accs.filter fun a => executable a.kind).map (·.aid)

def entryFor (ev : EvidenceBundle) (aid : Id) : List EvidenceEntry :=
  ev.entries.filter (fun e => e.aid == aid)

def entryGood (c : RawContract) (e : EvidenceEntry) : Bool :=
  match findAcc? c.accs e.aid with
  | some a => match a.kind with
    | .command run => (run == e.run) && (e.exitCode == 0) &&
        (e.outputDigest == digestOf e.output)
    | .manual _ => false
  | none => false

def evidenceOk (c : RawContract) (ev : EvidenceBundle) : Bool :=
  (ev.schema == "intent-contract/evidence-v0") &&
  (requiredCommands c).length > 0 &&
  (requiredCommands c).all (fun aid =>
    (entryFor ev aid).length == 1 &&
    (entryFor ev aid).all (entryGood c)) &&
  ev.entries.all (fun e => (requiredCommands c).contains e.aid)

inductive Verdict where
  | accept
  | reject
  deriving DecidableEq, Repr

def verdict (c : RawContract) (ev : EvidenceBundle) : Verdict :=
  if check c && evidenceOk c ev then .accept else .reject

theorem verdict_eq_accept_iff {c : RawContract} {ev : EvidenceBundle} :
    verdict c ev = .accept ↔ check c = true ∧ evidenceOk c ev = true := by
  unfold verdict
  constructor
  · intro h
    by_cases hc : (check c && evidenceOk c ev) = true
    · exact ⟨band_left hc, band_right hc⟩
    · simp [hc] at h
  · intro h
    simp [h.1, h.2]

theorem verdict_accept_entries_good {c : RawContract} {ev : EvidenceBundle}
    (h : verdict c ev = .accept) :
    ∀ e ∈ ev.entries, entryGood c e = true ∧ e.aid ∈ requiredCommands c := by
  intro e he
  have hok := (verdict_eq_accept_iff.mp h).2
  unfold evidenceOk at hok
  have hreq := band_right (band_left hok)
  have hmem := band_right hok
  have hcontains : (requiredCommands c).contains e.aid = true :=
    List.all_eq_true.mp hmem e he
  have haid : e.aid ∈ requiredCommands c := by
    simpa using hcontains
  refine ⟨?_, haid⟩
  have hall := List.all_eq_true.mp hreq e.aid haid
  have hgood := List.all_eq_true.mp (band_right hall)
  apply hgood
  simp [entryFor, he]

theorem verdict_accept_each_required_has_evidence {c : RawContract}
    {ev : EvidenceBundle} (h : verdict c ev = .accept) :
    ∀ aid ∈ requiredCommands c,
      ∃ e ∈ ev.entries, e.aid = aid ∧ entryGood c e = true := by
  intro aid haid
  have hok := (verdict_eq_accept_iff.mp h).2
  unfold evidenceOk at hok
  have hreq := band_right (band_left hok)
  have hall := List.all_eq_true.mp hreq aid haid
  have hlen : (entryFor ev aid).length = 1 := by
    have := band_left hall
    simpa using this
  obtain ⟨e, he_mem⟩ : ∃ e, e ∈ entryFor ev aid := by
    cases hlist : entryFor ev aid with
    | nil => simp [hlist] at hlen
    | cons e es => exact ⟨e, by simp⟩
  have he_good : entryGood c e = true :=
    List.all_eq_true.mp (band_right hall) e he_mem
  rw [entryFor, List.mem_filter] at he_mem
  exact ⟨e, he_mem.1, by simpa using he_mem.2, he_good⟩

theorem verdict_reject_of_missing {c : RawContract} {ev : EvidenceBundle}
    {aid : Id} (haid : aid ∈ requiredCommands c)
    (hmiss : ∀ e ∈ ev.entries, e.aid ≠ aid) :
    verdict c ev ≠ .accept := by
  intro h
  obtain ⟨e, he, he_aid, _⟩ :=
    verdict_accept_each_required_has_evidence h aid haid
  exact hmiss e he he_aid

/-- Concrete controls: one good bundle, then each failure mode. -/
def evAcc2 : Acceptance := { aid := 2, kind := .command "echo ok", desc := "second" }
def evContract : RawContract :=
  { okContract with
    accs := [okAcc, evAcc2],
    reqs := [{ okReq with acceptanceIds := [1, 2] }],
    tasks := [{ okTask with acceptanceIds := [1, 2] }] }

def goodEv1 : EvidenceEntry :=
  { aid := 1, run := "cargo test", exitCode := 0, output := "ok\n",
    outputDigest := digestOf "ok\n" }
def goodEv2 : EvidenceEntry :=
  { aid := 2, run := "echo ok", exitCode := 0, output := "ok\n",
    outputDigest := digestOf "ok\n" }

theorem verdict_happy_accepts :
    verdict evContract { schema := "intent-contract/evidence-v0", entries := [goodEv1, goodEv2] } = .accept := by decide

theorem verdict_missing_evidence_rejects :
    verdict evContract { schema := "intent-contract/evidence-v0", entries := [goodEv1] } = .reject := by decide

theorem verdict_empty_evidence_rejects :
    verdict evContract { schema := "intent-contract/evidence-v0", entries := [] } = .reject := by decide

theorem verdict_tampered_digest_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v0", entries := [{ goodEv1 with outputDigest := digestOf "ok\n" + 1 }, goodEv2] }
      = .reject := by decide

theorem verdict_tampered_output_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v0", entries := [{ goodEv1 with output := "forged\n" }, goodEv2] }
      = .reject := by decide

theorem verdict_run_mismatch_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v0", entries := [{ goodEv1 with run := "true" }, goodEv2] }
      = .reject := by decide

theorem verdict_partial_exit_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v0", entries := [goodEv1, { goodEv2 with exitCode := 1 }] }
      = .reject := by decide

theorem verdict_duplicate_evidence_rejects :
    verdict evContract { schema := "intent-contract/evidence-v0", entries := [goodEv1, goodEv1, goodEv2] }
      = .reject := by decide

theorem verdict_unknown_aid_entry_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v0", entries := [goodEv1, goodEv2, { goodEv1 with aid := 99 }] }
      = .reject := by decide

theorem verdict_manual_only_rejects :
    verdict { okContract with accs := [{ okAcc with kind := .manual "trust me" }] }
      { schema := "intent-contract/evidence-v0", entries := [] } = .reject := by decide

theorem verdict_duplicate_aid_entry_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v0", entries := [goodEv1, goodEv2, { goodEv1 with aid := 2, run := "manual" }] }
      = .reject := by decide

/-- General form: any evidence entry whose aid is not required
rejects (covers unknown aids and manual-aid entries). Duplicate
rejection is covered generally by
`verdict_accept_each_required_has_evidence` (accept implies exactly
one entry per required aid). -/
theorem verdict_reject_of_unknown_aid {c : RawContract} {ev : EvidenceBundle}
    (hbad : ∃ e ∈ ev.entries, e.aid ∉ requiredCommands c) :
    verdict c ev ≠ .accept := by
  intro h
  obtain ⟨e, he, hnotreq⟩ := hbad
  exact hnotreq (verdict_accept_entries_good h e he).2

def manualAcc2 : Acceptance := { aid := 2, kind := .manual "looks fine", desc := "manual" }
def mixedContract : RawContract :=
  { okContract with
    accs := [okAcc, manualAcc2],
    reqs := [{ okReq with acceptanceIds := [1, 2] }],
    tasks := [{ okTask with acceptanceIds := [1, 2] }] }

theorem verdict_manual_aid_evidence_rejects :
    verdict mixedContract
      { schema := "intent-contract/evidence-v0",
        entries := [goodEv1, { goodEv2 with run := "echo manual-ok" }] }
      = .reject := by decide

theorem verdict_wrong_schema_rejects :
    verdict evContract
      { schema := "intent-contract/evidence-v9", entries := [goodEv1, goodEv2] }
      = .reject := by decide

theorem empty_run_not_executable :
    executable (.command "   ") = false := by decide

theorem fullwidth_space_run_not_executable :
    executable (.command "　") = false := by decide

theorem nonempty_run_executable :
    executable (.command " x ") = true := by decide

end WorkKernel.IntentContract

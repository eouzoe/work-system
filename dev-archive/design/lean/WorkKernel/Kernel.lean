namespace WorkKernel

/-!
Kernel specification v1 (single closed transition system slice).

Scope: kernel-only. Outside-kernel concerns (service/orchestration, shells, UI,
audit intake subsystem, business logic, agents) are intentionally NOT modelled
here and get no Lean coverage claim.

This file replaces v0's open state/command construction with:
- a closed RawCommand inductive;
- an executable validator `validate : KernelState → RawCommand → Option KernelState`;
- a Reachable inductive relation starting from `initialState`;
- obligation lifecycle operations (verify/waive/withdraw/supersede);
- a fixed role registry checked by validator (no self-claimed Actor role);
- proof-checked negative properties for archive and acceptance.
-/

/-- Roles in the kernel authorization matrix. -/
inductive Role where
  | admin
  | planner
  | engineer
  | verifier
  deriving DecidableEq, Repr

/-- Registry is the authority for actor roles; commands only carry actor IDs. -/
structure Registry where
  roles : List (Nat × Role)
  deriving DecidableEq, Repr

def Registry.hasRole (r : Registry) (id : Nat) (role : Role) : Bool :=
  r.roles.any (fun entry => entry.1 == id && entry.2 == role)

/-- Obligation lifecycle. Closed states carry evidence/reason IDs; open is the
only blocking state. -/
inductive ObligationState where
  | open
  | verified (evidence : Nat)
  | waived (reason : Nat)
  | withdrawn (reason : Nat)
  | superseded (reason : Nat)
  deriving DecidableEq, Repr

structure Obligation where
  id : Nat
  state : ObligationState
  deriving DecidableEq, Repr

def Obligation.isClosed (o : Obligation) : Bool :=
  match o.state with
  | .open => false
  | .verified _ => true
  | .waived _ => true
  | .withdrawn _ => true
  | .superseded _ => true

/-- Stage state. `accepted` stores the proof that acceptor ≠ owner. -/
inductive StageState where
  | blocked
  | ready
  | offered (to : Nat)
  | taken (owner : Nat)
  | handedIn (owner : Nat)
  | accepted (owner acceptor : Nat) (h : owner ≠ acceptor)
  | merged
  | archived
  | escalated (owner : Option Nat)

/-- Events are recorded in append-only log; one event per successful validate. -/
inductive Event where
  | offer (actor to : Nat)
  | take (actor : Nat)
  | commit (actor : Nat)
  | handIn (actor : Nat)
  | accept (actor owner : Nat)
  | merge (actor : Nat)
  | archive (actor : Nat)
  | reject (actor : Nat)
  | verifyObligation (actor evidence : Nat)
  | waiveObligation (actor reason : Nat)
  | withdrawObligation (actor reason : Nat)
  | supersedeObligation (actor reason : Nat)
  deriving DecidableEq, Repr

structure KernelState where
  registry : Registry
  orderId : Nat
  stage : StageState
  obligation : Obligation
  log : List Event

/-- Closed set of raw operation kinds. There are no other operations. -/
inductive RawCommand where
  | offer (actor to : Nat)
  | take (actor : Nat)
  | commit (actor : Nat)
  | handIn (actor : Nat)
  | accept (actor : Nat)
  | merge (actor : Nat)
  | archive (actor : Nat)
  | reject (actor : Nat)
  | verifyObligation (actor evidence : Nat)
  | waiveObligation (actor reason : Nat)
  | withdrawObligation (actor reason : Nat)
  | supersedeObligation (actor reason : Nat)
  deriving DecidableEq, Repr

/-- Total initial state for a registry/order; obligation starts open, stage ready. -/
def initialState (r : Registry) (oid obId : Nat) : KernelState :=
  { registry := r
    orderId := oid
    stage := StageState.ready
    obligation := { id := obId, state := .open }
    log := [] }

/-- Executable validator. Only operations that pass preconditions return Some. -/
def validate (s : KernelState) : RawCommand → Option KernelState
  | .offer actor to =>
      if s.registry.hasRole actor Role.planner &&
          s.registry.hasRole to Role.engineer &&
          (match s.stage with | .ready => true | _ => false) then
        some { s with
          stage := StageState.offered to
          log := s.log ++ [Event.offer actor to] }
      else none
  | .take actor =>
      if !s.registry.hasRole actor Role.engineer then none else
        match s.stage with
        | .offered to =>
            if to == actor then
              some { s with
                stage := StageState.taken actor
                log := s.log ++ [Event.take actor] }
            else none
        | _ => none
  | .commit actor =>
      if !s.registry.hasRole actor Role.engineer then none else
        match s.stage with
        | .taken owner =>
            if owner == actor then
              some { s with log := s.log ++ [Event.commit actor] }
            else none
        | _ => none
  | .handIn actor =>
      if !s.registry.hasRole actor Role.engineer then none else
        match s.stage with
        | .taken owner =>
            if owner == actor then
              some { s with
                stage := StageState.handedIn actor
                log := s.log ++ [Event.handIn actor] }
            else none
        | _ => none
  | .accept actor =>
      if !s.registry.hasRole actor Role.verifier then none else
        match s.stage with
        | .handedIn owner =>
            if hEq : owner = actor then none
            else
              some { s with
                stage := StageState.accepted owner actor hEq
                log := s.log ++ [Event.accept actor owner] }
        | _ => none
  | .merge actor =>
      if !s.registry.hasRole actor Role.verifier then none else
        match s.stage with
        | .accepted _ acceptor _ =>
            if acceptor == actor then
              some { s with
                stage := StageState.merged
                log := s.log ++ [Event.merge actor] }
            else none
        | _ => none
  | .archive actor =>
      if !(s.registry.hasRole actor Role.verifier || s.registry.hasRole actor Role.admin) then none
      else
        match s.stage with
        | .merged =>
            if s.obligation.isClosed then
              some { s with
                stage := StageState.archived
                log := s.log ++ [Event.archive actor] }
            else none
        | _ => none
  | .reject actor =>
      if !s.registry.hasRole actor Role.verifier then none else
        match s.stage with
        | .handedIn owner =>
            if actor == owner then none
            else
              some { s with
                stage := StageState.ready
                log := s.log ++ [Event.reject actor] }
        | _ => none
  | .verifyObligation actor evidence =>
      if !s.registry.hasRole actor Role.verifier then none
      else if evidence == 0 then none
      else
        match s.obligation.state with
        | .open =>
            let ob := { s.obligation with state := .verified evidence }
            some { s with
              obligation := ob
              log := s.log ++ [Event.verifyObligation actor evidence] }
        | _ => none
  | .waiveObligation actor reason =>
      if !(s.registry.hasRole actor Role.verifier || s.registry.hasRole actor Role.admin) then none
      else if reason == 0 then none
      else
        match s.obligation.state with
        | .open =>
            let ob := { s.obligation with state := .waived reason }
            some { s with
              obligation := ob
              log := s.log ++ [Event.waiveObligation actor reason] }
        | _ => none
  | .withdrawObligation actor reason =>
      if !(s.registry.hasRole actor Role.planner || s.registry.hasRole actor Role.admin) then none
      else if reason == 0 then none
      else
        match s.obligation.state with
        | .open =>
            let ob := { s.obligation with state := .withdrawn reason }
            some { s with
              obligation := ob
              log := s.log ++ [Event.withdrawObligation actor reason] }
        | _ => none
  | .supersedeObligation actor reason =>
      if !(s.registry.hasRole actor Role.verifier || s.registry.hasRole actor Role.admin) then none
      else if reason == 0 then none
      else
        match s.obligation.state with
        | .open =>
            let ob := { s.obligation with state := .superseded reason }
            some { s with
              obligation := ob
              log := s.log ++ [Event.supersedeObligation actor reason] }
        | _ => none

/-- Reachability is the only authority for talking about kernel states. -/
inductive Reachable (init : KernelState) : KernelState → Prop where
  | init : Reachable init init
  | step {s s' : KernelState} {op : RawCommand}
      (hr : Reachable init s) (hv : validate s op = some s') : Reachable init s'

/-- Every successful validation extends the log by append-only prefix. -/
theorem validate_log_prefix (s : KernelState) (op : RawCommand) (s' : KernelState)
    (hv : validate s op = some s') : s.log <+: s'.log := by
  cases op <;> simp [validate] at hv <;> repeat' split at hv
  all_goals
    (try (repeat' (rcases hv with ⟨_, hv⟩))) <;>
    (try (rw [Option.some.injEq] at hv)) <;>
    (try (rcases hv with rfl)) <;>
    (try (simp at hv)) <;>
    simp_all [List.prefix_append]

/-- All reachable states preserve the initial log prefix. -/
theorem reachable_log_prefix {init s : KernelState} (hr : Reachable init s) :
    init.log <+: s.log := by
  induction hr with
  | init => exact List.prefix_refl _
  | @step s s' op _ hv ih =>
      exact List.IsPrefix.trans ih (validate_log_prefix s op s' hv)

/-- All reachable states preserve the immutable registry. -/
theorem reachable_registry {init s : KernelState} (hr : Reachable init s) :
    s.registry = init.registry := by
  induction hr with
  | init => rfl
  | @step s s' op _ hv ih =>
      cases op <;> simp [validate] at hv <;> repeat' split at hv
      all_goals
        (try (repeat' (rcases hv with ⟨_, hv⟩))) <;>
        (try (rw [Option.some.injEq] at hv)) <;>
        (try (rcases hv with rfl)) <;>
        (try (simp at hv)) <;>
        simp_all

/-- A reachable archived state must have a closed obligation. -/
theorem reachable_archived_closed {init s : KernelState} (hr : Reachable init s)
    (hInit : init.stage ≠ StageState.archived)
    (hArch : s.stage = StageState.archived) : s.obligation.isClosed = true := by
  induction hr with
  | init =>
      exact False.elim (hInit hArch)
  | @step s s' op hr' hv ih =>
      cases op <;> simp [validate] at hv <;> repeat' split at hv
      all_goals
        (try (repeat' (rcases hv with ⟨_, hv⟩))) <;>
        (try (rw [Option.some.injEq] at hv)) <;>
        (try (rcases hv with rfl)) <;>
        (try (simp at hv)) <;>
        simp_all [Obligation.isClosed]

/-- Negative check: an open obligation can never be archived. -/
private def demoRegistry : Registry :=
  { roles := [(1, Role.planner), (2, Role.verifier), (3, Role.engineer)] }

private def openMergedState : KernelState :=
  { registry := demoRegistry
    orderId := 1
    stage := StageState.merged
    obligation := { id := 1, state := .open }
    log := [] }

example : validate openMergedState (.archive 2) = none := by
  simp [validate, openMergedState, demoRegistry, Registry.hasRole, Obligation.isClosed]

/-- Negative check: a verifier cannot accept a stage they own. -/
private def selfAcceptRegistry : Registry :=
  { roles := [(3, Role.engineer), (3, Role.verifier)] }

private def selfHandedInState : KernelState :=
  { registry := selfAcceptRegistry
    orderId := 1
    stage := StageState.handedIn 3
    obligation := { id := 1, state := .open }
    log := [] }

example : validate selfHandedInState (.accept 3) = none := by
  simp [validate, selfHandedInState, selfAcceptRegistry, Registry.hasRole]

end WorkKernel

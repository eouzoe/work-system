import WorkKernel.IntentContract

/-!
MVP mount gate (order 263, T1): formal spec written before Rust.

Models the mount points of the existing engine:
- `work_plan` may only create a contract-bound stage after the strict
  MVP check (`checkMvp`: base `check` plus placeholder rejection).
- `work_accept` requires verdict ACCEPT and a non-author accepter.
- `work_settle` goes through the same gate as accept (no bypass).
- `work_archive` requires an accepted stage.
- A rejected step returns `none`: no successor state exists, so board
  state and effects cannot change (zero side effects on rejection).
- Self-accept is always blocked.
- Baselines only move one way (ratchet): counts never decrease and
  the performance budget never increases along a join.

Placeholder runs (`true`, `:`, `exit 0`, empty/whitespace) are not
executable acceptance. The Rust mirror additionally rejects
`test -s`-style existence checks and pure `echo`; that syntactic
subtoken class is a Rust-side closed-schema decision, pinned by
conformance/negative tests, while this spec pins the core equality
class and the executable/non-executable boundary.
-/

namespace WorkKernel.MvpGate

open WorkKernel.IntentContract

/-- Placeholder command strings that exit 0 without observing anything. -/
def isPlaceholder (run : String) : Bool :=
  ["true", ":", "exit 0"].contains run

/-- Strict MVP executability: executable and not a placeholder. -/
def strictExecutable : AcKind → Bool
  | .command run => executable (.command run) && !(isPlaceholder run)
  | .manual _ => false

/-- MVP contract check: base check, and no command acceptance may be a
placeholder. Manual acceptances may exist in the contract but cannot
satisfy `verdict` (which requires executable commands), mirroring Rust. -/
def checkMvp (c : RawContract) : Bool :=
  check c &&
  c.accs.all (fun a => match a.kind with
    | .command run => !(isPlaceholder run)
    | .manual _ => true)

/-- Mount gate predicate for plan: a checked contract is required. -/
def planAllowed (c : RawContract) : Bool := checkMvp c

theorem plan_requires_checked_contract {c : RawContract}
    (h : planAllowed c = true) : checkMvp c = true := h

theorem plan_requires_base_check {c : RawContract}
    (h : planAllowed c = true) : check c = true := by
  unfold planAllowed checkMvp at h
  cases hc : check c with
  | false => simp [hc] at h
  | true => rfl

theorem placeholder_true_rejected :
    checkMvp { okContract with accs := [{ okAcc with kind := .command "true" }] } = false := by
  decide

theorem placeholder_colon_rejected :
    checkMvp { okContract with accs := [{ okAcc with kind := .command ":" }] } = false := by
  decide

theorem placeholder_exit0_rejected :
    checkMvp { okContract with accs := [{ okAcc with kind := .command "exit 0" }] } = false := by
  decide

theorem placeholder_whitespace_rejected :
    strictExecutable (.command "   ") = false := by decide

theorem real_command_not_placeholder :
    strictExecutable (.command "cargo test") = true := by decide

theorem manual_not_strict_executable :
    strictExecutable (.manual "trust me") = false := by decide

/-- Abstract mount state for one contract-bound stage. -/
structure Mount where
  checked : Bool
  verdictAccept : Bool
  isAuthor : Bool
  handedIn : Bool
  accepted : Bool
  archived : Bool
  deriving DecidableEq, Repr

def acceptAllowed (m : Mount) : Bool :=
  m.verdictAccept && !m.isAuthor && m.handedIn

/-- Settle is exactly the accept gate plus archive; never a bypass. -/
def settleAllowed (m : Mount) : Bool := acceptAllowed m

def archiveAllowed (m : Mount) : Bool := m.accepted

inductive MountAction where
  | plan
  | prove
  | accept
  | settle
  | archive
  deriving DecidableEq, Repr

/-- One mount step. Rejection is `none`: there is no successor state,
so a refused command cannot change board state or release effects. -/
def step (m : Mount) : MountAction → Option Mount
  | .plan => if m.checked then some m else none
  | .prove => if m.checked then some { m with handedIn := true } else none
  | .accept => if acceptAllowed m then some { m with accepted := true } else none
  | .settle =>
      if settleAllowed m then some { m with accepted := true, archived := true } else none
  | .archive => if archiveAllowed m then some { m with archived := true } else none

theorem accept_requires_verdict_accept {m : Mount}
    (h : acceptAllowed m = true) : m.verdictAccept = true := by
  unfold acceptAllowed at h
  cases hv : m.verdictAccept <;> cases ha : m.isAuthor <;> cases hh : m.handedIn <;>
    simp [hv, ha, hh] at h ⊢

theorem accept_requires_non_author {m : Mount}
    (h : acceptAllowed m = true) : m.isAuthor = false := by
  unfold acceptAllowed at h
  cases hv : m.verdictAccept <;> cases ha : m.isAuthor <;> cases hh : m.handedIn <;>
    simp [hv, ha, hh] at h ⊢

theorem accept_requires_handed_in {m : Mount}
    (h : acceptAllowed m = true) : m.handedIn = true := by
  unfold acceptAllowed at h
  cases hv : m.verdictAccept <;> cases ha : m.isAuthor <;> cases hh : m.handedIn <;>
    simp [hv, ha, hh] at h ⊢

theorem settle_no_bypass {m : Mount} : settleAllowed m = acceptAllowed m := rfl

theorem settle_requires_verdict_accept {m : Mount}
    (h : settleAllowed m = true) : m.verdictAccept = true :=
  accept_requires_verdict_accept h

theorem self_accept_blocked {m : Mount} (ha : m.isAuthor = true) :
    step m .accept = none := by
  unfold step acceptAllowed
  simp [ha]

theorem self_settle_blocked {m : Mount} (ha : m.isAuthor = true) :
    step m .settle = none := by
  unfold step settleAllowed acceptAllowed
  simp [ha]

theorem verdict_missing_settle_blocked {m : Mount} (hv : m.verdictAccept = false) :
    step m .settle = none := by
  unfold step settleAllowed acceptAllowed
  simp [hv]

theorem plan_unchecked_blocked {m : Mount} (hc : m.checked = false) :
    step m .plan = none := by
  unfold step
  simp [hc]

theorem archive_requires_accepted {m : Mount} (ha : m.accepted = false) :
    step m .archive = none := by
  unfold step archiveAllowed
  simp [ha]

/-- Rejection has no successor: any step that succeeds from `m` is
impossible exactly when the gate predicates are false. Stated as:
a `none` step cannot also produce a successor state. -/
theorem reject_leaves_state_unchanged {m : Mount} {a : MountAction} {m' : Mount}
    (h : step m a = none) : step m a ≠ some m' := by
  rw [h]
  simp

theorem accept_step_sets_accepted {m m' : Mount}
    (h : step m .accept = some m') : m'.accepted = true := by
  unfold step at h
  cases ha : acceptAllowed m with
  | false => simp [ha] at h
  | true => simp [ha] at h; exact h.symm ▸ rfl

theorem settle_step_sets_both {m m' : Mount}
    (h : step m .settle = some m') : m'.accepted = true ∧ m'.archived = true := by
  unfold step settleAllowed at h
  cases ha : acceptAllowed m with
  | false => simp [ha] at h
  | true => simp [ha] at h; exact ⟨h.symm ▸ rfl, h.symm ▸ rfl⟩

/-- Verdict soundness lifted to the mount: mount accept needs the
IntentContract verdict accept, which in turn needs good evidence. -/
theorem mount_accept_implies_good_evidence {c : RawContract} {ev : EvidenceBundle}
    (h : verdict c ev = .accept) (e : EvidenceEntry) (he : e ∈ ev.entries) :
    entryGood c e = true ∧ e.aid ∈ requiredCommands c :=
  verdict_accept_entries_good h e he

theorem mount_accept_implies_checked {c : RawContract} {ev : EvidenceBundle}
    (h : verdict c ev = .accept) : check c = true :=
  (verdict_eq_accept_iff.mp h).1

/-- Ratchet baseline: counts only rise, performance budget only falls. -/
structure Baseline where
  theorems : Nat
  vectors : Nat
  negativeTests : Nat
  perfBudgetMs : Nat
  deriving DecidableEq, Repr

def baselineLe (a b : Baseline) : Prop :=
  a.theorems ≤ b.theorems ∧ a.vectors ≤ b.vectors ∧
  a.negativeTests ≤ b.negativeTests ∧ b.perfBudgetMs ≤ a.perfBudgetMs

def joinBaseline (a b : Baseline) : Baseline where
  theorems := max a.theorems b.theorems
  vectors := max a.vectors b.vectors
  negativeTests := max a.negativeTests b.negativeTests
  perfBudgetMs := min a.perfBudgetMs b.perfBudgetMs

theorem ratchet_monotonic {a b : Baseline} : baselineLe a (joinBaseline a b) := by
  unfold baselineLe joinBaseline
  refine ⟨Nat.le_max_left _ _, Nat.le_max_left _ _, Nat.le_max_left _ _, Nat.min_le_left _ _⟩

theorem ratchet_monotonic_right {a b : Baseline} : baselineLe b (joinBaseline a b) := by
  unfold baselineLe joinBaseline
  refine ⟨Nat.le_max_right _ _, Nat.le_max_right _ _, Nat.le_max_right _ _, Nat.min_le_right _ _⟩

theorem ratchet_never_decreases {a b : Baseline} (h : baselineLe a b) :
    a.theorems ≤ b.theorems ∧ b.perfBudgetMs ≤ a.perfBudgetMs :=
  ⟨h.1, h.2.2.2⟩

/-- Concrete controls. -/
def goodMount : Mount :=
  { checked := true, verdictAccept := true, isAuthor := false,
    handedIn := true, accepted := false, archived := false }

theorem good_mount_accepts : ∃ m', step goodMount .accept = some m' := by
  exact ⟨{ goodMount with accepted := true }, by decide⟩

theorem author_mount_cannot_accept :
    step { goodMount with isAuthor := true } .accept = none := by decide

theorem no_verdict_mount_cannot_settle :
    step { goodMount with verdictAccept := false } .settle = none := by decide

theorem unaccepted_mount_cannot_archive :
    step goodMount .archive = none := by decide

theorem unchecked_mount_cannot_plan :
    step { goodMount with checked := false } .plan = none := by decide

end WorkKernel.MvpGate

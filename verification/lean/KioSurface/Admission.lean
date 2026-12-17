import Std

namespace Kio.Admission

/- Nodes are directory identities, so two spellings can reach one node.
   Each output gets its own index. Inputs include the ancestors of both
   access paths and referents. A claim is transient. A marker survives a
   successful build and can only establish ownership at the next one. -/
structure Plan where
  roots : List Nat
  failed : Nat → Bool
  claim : Nat → Option Nat
  inputs : List Nat
  ancestors : Nat → List Nat

def checked (p : Plan) :=
  p.inputs.all (fun node => (p.claim node).isNone) &&
  p.roots.zipIdx.all fun (root, i) =>
    p.failed i || (p.claim root == some i &&
      (p.ancestors root).all fun a => (p.claim a).all (· == i))

structure Permitted (p : Plan) (index root : Nat) : Prop where
  routed : (root, index) ∈ p.roots.zipIdx
  active : p.failed index = false
  verified : checked p = true

theorem claim_at {p : Plan} {i root : Nat} (h : Permitted p i root) :
    p.claim root = some i ∧ ∀ a ∈ p.ancestors root, (p.claim a).all (· == i) = true := by
  have verified := h.verified
  simp only [checked, Bool.and_eq_true, List.all_eq_true] at verified
  simpa [h.active, List.all_eq_true] using verified.2 (root, i) h.routed

theorem protects_inputs {p : Plan} {i root : Nat} (h : Permitted p i root) :
    root ∉ p.inputs := by
  intro contained
  have safe := (Bool.and_eq_true_iff.mp h.verified).1
  have empty := List.all_eq_true.mp safe root contained
  simp [(claim_at h).1] at empty

theorem separate {p : Plan} {i j left right : Nat}
    (a : Permitted p i left) (b : Permitted p j right) (different : i ≠ j) :
    left ≠ right ∧ left ∉ p.ancestors right := by
  constructor
  · rintro rfl
    exact different (Option.some.inj ((claim_at a).1.symm.trans (claim_at b).1))
  · intro overlap
    have bad := (claim_at b).2 left overlap
    simp [(claim_at a).1, different] at bad

inductive Entry where
  | missing | empty | link | foreign | marked (owner : Nat)
  deriving DecidableEq

inductive Attempt where
  | miss | hit | copyFailed
  deriving DecidableEq

inductive Action where
  | prepare | copy | emit
  deriving DecidableEq

def inspect (owner : Nat) : Entry → Bool
  | .missing | .empty | .link => true
  | .foreign => false
  | .marked actual => owner == actual

/-- Only successful preparation allows a body write. Keep the prefix
    of an unsuccessful copy and model the next inspection independently. -/
def fresh (owner : Nat) (now : Entry) : List Action :=
  if inspect owner now then [.prepare, .emit] else []

def restore (owner : Nat) (now retry : Entry) : Attempt → List Action
  | .miss => fresh owner now
  | .hit => if inspect owner now then [.prepare, .copy] else fresh owner now
  | .copyFailed =>
    if inspect owner now then [.prepare, .copy] ++ fresh owner retry else fresh owner now

def dispatch (p : Plan) (i root owner : Nat) (now retry : Entry) (a : Attempt) :=
  if checked p && (p.roots.zipIdx.contains (root, i)) && !p.failed i then
    restore owner now retry a
  else []

theorem first_write {p : Plan} {i root owner : Nat} {now retry : Entry} {a : Attempt}
    (written : dispatch p i root owner now retry a ≠ []) :
    Permitted p i root ∧ inspect owner now = true := by
  unfold dispatch at written
  split at written
  · rename_i pass
    simp at pass
    refine ⟨⟨pass.1.2, pass.2, pass.1.1⟩, ?_⟩
    cases a <;> by_cases h : inspect owner now = true <;> simp_all [restore, fresh]
  · contradiction

theorem current_owner (p : Plan) (i root owner old : Nat) (retry : Entry) (a : Attempt)
    (different : old ≠ owner) :
    dispatch p i root owner (.marked old) retry a = [] := by
  apply Classical.byContradiction
  intro writes
  have inspected := (first_write writes).2
  simp [inspect, Ne.symm different] at inspected

theorem retry_check (owner : Nat) (now retry : Entry)
    (writes : .emit ∈ restore owner now retry .copyFailed) :
    inspect owner retry = true := by
  by_cases h : inspect owner now = true <;>
    simp [restore, fresh, h] at writes
  exact writes

/-- A cache hit can change how bytes arrive. It cannot make the first
    destination write possible when fresh emission is disallowed. -/
theorem same_admission (p : Plan) (i root owner : Nat) (now retry : Entry) (a : Attempt) :
    dispatch p i root owner now retry a = [] ↔
    dispatch p i root owner now retry .miss = [] := by
  unfold dispatch
  split
  · by_cases ok : inspect owner now = true <;>
      cases a <;> simp [restore, fresh, ok]
  · exact Iff.rfl

theorem excludes_inputs {p : Plan} {i root owner : Nat} {now retry : Entry} {a : Attempt}
    (written : dispatch p i root owner now retry a ≠ []) :
    root ∉ p.inputs :=
  protects_inputs (first_write written).1

end Kio.Admission

import KioSurface.Visibility

namespace Kio.Surface.Ordinary.Selecting

open Kio.Prime

/-- The expected head has already been unfolded. A solver goal and a
    source placeholder are different sorts of incomplete information. -/
inductive View where
  | unit | bottom | bound (i : Nat) | atom (i : Nat)
  | goal (i : Nat) | infer (i : Nat)
  | pair (op : Form) (l r : View)
  | all (k : Kind) (body : View)

/-- Interpret an open occurrence in its own binder context. Each repeated
    occurrence of a slot gets the same choice. -/
def fill (goals holes : Nat → Ty) : View → Ty
  | .unit => .unit
  | .bottom => .bottom
  | .atom i => .atom i
  | .bound i => .bound i
  | .goal i => goals i
  | .infer i => holes i
  | .pair op l r => .binary op (fill goals holes l) (fill goals holes r)
  | .all k body => .all k (fill goals holes body)

def closed : View → Bool
  | .goal _ | .infer _ => false
  | .pair _ l r => closed l && closed r
  | .all _ b => closed b
  | _ => true

def empty : Nat → Ty := fun _ => .bottom
def one : Nat → Ty := fun _ => .unit

theorem independent (v : View) (h : closed v) :
    ∀ g i, fill g i v = fill one one v := by
  induction v <;> simp_all [closed, fill]

/-- Two fillings already separate every incomplete view. This says
    nothing about whether a particular solver state permits both. -/
theorem distinguish (v : View) :
    fill empty empty v = fill one one v ↔ closed v = true := by
  induction v <;> simp_all [closed, fill, empty, one]

def knownForall (v : View) : Option Ty :=
  match v with
  | .all .. => if closed v then some (fill one one v) else none
  | _ => none

theorem exact (v : View) (t : Ty) :
    knownForall v = some t ↔
      ∃ k b, t = .all k b ∧ ∀ g i, fill g i v = t := by
  constructor
  · intro h
    cases v <;> simp only [knownForall] at h <;> try contradiction
    split at h
    · rename_i c
      cases h
      exact ⟨_, _, rfl, independent _ c⟩
    · contradiction
  · rintro ⟨k, b, rfl, h⟩
    have c := (distinguish v).mp ((h empty empty).trans (h one one).symm)
    have f := h one one
    cases v <;> first | exact absurd c (by decide) | contradiction | simp [knownForall, c, f]

/-- A complete expectation can also contain a universal below its root.
    Keep the entire type in that case. -/
def knownPolytype (v : View) : Option Ty :=
  if closed v && !mono (fill one one v) then some (fill one one v) else none

/-- For the unsolved result of the identity scheme this is exactly the
    context that can reach the quotation before checking its input. -/
theorem header (v : View) (h : closed v) (g i : Nat → Ty)
    (localArg independentInput : Option Ty) :
    Visibility.header none localArg (some (fill g i v)) independentInput =
      localArg.or ((knownPolytype v).or independentInput) := by
  rw [independent v h g i]
  cases m : mono (fill one one v) <;>
    simp [knownPolytype, h, Visibility.header, Visibility.early, m]

inductive Head where
  | goal | forallType | other

structure State where
  next : Nat
  probing : Bool
  installed : Bool
  layer : Bool
  immediate : Bool
  remaining : Nat
  values : List Bool
  slots : Nat

def first (s : State) : Bool :=
  s.next == 0 && !s.probing && !s.installed && s.layer && !s.immediate &&
  s.remaining == 0 && !s.values.isEmpty && decide (s.values.length ≤ s.slots) && s.values.all id

def offer (s : State) (head : Head) (expected : Option View) : Bool :=
  first s && expected.any fun v =>
    match head with
    | .forallType => false
    | .goal => (knownPolytype v).isSome
    | .other => true

theorem eligible (s : State) :
    first s ↔ s.next = 0 ∧ s.probing = false ∧ s.installed = false ∧ s.layer = true ∧
      s.immediate = false ∧ s.remaining = 0 ∧ s.values ≠ [] ∧
      s.values.length ≤ s.slots ∧ ∀ x ∈ s.values, x = true := by
  simp [first, and_assoc]

theorem unresolved (s : State) (v : View) :
    offer s .goal (some v) ↔
      first s ∧ ∃ t, mono t = false ∧ ∀ g i, fill g i v = t := by
  simp only [offer, Option.any, Bool.and_eq_true]
  constructor
  · rintro ⟨a, h⟩
    by_cases c : closed v = true
    · refine ⟨a, _, ?_, independent v c⟩
      cases m : mono (fill one one v) <;> simp_all [knownPolytype]
    · simp [knownPolytype, c] at h
  · rintro ⟨a, t, poly, h⟩
    have c := (distinguish v).mp ((h empty empty).trans (h one one).symm)
    exact ⟨a, by simp [knownPolytype, c, h one one, poly]⟩

theorem rigid (s : State) (v : View) :
    offer s .forallType (some v) = false ∧ offer s .other (some v) = first s := by
  simp [offer]

theorem retry (s : State) (head : Head) (v : Option View) :
    offer { s with installed := true } head v = false := by
  simp [offer, first]

end Kio.Surface.Ordinary.Selecting

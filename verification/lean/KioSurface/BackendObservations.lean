import KioSurface.Backend

namespace Kio.Backend.Observations

/-- Each node of the argument traversal has addresses in the input and
    potential replacement. A sum observes the alternative and its payload.
    Addresses may repeat when the argument contains aliases. -/
inductive Argument where
  | leaf
  | callable
  | product (input copy : Nat × Nat) (left right : Argument)
  | sum (input copy : Nat × Nat) (payload : Argument)
  | visible (input copy : Nat) (payload : Argument)

/-- Wrapping a callable forces replacement along its path to the root. -/
def wraps : Argument → Prop
  | .leaf => False
  | .callable => True
  | .product _ _ x y => wraps x ∨ wraps y
  | .sum _ _ x | .visible _ _ x => wraps x

def exposed (k : Nat) : Argument → Prop
  | .leaf | .callable => False
  | .product a b x y =>
    (k = a.1 ∨ k = a.2) ∨ ((wraps x ∨ wraps y) ∧ (k = b.1 ∨ k = b.2)) ∨
    exposed k x ∨ exposed k y
  | .sum a b x =>
    (k = a.1 ∨ k = a.2) ∨ (wraps x ∧ (k = b.1 ∨ k = b.2)) ∨ exposed k x
  | .visible a b x => k = a ∨ (wraps x ∧ k = b) ∨ exposed k x

/-- Record reads on descent. Inspect replacement fields on the way back
    only when conversion changed an immediate child. -/
def walk : Argument → Bool × List Nat
  | .leaf => (false, [])
  | .callable => (true, [])
  | .product a b x y =>
    let (u, xs) := walk x
    let (v, ys) := walk y
    (u || v, [a.1, a.2] ++ xs ++ ys ++ if u || v then [b.1, b.2] else [])
  | .sum a b x =>
    let (u, xs) := walk x
    (u, [a.1, a.2] ++ xs ++ if u then [b.1, b.2] else [])
  | .visible a b x =>
    let (u, xs) := walk x
    (u, [a] ++ xs ++ if u then [b] else [])

theorem fields (x : Argument) :
    ((walk x).1 = true ↔ wraps x) ∧ (∀ k, k ∈ (walk x).2 ↔ exposed k x) := by
  induction x with
  | leaf | callable => simp [walk, wraps, exposed]
  | product a b x y l r =>
    cases hx : (walk x).1 <;> cases hy : (walk y).1 <;>
      simp [walk, wraps, exposed, ← l.1, ← r.1, hx, hy, l.2, r.2] <;> grind
  | sum a b x ih | visible a b x ih =>
    cases hx : (walk x).1 <;>
      simp [walk, wraps, exposed, ← ih.1, hx, ih.2] <;> grind

theorem detects (x : Argument) (before now : Heap) (outer : Stack) :
    agrees now (observe before (walk x).2 :: outer) = true ↔
      (∀ k, exposed k x → now k = before k) ∧ agrees now outer = true := by
  simp only [observation, (fields x).2]

theorem returned (x : Argument) (before now : Heap) (outer : Stack)
    (valid : A → Bool) (a : A) :
    (finish (E := E) now (observe before (walk x).2 :: outer) valid (.ok a)).1 = .returned a ↔
      ((∀ k, exposed k x → now k = before k) ∧ agrees now outer = true) ∧ valid a = true := by
  rw [return_guard, detects]

end Kio.Backend.Observations

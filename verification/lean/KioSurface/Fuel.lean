import KioSurface.StructuralRecursion

namespace Kio.StructuralRecursion.Fuel

/-- A resolved occurrence. Data contributes one and examines its fields.
    A caller-supplied abstract type head contributes one only at entry.
    A projected hole under a known type contributes zero only at entry. -/
inductive Node where
  | stop
  | neutral
  | hole
  | atom (weight : Nat)
  | branch (children : List Node)

def add (a b : Option Nat) := a.bind fun i => b.map (i + ·)

mutual
  def measure (initial : Bool) : Node → Option Nat
    | .stop => none
    | .neutral => if initial then some 1 else none
    | .hole => if initial then some 0 else none
    | .atom n => some n
    | .branch xs => add (some 1) (forest initial xs)
  def forest (initial : Bool) : List Node → Option Nat
    | [] => some 0
    | x :: xs => add (measure initial x) (forest initial xs)
end

theorem assoc (a b c) : add (add a b) c = add a (add b c) := by
  cases a <;> cases b <;> cases c <;> simp [add, Nat.add_assoc]

theorem append (i : Bool) (a b : List Node) :
    forest i (a ++ b) = add (forest i a) (forest i b) := by
  induction a with
  | nil => cases h : forest i b <;> simp [forest, add, h]
  | cons x a ih => simp only [List.cons_append, forest, ih, assoc]

private theorem size_append (xs ys : List Node) :
    sizeOf (xs ++ ys) + 1 = sizeOf xs + sizeOf ys := by
  induction xs with
  | nil => simp; omega
  | cons x xs ih => simp only [List.cons_append, List.cons.sizeOf_spec] at *; omega

def fit (limit : Nat) (n : Option Nat) :=
  n.bind fun t => if t ≤ limit then some t else none

/-- Stack order is next item first. The implementation pushes the children
    in reverse order. Bound the partial sum after each contribution. -/
def walk (limit : Nat) (initial : Bool) (acc : Nat) : List Node → Option Nat
  | [] => fit limit (some acc)
  | x :: xs =>
    let advance := fun w => fit limit (some (acc + w))
    match x with
    | .stop => none
    | .neutral => if initial then (advance 1).bind (fun n => walk limit initial n xs) else none
    | .hole => if initial then walk limit initial acc xs else none
    | .atom w => (advance w).bind fun n => walk limit initial n xs
    | .branch ys => (advance 1).bind fun n => walk limit initial n (ys ++ xs)
termination_by xs => sizeOf xs
decreasing_by
  all_goals simp_wf
  all_goals first | omega | have h := size_append ys xs; omega

private theorem advance (rest : Option Nat) (a w limit : Nat) :
    (fit limit (some (a+w))).bind (fun n => fit limit (add (some n) rest)) =
    fit limit (add (some a) (add (some w) rest)) := by
  cases rest with
  | none => simp [add, fit]
  | some k =>
    by_cases early : a+w ≤ limit
    · simp [fit, add, early, Nat.add_assoc]
    · have late : ¬ a+w+k ≤ limit := by omega
      simp [fit, add, early, late, ← Nat.add_assoc]

theorem stack_correct (limit : Nat) (initial : Bool) (a : Nat) (xs : List Node) :
    walk limit initial a xs = fit limit (add (some a) (forest initial xs)) := by
  induction a, xs using walk.induct limit initial with
  | case1 a => simp [walk, forest, add]
  | case2 a xs => simp [walk, forest, measure, add, fit]
  | case3 a xs h ih =>
    subst initial
    rw [walk]
    simp only [↓reduceIte, ih, forest, measure]
    exact advance _ _ _ _
  | case4 a xs h => simp [walk, h, forest, measure, add, fit]
  | case5 a xs h ih =>
    rw [walk, ite_eq_left h, ih, forest, measure, ite_eq_left h, ← assoc]
    rfl
  | case6 a xs h => simp [walk, h, forest, measure, add, fit]
  | case7 a xs w ih =>
    rw [walk]
    simp only [ih, forest, measure]
    exact advance _ _ _ _
  | case8 a xs ys ih =>
    rw [walk]
    simp only [ih, forest, measure, append, assoc]
    exact advance _ _ _ _

def bounded (limit : Nat) (entry : Bool) (t : Node) := walk limit entry 0 [t]

theorem measured (n : Node) (limit : Nat) (entry : Bool) :
    bounded limit entry n = fit limit (measure entry n) := by
  unfold bounded
  rw [stack_correct]
  cases h : measure entry n <;> simp [forest, h, add]

theorem complete (n : Node) (v : Nat) (h : measure false n = some v) :
    measure true n = some v := by
  have ihList (xs : List Node) (hk : ∀ x ∈ xs, ∀ k, measure false x = some k →
      measure true x = some k) (a : Nat) (ha : forest false xs = some a) :
      forest true xs = some a := by
    induction xs generalizing a with
    | nil => exact ha
    | cons x xs ih =>
      cases l : measure false x <;> cases r : forest false xs <;>
        simp [forest, add, l, r] at ha
      rw [forest, hk x (by simp) _ l, ih (fun y hy => hk y (by simp [hy])) _ r]
      simpa [add] using ha
  match n with
  | .stop | .neutral | .hole => simp [measure] at h
  | .atom _ => exact h
  | .branch xs =>
    cases s : forest false xs with
    | none => simp [measure, add, s] at h
    | some k =>
      have eq := ihList xs (fun x hx j hj => complete x j hj) k s
      simpa [measure, eq] using (by simpa [measure, s] using h : add (some 1) (some k) = some v)
termination_by sizeOf n
decreasing_by
  have small := List.sizeOf_lt_of_mem hx
  simp_wf
  omega

def measures (limit : Nat) : Measures Node :=
  ⟨bounded limit true, bounded limit false⟩

theorem observed (limit root current v : Nat) (n : Node) :
    (∃ d, edge (measures limit) root current n = .ok d ∧ d.val = v) ↔
      measure false n = some v ∧ v ≤ limit ∧ v < current ∧ v < root := by
  rw [edgeAccepts]
  change bounded limit false n = some v ∧ _ ↔ _
  rw [measured]
  cases h : measure false n with
  | none => simp [fit]
  | some k =>
    by_cases ok : k ≤ limit <;> simp [fit, ok] <;> omega

/-- Projected holes are meaningful only under a known node. A reflected
    or projected type stored as a data field is one handle, independently
    of whether a direct observation would succeed. -/
inductive Value where
  | scalar
  | arity (n : Nat)
  | blocked
  | reflected (type : Node)
  | projected (type : Node)
  | data (fields : List Value)

def view (nested : Bool) : Value → Node
  | .scalar => .atom 1
  | .arity n => .atom (n+1)
  | .blocked => .stop
  | .reflected t => if nested then .atom 1 else t
  | .projected t => if nested then .atom 1 else match t with
    | .hole => .stop
    | x => x
  | .data xs => .branch (xs.map (view true))

def valueMeasures (limit : Nat) : Measures Value where
  initial v := bounded limit true (view false v)
  recursive v := bounded limit false (view false v)

theorem exact_entry (limit v : Nat) (fuel : Value)
    (h : (valueMeasures limit).recursive fuel = some v) :
    (valueMeasures limit).initial fuel = some v := by
  change bounded limit false (view false fuel) = some v at h
  change bounded limit true (view false fuel) = some v
  rw [measured] at h ⊢
  cases s : measure false (view false fuel) with
  | none => simp [s, fit] at h
  | some k => rwa [complete _ _ s, ← s]

theorem accepts (limit root current v : Nat) (fuel : Value) :
    (∃ d, edge (valueMeasures limit) root current fuel = .ok d ∧ d.val = v) ↔
      measure false (view false fuel) = some v ∧ v ≤ limit ∧ v < current ∧ v < root := by
  rw [edgeAccepts, ← observed, edgeAccepts]
  rfl

end Kio.StructuralRecursion.Fuel

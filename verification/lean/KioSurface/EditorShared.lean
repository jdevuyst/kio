import KioSurface.Editor

namespace Kio.Editor.Completion.Shared
open Shape

/-- All observations of one scheme binder, from the packet and result.
    Keep partial observations, but only solve from a closed one. -/
def solve (xs : List Shape) : Bool :=
  match xs.find? complete with
  | none => true
  | some t => xs.all (matchesType t)

/-- Every closed witness must agree with all occurrences. This leaves
    a variable without a closed witness unresolved, even if two partial
    observations would be incompatible in a fully elaborated program. -/
def Supported (xs : List Shape) : Prop :=
  ∀ t ∈ xs, complete t = true → ∀ x ∈ xs, admits x t

private theorem exact (ht : complete t = true) : matchesType t x = true ↔ admits x t := by
  rw [common]
  constructor
  · rintro ⟨y, _, a, b⟩
    rw [determined ht a]
    exact b
  · intro a
    obtain ⟨y, _, b⟩ := inhabited t
    rw [← determined ht b] at b
    exact ⟨t, ht, b, a⟩

theorem solve_iff (xs : List Shape) : solve xs = true ↔ Supported xs := by
  unfold solve
  cases h : xs.find? complete with
  | none =>
    simp only [true_iff]
    intro t mem closed
    have := List.find?_eq_none.mp h _ mem
    simp [closed] at this
  | some t =>
    have closed := List.find?_some h
    have mem := List.mem_of_find?_eq_some h
    rw [List.all_eq_true]
    constructor
    · intro all y hy cy x hx
      have y_eq := determined cy ((exact closed).mp (all y hy))
      rw [y_eq]
      exact (exact closed).mp (all x hx)
    · intro ok x hx
      exact (exact closed).mpr (ok t mem closed x hx)

theorem order (p : List.Perm xs ys) : solve xs = solve ys := by
  apply Bool.eq_iff_iff.mpr
  simp only [solve_iff, Supported, p.mem_iff]

def Joint (xs : List Shape) := ∃ t, complete t = true ∧ ∀ x ∈ xs, admits x t

theorem compatible (ok : Joint xs) : solve xs = true := by
  obtain ⟨t, _, h⟩ := ok
  apply (solve_iff xs).mpr
  intro x hx cx y hy
  rw [determined cx (h x hx)]
  exact h y hy

theorem anchored (hx : x ∈ xs) (cx : complete x = true) :
    solve xs = true ↔ Joint xs := by
  exact ⟨fun ok => ⟨x, cx, (solve_iff xs).mp ok x hx cx⟩, compatible⟩

/-- Keep the identity of each variable while descending through rigid
    constructors. Different quantifiers have different indices. -/
inductive Pattern where
  | bind (i : Nat)
  | fixed (x : Nat)
  | node (tag : Nat) (a b : Pattern)

def rigid : Pattern → Shape → Bool
  | _, hole | .bind _, _ => true
  | .fixed n, atom m => n == m
  | .node tag a b, join k x y => tag == k && rigid a x && rigid b y
  | _, _ => false

def collect (i : Nat) : Pattern → Shape → List Shape
  | .bind j, actual => if i = j then [actual] else []
  | .node _ a b, join _ x y => collect i a x ++ collect i b y
  | _, _ => []

def applySubst (s : Nat → Shape) : Pattern → Shape
  | .bind i => s i
  | .fixed n => atom n
  | .node tag a b => join tag (applySubst s a) (applySubst s b)

theorem project (s : Nat → Shape) (p : Pattern) (actual : Shape) :
    admits actual (applySubst s p) ↔
      rigid p actual = true ∧ ∀ i, ∀ x ∈ collect i p actual, admits x (s i) := by
  induction p generalizing actual with
  | bind j =>
    cases actual <;> simp [admits, rigid, collect, applySubst] <;>
      grind [admits]
  | fixed n => cases actual <;> simp [rigid, collect, admits, applySubst] <;> grind
  | node tag a b left right =>
    cases actual <;> simp [rigid, collect, admits, applySubst, left, right]
    grind

def Eligible (p : Pattern) (actual : Shape) :=
  rigid p actual = true ∧ ∀ i, solve (collect i p actual) = true

def Consistent (p : Pattern) (actual : Shape) :=
  ∃ s : Nat → Shape, (∀ i, complete (s i) = true) ∧ admits actual (applySubst s p)

theorem keep (ok : Consistent p actual) : Eligible p actual := by
  obtain ⟨s, closed, paired⟩ := ok
  obtain ⟨ok, agree⟩ := (project s p actual).mp paired
  exact ⟨ok, fun i => compatible ⟨s i, closed i, agree i⟩⟩

/-- If some variables have no closed observation, every occurrence of
    those variables must itself be unknown for this converse. -/
def Anchored (p : Pattern) (actual : Shape) :=
  ∀ i, (∃ x ∈ collect i p actual, complete x = true) ∨
       (∀ x ∈ collect i p actual, x = hole)

theorem eligible_iff (known : Anchored p actual) : Eligible p actual ↔ Consistent p actual := by
  refine ⟨?_, keep⟩
  rintro ⟨ok, shared⟩
  have each : ∀ i, Joint (collect i p actual) := by
    intro i
    rcases known i with ⟨x, mem, closed⟩ | unknown
    · exact (anchored mem closed).mp (shared i)
    · exact ⟨atom 0, rfl, fun x mem => by rw [unknown x mem]; trivial⟩
  let s i := Classical.choose (each i)
  exact ⟨s, fun i => (Classical.choose_spec (each i)).1,
    (project s p actual).mpr ⟨ok, fun i => (Classical.choose_spec (each i)).2⟩⟩

/-- The same map spans both the argument packet and expected result. -/
theorem across (p q : Pattern) (a b : Shape) :
    Eligible (.node 1 p q) (.join 1 a b) ↔
    rigid p a = true ∧ rigid q b = true ∧
      ∀ i, Supported (collect i p a ++ collect i q b) := by
  simp [Eligible, rigid, collect, solve_iff, and_assoc]

end Kio.Editor.Completion.Shared

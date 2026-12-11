namespace Kio.StructuralRecursion

/-- The first two cases distinguish an unmeasurable entry from a rejected
    recursive observation. The last case embeds other compile-time errors. -/
inductive Fault where
  | initial | recursive | currentBound | rootBound | other (code : Nat)
  deriving DecidableEq, Repr

structure Observed (α : Type) where
  value : α
  first : Option Fault
  deriving DecidableEq, Repr

/-- None denotes divergence. A fault still has an internal, typed neutral
    value so later strict computations can use or discard it. -/
abbrev Run (α : Type) := Option (Observed α)

def ret (a : α) : Run α := some ⟨a, none⟩

def signal (neutral : Fault → α) (f : Fault) : Run α := some ⟨neutral f, some f⟩

def bind (m : Run α) (k : α → Run β) : Run β :=
  m.bind fun a => (k a.value).map fun b => ⟨b.value, a.first.or b.first⟩

def finish (r : Observed α) : Except Fault α :=
  match r.first with | some f => .error f | none => .ok r.value

theorem firstFault (later : k v = some r) :
    bind (some ⟨v, some f⟩) k = some ⟨r.value, some f⟩ ∧
    finish (Observed.mk r.value (some f)) = .error f := by
  simp [bind, later, finish]

/-- The candidate may inspect a function result by applying it to arbitrary
    computable inputs. Existence of an observed value excludes divergence. -/
def Computes (P : α → Prop) (m : Run α) : Prop := ∃ r, m = some r ∧ P r.value

theorem computesBind (m : Computes P a) (k : ∀ x, P x → Computes Q (f x)) :
    Computes Q (bind a f) := by
  obtain ⟨r, rfl, good⟩ := m
  obtain ⟨s, hs, ok⟩ := k r.value good
  exact ⟨⟨s.value, r.first.or s.first⟩, by simp [bind, hs], ok⟩

def foldInputs (step : S → A → Run S) (s : S) : List A → Run S
  | [] => ret s
  | x :: xs => bind (step s x) (fun next => foldInputs step next xs)

theorem computesFold {P : S → Prop} {Q : A → Prop}
    (stepOK : ∀ s x, P s → Q x → Computes P (step s x))
    (sOK : P s) (items : ∀ x ∈ xs, Q x) : Computes P (foldInputs step s xs) := by
  induction xs generalizing s with
  | nil => exact ⟨_, rfl, sOK⟩
  | cons x xs ih =>
    exact computesBind (stepOK s x sOK (items x (by simp))) fun next ok =>
      ih ok (fun y mem => items y (by simp [mem]))

structure Measures (F : Type) where
  initial : F → Option Nat
  recursive : F → Option Nat

abbrev Callback (F S R : Type) := F → S → Run R
abbrev Step (F S R : Type) := F → S → Callback F S R → Run R

/-- Success carries the strict current-bound proof consumed by well-founded
    recursion. The root is separately checked even for externally supplied bounds. -/
def edge (m : Measures F) (root current : Nat) (fuel : F) :
    Except Fault {n : Nat // n < current ∧ n < root} :=
  match m.recursive fuel with
  | none => .error .recursive
  | some n =>
    if hc : n < current then
      if hr : n < root then .ok ⟨n, hc, hr⟩ else .error .rootBound
    else .error .currentBound

theorem edgeAccepts (m : Measures F) (root current : Nat) (fuel : F) (n : Nat) :
    (∃ d, edge m root current fuel = .ok d ∧ d.val = n) ↔
    m.recursive fuel = some n ∧ n < current ∧ n < root := by
  cases measured : m.recursive fuel with
  | none => simp [edge, measured]
  | some k =>
    by_cases hc : k < current <;> by_cases hr : k < root <;>
      simp [edge, measured, hc, hr] <;> omega

variable (m : Measures F) (neutral : Fault → R) (step : Step F S R)

/-- Operational callback with immutable saved bounds. A step may store or
    reuse this function. A new entry has its own root and step. -/
def invoke (root current : Nat) (fuel : F) (state : S) : Run R :=
  step fuel state fun next s =>
    match edge m root current next with
    | .error err => signal neutral err
    | .ok d => invoke root d.val next s
termination_by current
decreasing_by exact d.property.1

def enter (fuel : F) (state : S) : Run R :=
  match m.initial fuel with
  | none => signal neutral .initial
  | some root => invoke m neutral step root root fuel state

/-- The finite unfolding at zero cannot service a successful edge. Returning
    None there makes exhaustion observable in the model. The correspondence
    theorem rules it out at every index at least as large as current. -/
def approx : Nat → Nat → Nat → F → S → Run R
  | 0, root, current, fuel, s =>
    step fuel s fun next _ =>
      match edge m root current next with
      | .error err => signal neutral err
      | .ok _ => none
  | n+1, root, current, fuel, s =>
    step fuel s fun next state =>
      match edge m root current next with
      | .error err => signal neutral err
      | .ok d => approx n root d.val next state

theorem approx_eq_invoke (n root current : Nat) (bound : current ≤ n) (fuel : F) (state : S) :
    approx m neutral step n root current fuel state = invoke m neutral step root current fuel state := by
  induction n generalizing current fuel state with
  | zero =>
    rw [invoke, approx]
    congr 1
    funext next s
    cases edge m root current next with
    | error => rfl
    | ok d => have := d.property.1; omega
  | succ n ih =>
    rw [invoke, approx]
    congr 1
    funext next s
    cases edge m root current next with
    | error => rfl
    | ok d => exact ih d.val (by have := d.property.1; omega) next s

variable {m neutral step}
def GoodCallback (fuelOK : F → Prop) (stateOK : S → Prop) (resultOK : R → Prop)
    (cb : Callback F S R) := ∀ f s, fuelOK f → stateOK s → Computes resultOK (cb f s)

theorem computesApprox (stepOK : ∀ f s cb, fuelOK f → stateOK s →
      GoodCallback fuelOK stateOK resultOK cb → Computes resultOK (step f s cb))
    (faultOK : ∀ e, resultOK (neutral e)) (n root current : Nat) (bound : current ≤ n) :
    ∀ f s, fuelOK f → stateOK s → Computes resultOK (approx m neutral step n root current f s) := by
  induction n generalizing current with
  | zero =>
    intro f s hf hs
    apply stepOK f s _ hf hs
    intro next st _ _
    dsimp only
    cases edge m root current next with
    | error err => exact ⟨_, rfl, faultOK err⟩
    | ok d => have := d.property.1; omega
  | succ n ih =>
    intro f s hf hs
    apply stepOK f s _ hf hs
    intro next st hnext hst
    dsimp only
    cases edge m root current next with
    | error err => exact ⟨_, rfl, faultOK err⟩
    | ok d => exact ih d.val (by have := d.property.1; omega) next st hnext hst

theorem computesEnter (stepOK : ∀ f s cb, fuelOK f → stateOK s →
      GoodCallback fuelOK stateOK resultOK cb → Computes resultOK (step f s cb))
    (faultOK : ∀ e, resultOK (neutral e)) :
    GoodCallback fuelOK stateOK resultOK (enter m neutral step) := by
  intro f s hf hs
  unfold enter
  cases m.initial f with
  | none => exact ⟨_, rfl, faultOK .initial⟩
  | some b =>
    change Computes resultOK (invoke m neutral step b b f s)
    rw [← approx_eq_invoke m neutral step b b b (Nat.le_refl b)]
    exact computesApprox stepOK faultOK b b b (Nat.le_refl b) f s hf hs

end Kio.StructuralRecursion

import KioSurface.Macros

namespace Kio.Surface.Implementation

open Kio.Prime

/-- The selected module's primitive bindings, after ordinary lexical resolution. -/
inductive Primitive where
  | typeUnit | typeArrow | termUnit | termType | termCall | fillResult | typeView
  deriving Repr

inductive Handle where
  | candidate (c : Candidate)
  | callbackType
  deriving Repr

/-- All capabilities and projected inputs belong to one validated invocation.
    `view` represents a view whose payload is unused in this fragment. -/
inductive Val where
  | primitive (p : Primitive)
  | proof | callback | view | unit
  | type (t : Handle)
  | context (fills : List Candidate)
  | quote (r : Recipe)
  | pair (left right : Val)
  deriving Repr

/-- A successful summary contains a lexical value and whether computing it
    strictly observes the head of the target. `none` is outside the fragment. -/
abbrev Summary (α : Type) := Option (α × Bool)

private def yieldVal (v : α) : Summary α := some (v, false)

private def chain (s : Summary α) (next : α → Summary β) : Summary β :=
  match s with
  | none => none
  | some (v, earlier) => (next v).map fun (w, later) => (w, earlier || later)

/-- Only the admitted operand shapes of the fully applied primitives. A
    callback is a checked quotation. Applying `termCall` builds syntax. -/
def applyPrimitive : Val → Val → Summary Val
  | .primitive .typeUnit, .proof => yieldVal (.type (.candidate (.fixed .unit)))
  | .primitive .typeArrow, .pair .proof (.pair (.type (.candidate (.fixed l)))
                                                 (.type (.candidate (.fixed r)))) =>
    yieldVal (.type (.candidate (.fixed (.binary .arrow l r))))
  | .primitive .termUnit, .proof => yieldVal (.quote .unit)
  | .primitive .termType, .pair .proof .callback => yieldVal (.type .callbackType)
  | .primitive .termCall, .pair .proof (.pair (.type .callbackType)
                                                (.pair .callback (.quote .unit))) =>
    yieldVal (.quote .invoke)
  | .primitive .fillResult, .pair .proof (.pair (.context base) (.type (.candidate c))) =>
    yieldVal (.context (base ++ [c]))
  | .primitive .typeView, .pair .proof (.type (.candidate .target)) => some (.view, true)
  | .primitive .typeView, .pair .proof (.type _) => yieldVal .view
  | _, _ => none

/-- Analyze the existing core term under lexical values, including the
    separately resolved primitive bindings. There are no user-name matches. -/
def analyze (env : List Val) : Term → Summary Val
  | .var n => env[n]?.bind yieldVal
  | .unit => yieldVal .unit
  | .letE rhs body => chain (analyze env rhs) fun v => analyze (v :: env) body
  | .pair l r => chain (analyze env l) fun v =>
    chain (analyze env r) fun w => yieldVal (.pair v w)
  | .app f a => chain (analyze env f) fun v =>
    chain (analyze env a) fun w => applyPrimitive v w
  | _ => none

def Available (header : Option Ty) (readTarget : Bool) : Prop :=
  readTarget = true → header.isSome = true

/-- Strict big-step evaluation under the actual head availability. A let
    retains the initializer premise even when the body ignores its binder. -/
inductive Evaluates (h : Option Ty) : List Val → Term → Val → Prop where
  | var : env[i]? = some v → Evaluates h env (.var i) v
  | unit : Evaluates h env .unit .unit
  | pair : Evaluates h env l v → Evaluates h env r w → Evaluates h env (.pair l r) (.pair v w)
  | letE : Evaluates h env rhs v → Evaluates h (v :: env) body w → Evaluates h env (.letE rhs body) w
  | app : Evaluates h env f v → Evaluates h env a w → applyPrimitive v w = some (z, need) →
      Available h need → Evaluates h env (.app f a) z

private def Admits (h : Option Ty) (s : Summary α) (v : α) : Prop :=
  ∃ need, s = some (v, need) ∧ Available h need

private theorem available_or : Available h (a || b) ↔ Available h a ∧ Available h b := by
  cases h <;> cases a <;> cases b <;> simp [Available]

private theorem admits_chain (s : Summary α) (f : α → Summary β) :
    Admits h (chain s f) y ↔ ∃ x, Admits h s x ∧ Admits h (f x) y := by
  constructor
  · rintro ⟨d, joined, ready⟩
    cases s with
    | none => simp [chain] at joined
    | some p =>
      obtain ⟨x, a⟩ := p
      cases step : f x with
      | none => simp [chain, step] at joined
      | some p =>
        obtain ⟨v, b⟩ := p
        simp [chain, step] at joined
        obtain ⟨rfl, rfl⟩ := joined
        exact ⟨x, ⟨a, rfl, (available_or.mp ready).1⟩, ⟨b, step, (available_or.mp ready).2⟩⟩
  · rintro ⟨x, ⟨a, rfl, ra⟩, ⟨b, step, rb⟩⟩
    exact ⟨a || b, by simp [chain, step], available_or.mpr ⟨ra, rb⟩⟩

private theorem admits_yield : Admits h (yieldVal v) w ↔ v = w := by
  simp [Admits, yieldVal, Available]

/-- A summary is exact for every initial header: it records the lexical
    result and whether any evaluated expression requires a known target head. -/
theorem evaluates_iff (body : Term) (env : List Val) (v : Val) :
    Evaluates h env body v ↔ ∃ need, analyze env body = some (v, need) ∧ Available h need := by
  change _ ↔ Admits h (analyze env body) v
  induction body generalizing env v with
  | var i =>
    cases entry : env[i]? with
    | none => simp [analyze, entry, Admits]; intro e; cases e with | var ok => simp [entry] at ok
    | some val =>
      change _ ↔ Admits h (env[i]?.bind yieldVal) v
      rw [entry]
      change _ ↔ Admits h (yieldVal val) v
      rw [admits_yield]
      constructor
      · intro e; cases e with | var ok => simpa [entry] using ok
      · rintro rfl; exact .var entry
  | unit =>
    simp only [analyze, admits_yield]
    constructor
    · intro e; cases e; rfl
    · rintro rfl; exact .unit
  | pair l r il ir =>
    simp only [analyze, admits_chain, admits_yield, ← il, ← ir]
    constructor
    · intro e; cases e with | pair a b => exact ⟨_, a, _, b, rfl⟩
    · rintro ⟨_, a, _, b, rfl⟩; exact .pair a b
  | letE rhs body ir ib =>
    simp only [analyze, admits_chain, ← ir, ← ib]
    constructor
    · intro e; cases e with | letE a b => exact ⟨_, a, b⟩
    · rintro ⟨_, a, b⟩; exact .letE a b
  | app f a iff' ia =>
    simp only [analyze, admits_chain, ← iff', ← ia]
    constructor
    · intro e; cases e with | app f a step ok => exact ⟨_, f, _, a, _, step, ok⟩
    · rintro ⟨_, f, _, a, _, step, ok⟩; exact .app f a step ok
  | lam | tlam | tapp =>
    simp [analyze, Admits]; intro e; cases e

/-- A failed target observation in an initializer prevents every result of
    the body, even when the bound value has no occurrence in that body. -/
theorem discarded_observation (read : analyze env rhs = some (v, true)) :
    ¬ Evaluates none env (.letE rhs body) w := by
  intro e
  cases e with
  | letE a _ =>
    obtain ⟨d, eqn, ok⟩ := (evaluates_iff ..).mp a
    simp [read] at eqn
    obtain ⟨rfl, rfl⟩ := eqn
    simp [Available] at ok

private def relations (r : Recipe) : List Candidate → Program
  | [] => .give r
  | c :: cs => .relate c (relations r cs)

private theorem execute_relations (r : Recipe) (cs : List Candidate) :
    execute h (relations r cs) = some ⟨r, cs⟩ := by
  induction cs with
  | nil => rfl
  | cons c cs ih => simp [relations, execute, ih]

def toProgram (r : Recipe) (cs : List Candidate) (need : Bool) : Program :=
  let p := relations r cs
  if need then .inspect p p else p

/-- The old elaborator consumes exactly the quotation and the ordered
    history of the context selected by the body. No dynamic log is added. -/
theorem returned_pair (body : Term) (env : List Val)
    (summary : analyze env body = some (.pair (.quote r) (.context cs), need)) :
    Evaluates h env body (.pair (.quote r) (.context cs)) ↔
      execute h (toProgram r cs need) = some ⟨r, cs⟩ := by
  rw [evaluates_iff, summary]
  cases need <;> cases h <;> simp [toProgram, execute, Available, execute_relations]

/-- A returned parent retains its old transcript even after another binding
    has extended it. Selecting the child keeps precisely the new equation. -/
theorem select_context (base : List Candidate) (c : Candidate) (r : Recipe) (child : Bool) :
    let rhs := Term.app (.var 0) (.pair (.var 1) (.pair (.var 2) (.var 3)))
    let body := Term.letE rhs (.pair (.var 5) (.var (if child then 0 else 3)))
    let env := [Val.primitive .fillResult, .proof, .context base, .type (.candidate c), .quote r]
    analyze env body = some (.pair (.quote r) (.context (if child then base ++ [c] else base)), false) := by
  cases child <;> rfl

end Kio.Surface.Implementation

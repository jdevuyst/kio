import KioPrime.Typing

namespace Kio.Surface

open Kio.Prime

/-- A whole-result equation has either another occurrence of the one local
    goal or a type already determined in the caller's lexical environment. -/
inductive Candidate where
  | target
  | fixed (type : Ty)
  deriving Repr

/-- A checked quotation returned by the implementation may contain zero, one,
    or several calls to the supplied Unit callback. -/
inductive Recipe where
  | unit
  | invoke
  | pair (left right : Recipe)
  deriving Repr

def Recipe.materialize (callback : Term) : Recipe → Term
  | .unit => .unit
  | .invoke => .app callback .unit
  | .pair l r => .pair (l.materialize callback) (r.materialize callback)

def Recipe.result (callbackResult : Ty) : Recipe → Ty
  | .unit => .unit
  | .invoke => callbackResult
  | .pair l r => .binary .product (l.result callbackResult) (r.result callbackResult)

/-- Close a quotation whose public result must equal its callback result. -/
def Recipe.finish (r : Recipe) (body : Term) (t : Ty) : Option Term :=
  if r.result t = t then some (r.materialize (.lam .unit body)) else none

theorem Recipe.materialize_typed (r : Recipe)
    (h : HasType atoms ks ctx cb (.binary .arrow .unit t)) :
    HasType atoms ks ctx (r.materialize cb) (r.result t) := by
  induction r with
  | unit => exact .unit
  | invoke => exact .app h .unit
  | pair _ _ l r => exact .pair l r

/-- Operations of an already-resolved implementation. A relation threads
    the descendant fill context. The first alternative of the reflected type
    view is Unit. Equal branches express a strict but discarded observation. -/
inductive Program where
  | give (recipe : Recipe)
  | relate (candidate : Candidate) (next : Program)
  | inspect (unit other : Program)
  deriving Repr

structure Expansion where
  recipe : Recipe
  fills : List Candidate
  deriving Repr

def execute (header : Option Ty) : Program → Option Expansion
  | .give r => some ⟨r, []⟩
  | .relate c next => do
    let x ← execute header next
    return ⟨x.recipe, c :: x.fills⟩
  | .inspect yes no => do
    let t ← header
    if t = .unit then execute header yes else execute header no

/-- Big-step judgment for the implementation fragment. Both reflection
    rules require a determined type. Every recursive premise uses the
    original header, including the premise beneath an inert relation. -/
inductive Executes : Option Ty → Program → Expansion → Prop where
  | give : Executes h (.give r) ⟨r, []⟩
  | relate : Executes h n x → Executes h (.relate c n) ⟨x.recipe, c :: x.fills⟩
  | unit : Executes (some .unit) yes x → Executes (some .unit) (.inspect yes no) x
  | other : t ≠ .unit → Executes (some t) no x → Executes (some t) (.inspect yes no) x

theorem execute_characterization (p : Program) :
    execute h p = some x ↔ Executes h p x := by
  constructor
  · intro ok
    induction p generalizing x with
    | give r => cases ok; exact .give
    | relate c n ih =>
      cases ev : execute h n <;> simp [execute, ev] at ok
      subst x
      exact .relate (ih ev)
    | inspect yes no iy ino =>
      cases h with
      | none => simp [execute] at ok
      | some t =>
        by_cases isUnit : t = .unit
        · subst t
          exact .unit (iy (by simpa [execute] using ok))
        · exact .other isUnit (ino (by simpa [execute, isUnit] using ok))
  · intro proof
    induction proof with
    | give => rfl
    | relate _ ih => simp [execute, ih]
    | unit _ ih => simpa [execute] using ih
    | other different _ ih => simpa [execute, different] using ih

/-- Even a previously registered closed equation cannot make an initially
    missing head inspectable during this implementation's execution. -/
theorem read_after_relations (cs : List Candidate) (yes no : Program) :
    execute none (cs.foldr Program.relate (.inspect yes no)) = none := by
  induction cs with
  | nil => rfl
  | cons _ _ ih => simp [execute, ih]

/-- Result-to-itself equations impose no further restriction. Each other
    candidate is complete in this fragment and contributes one anchor. -/
def anchors (header : Option Ty) (fills : List Candidate) : List Ty :=
  header.toList ++ fills.filterMap (fun | .target => none | .fixed t => some t)

def adopt : List Ty → Option (Option Ty)
  | [] => some none
  | a :: rest => if rest.all (· == a) then some (some a) else none

/-- Exactly the types satisfying every anchor remain possible. No
    transcript order can prefer one of two contradictory closed types. -/
theorem adopt_iff (xs : List Ty) (t : Ty) :
    (∃ o, adopt xs = some o ∧ ∀ a ∈ o, a = t) ↔ ∀ a ∈ xs, a = t := by
  cases xs with
  | nil => simp [adopt]
  | cons a xs =>
    by_cases h : xs.all (· == a) = true
    · have eqs : ∀ b ∈ xs, b = a := fun b hb => beq_iff_eq.mp (List.all_eq_true.mp h b hb)
      simp [adopt, h]
      exact fun ha => fun b hb => (eqs b hb).trans ha
    · have contra : (∀ b ∈ xs, b = a) → False := by
        intro all
        exact h (List.all_eq_true.mpr (fun b hb => beq_iff_eq.mpr (all b hb)))
      constructor
      · intro ⟨o, solved, _⟩
        simp [adopt, h] at solved
      · intro all
        have same := all a (List.mem_cons_self ..)
        exact False.elim (contra (fun b hb => (all b (List.mem_cons_of_mem _ hb)).trans same.symm))

/-- Explicit core expressions synthesize. A surface lambda with no written
    parameter type needs an expected arrow. Its body checks locally. -/
inductive Body where
  | explicit (term : Term)
  | lambda (body : Body)
  deriving Repr

def accepts (expect : Option Ty) (actual : Ty) := expect.all (· == actual)

def complete (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (expect : Option Ty) : Body → Option (Term × Ty)
  | .explicit e => do
    let t ← infer atoms ks ctx e
    if accepts expect t then return (e, t) else none
  | .lambda body => do
    let some (.binary .arrow a b) := expect | none
    if kindOf atoms ks a = some .star then
      let (e, t) ← complete atoms ks (a :: ctx) (some b) body
      return (.lam a e, .binary .arrow a t)
    else none

/-- The surface checking judgment distinguishes an explicit term from
    inserting an omitted parameter annotation supplied by an expected arrow. -/
inductive ElaboratesBody (atoms : AtomKinds) (ks : List Kind) :
    List Ty → Option Ty → Body → Term → Ty → Prop where
  | explicit : HasType atoms ks ctx e t → accepts expect t = true →
      ElaboratesBody atoms ks ctx expect (.explicit e) e t
  | lambda : HasKind atoms ks a .star →
      ElaboratesBody atoms ks (a :: ctx) (some b) body q b →
      ElaboratesBody atoms ks ctx (some (.binary .arrow a b)) (.lambda body)
        (.lam a q) (.binary .arrow a b)

theorem ElaboratesBody.typed (h : ElaboratesBody atoms ks ctx expect body e t) :
    HasType atoms ks ctx e t ∧ accepts expect t = true := by
  induction h with
  | explicit typed accepted => exact ⟨typed, accepted⟩
  | lambda ka _ inner => exact ⟨.lam ka inner.1, by simp [accepts]⟩

private theorem complete_sound (body : Body)
    (ok : complete atoms ks ctx expect body = some (e, t)) :
    ElaboratesBody atoms ks ctx expect body e t := by
  induction body generalizing ctx expect e t with
  | explicit input =>
    cases found : infer atoms ks ctx input <;> simp [complete, found] at ok
    rename_i actual
    by_cases accepted : accepts expect actual = true
    · simp [accepted] at ok
      obtain ⟨rfl, rfl⟩ := ok
      exact .explicit (infer_sound input found) accepted
    · simp [accepted] at ok
  | lambda body ih =>
    cases expect with
    | none => simp [complete] at ok
    | some expected =>
      cases expected <;> try simp [complete] at ok
      rename_i form a b
      cases form <;> try simp at ok
      by_cases good : kindOf atoms ks a = some .star
      · cases doneBody : complete atoms ks (a :: ctx) (some b) body <;>
          simp [good, doneBody] at ok
        rename_i pair
        rcases pair with ⟨q, s⟩
        obtain ⟨rfl, rfl⟩ := ok
        have typed := ih doneBody
        have same : b = s := by simpa [accepts] using typed.typed.2
        subst s
        exact .lambda (kind_sound a good) typed
      · simp [good] at ok

theorem complete_iff (body : Body) :
    complete atoms ks ctx expect body = some (e, t) ↔
      ElaboratesBody atoms ks ctx expect body e t := by
  constructor
  · exact complete_sound body
  · intro h
    induction h with
    | explicit typed check => simp [complete, infer_complete typed, check]
    | lambda ka _ inner => simp [complete, kind_complete ka, inner]

theorem complete_typed (body : Body)
    (ok : complete atoms ks ctx expect body = some (e, t)) :
    HasType atoms ks ctx e t ∧ accepts expect t = true :=
  ((complete_iff body).mp ok).typed

/-- A direct callback can supply its complete result from the caller's lexical
    context before a marked implementation observes the public type slot. -/
def Body.independentResult (body : Body) (atoms : AtomKinds) (ks : List Kind)
    (ctx : List Ty) : Option Ty :=
  (complete atoms ks (.unit :: ctx) none body).map Prod.snd

theorem Body.independentResult_iff (body : Body) :
    body.independentResult atoms ks ctx = some t ↔
      ∃ q, ElaboratesBody atoms ks (.unit :: ctx) none body q t := by
  simp only [Body.independentResult, Option.map_eq_some_iff]
  constructor
  · rintro ⟨⟨q, u⟩, h, rfl⟩
    exact ⟨q, (complete_iff body).mp h⟩
  · rintro ⟨q, h⟩
    exact ⟨(q, t), (complete_iff body).mpr h, rfl⟩

inductive Failure where
  | observation | typing | invalidResult
  deriving Repr, DecidableEq

/-- Execute once from the immutable header, then adopt the returned equations.
    The header includes any independently established callback result. -/
def prepareMacro (header : Option Ty) (impl : Program) : Except Failure (Expansion × Option Ty) := do
  let some x := execute header impl |  .error .observation
  let some expect := adopt (anchors header x.fills) |  .error .typing
  .ok (x, expect)

/-- The selected expectation is the first anchor when all anchors agree. -/
def Adopted (xs : List Ty) (o : Option Ty) : Prop :=
  xs.head? = o ∧ ∀ t ∈ xs, some t = o

theorem adopted_iff : adopt xs = some o ↔ Adopted xs o := by
  cases xs with
  | nil => cases o <;> simp [adopt, Adopted]
  | cons a rest =>
    constructor
    · intro ok
      cases agree : rest.all (· == a) <;> simp [adopt, agree] at ok
      subst o
      refine ⟨rfl, ?_⟩
      intro t member
      obtain rfl | fromRest := List.mem_cons.mp member
      · rfl
      · exact congrArg some (beq_iff_eq.mp (List.all_eq_true.mp agree t fromRest))
    · rintro ⟨first, every⟩
      change some a = o at first
      subst o
      have agree := List.all_eq_true.mpr (fun t (member : t ∈ rest) =>
        beq_iff_eq.mpr (Option.some.inj (every t (List.mem_cons_of_mem _ member))))
      simp [adopt, agree]

theorem prepareMacro_iff : prepareMacro header impl = .ok (x, o) ↔
    Executes header impl x ∧ Adopted (anchors header x.fills) o := by
  constructor
  · intro ok
    cases ev : execute header impl <;> simp [prepareMacro, ev] at ok
    rename_i e
    cases chosen : adopt (anchors header e.fills) <;> simp [chosen] at ok
    obtain ⟨rfl, rfl⟩ := ok
    exact ⟨(execute_characterization impl).mp ev, adopted_iff.mp chosen⟩
  · rintro ⟨ran, adopted⟩
    simp [prepareMacro, (execute_characterization impl).mpr ran, adopted_iff.mpr adopted]

/-- Elaborate one resolved marked call with public type [T] (. → T) → T.
    The input is a Unit callback with its body retained. Header is the T
    known from the call, its expected result, a callback annotation or an
    independently established body result before the implementation executes. -/
def elaborate (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (header : Option Ty) (body : Body) (impl : Program) : Except Failure (Term × Ty) := do
  let (x, expect) ← prepareMacro header impl
  let some (q, t) := complete atoms ks (.unit :: ctx) expect body | throw .typing
  let some out := x.recipe.finish q t | throw .invalidResult
  return (out, t)

/-- A successful expansion is an ordinary well-typed term in the caller's
    Prime context. The derivation uses the checked callback and quotation
    constructors. Its result also satisfies every relation in the executed
    transcript. The elaborator does not run infer on its returned term. -/
theorem elaborate_sound (body : Body) (impl : Program)
    (ok : elaborate atoms ks ctx header body impl = .ok (e, t)) :
    HasType atoms ks ctx e t ∧
      ∃ x, Executes header impl x ∧ ∀ a ∈ anchors header x.fills, a = t := by
  cases stage : prepareMacro header impl with
  | error err => simp [elaborate, stage, Bind.bind, Except.bind] at ok
  | ok pair =>
    obtain ⟨x, o⟩ := pair
    obtain ⟨ran, adopted⟩ := prepareMacro_iff.mp stage
    have solved := adopted_iff.mpr adopted
    cases completed : complete atoms ks (.unit :: ctx) o body <;> simp [elaborate, stage, Bind.bind, Except.bind, completed] at ok
    rename_i pair
    rcases pair with ⟨q, u⟩
    by_cases same : x.recipe.result u = u
    · simp [Recipe.finish, same] at ok
      obtain ⟨rfl, rfl⟩ := ok
      have callback := HasType.lam (HasKind.unit (atoms := atoms) (ks := ks))
        (complete_typed body completed).1
      refine ⟨?_, ?_⟩
      · simpa [same] using x.recipe.materialize_typed callback
      · refine ⟨x, ran, ?_⟩
        apply (adopt_iff _ _).mp
        refine ⟨o, solved, ?_⟩
        have acceptsBody := (complete_typed body completed).2
        cases o with
        | none => simp
        | some a => simpa [accepts] using acceptsBody
    · simp [Recipe.finish, same] at ok

/-- Two actions share an initially known or open whole type. Each completed
action returns its equations before the next action starts. -/
def sequenceSharedActions (header : Option Ty) (first next : Program) : Option (Option Ty) := do
  let a ← execute header first
  let update ← adopt (anchors header a.fills)
  let b ← execute update next
  adopt (anchors update b.fills)

def strictReader := Program.inspect (.give .invoke) (.give .invoke)
def resultSupplier (t : Ty) := Program.relate (.fixed t) (.give .invoke)
def orderSharedActions (outerFirst : Bool) (header : Option Ty) (outer inner : Program) :=
  if outerFirst then sequenceSharedActions header outer inner else sequenceSharedActions header inner outer

private theorem strict_first_without_evidence (t : Ty) : sequenceSharedActions none strictReader (resultSupplier t) = none := rfl

private theorem returned_evidence_before_read (t : Ty) : sequenceSharedActions none (resultSupplier t) strictReader = some (some t) := by
  by_cases h : t = .unit <;> simp [sequenceSharedActions, strictReader, resultSupplier, execute, adopt, anchors, h]

/-- The order function sees the same public input for both arrangements
of the two private implementation bodies. -/
theorem opposite_open_action_orders {σ : Type} (observation : σ) (choose : σ → Bool) (t : Ty) :
    (orderSharedActions (choose observation) none strictReader (resultSupplier t) = some (some t)) ↔
    (orderSharedActions (choose observation) none (resultSupplier t) strictReader = none) := by
  cases choose observation <;>
    simp [orderSharedActions, strict_first_without_evidence, returned_evidence_before_read]

theorem known_shared_action_orders {σ : Type} (observation : σ) (choose : σ → Bool) (t : Ty) :
    orderSharedActions (choose observation) (some t) strictReader (resultSupplier t) = some (some t) ∧
    orderSharedActions (choose observation) (some t) (resultSupplier t) strictReader = some (some t) := by
  cases choose observation <;> by_cases ht : t = .unit <;>
    simp [orderSharedActions, sequenceSharedActions, strictReader, resultSupplier, execute, adopt, anchors, ht]

end Kio.Surface

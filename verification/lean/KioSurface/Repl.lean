import KioPrime.ResolvedCore
import KioSurface.Editor

namespace Kio.Repl
open Kio.Prime Kio.Editor

/- The visible modules are the least set containing the explicit roots
   and closed under local imports in the checked tree. -/
abbrev Graph := Nat → Nat → Prop
inductive Needs (imports : Graph) (root : Nat) : Nat → Prop where
  | here : Needs imports root root
  | dependency : Needs imports root a → imports a b → Needs imports root b

def visible (g : Graph) (roots : List Nat) (item : Nat) :=
  ∃ r ∈ roots, Needs g r item

theorem closure (edge : g a b) (seen : visible g roots a) : visible g roots b := by
  obtain ⟨r, present, fromRoot⟩ := seen
  exact ⟨r, present, .dependency fromRoot edge⟩

theorem least {keep : Nat → Prop} (initial : ∀ r ∈ roots, keep r)
    (closed : ∀ a b, keep a → g a b → keep b) (seen : visible g roots item) : keep item := by
  obtain ⟨r, present, path⟩ := seen
  induction path with
  | here => exact initial r present
  | dependency _ e ih => exact closed _ _ ih e

theorem add (g : Graph) (roots : List Nat) (new item : Nat) :
    visible g (new :: roots) item ↔ Needs g new item ∨ visible g roots item := by
  simp [visible]

def remaining (roots : List Nat) (target : Nat) := roots.filter (· != target)

theorem unload (g : Graph) (roots : List Nat) (target item : Nat) :
    visible g (remaining roots target) item ↔
      ∃ r ∈ roots, r ≠ target ∧ Needs g r item := by
  simp [visible, remaining, and_assoc]

theorem safe_unload (allowed : ∀ r ∈ roots, r ≠ target → ¬ Needs g r target) :
    ¬ visible g (remaining roots target) target := by
  rw [unload]
  rintro ⟨r, present, other, path⟩
  exact allowed r present other path

/- A candidate is publishable only after both analysis and selection
   have succeeded. No observation after failure may see part of it. -/
structure View (α : Type) where
  graph : Graph
  roots : List Nat
  checked : α

def attempt (prior : View α) (checked : Option β) (plan : β → Option (View α)) :=
  (checked.bind plan).getD prior

theorem failure (observe : View α → γ)
    (failed : checked = none ∨ ∀ x, checked = some x → plan x = none) :
    observe (attempt prior checked plan) = observe prior := by
  cases checked with
  | none => rfl
  | some x =>
    have bad := failed.resolve_left (by simp)
    simp [attempt, bad x rfl]

/- The private wrapper can be inserted anywhere in a site's lookup
   order. Its reserved identity has a name absent from every query. -/
theorem insert_fresh (names : Names) (before after : List Nat)
    (fresh : names wrapper ≠ word) :
    lookup names word (before ++ wrapper :: after) = lookup names word (before ++ after) := by
  induction before with
  | nil => simp [lookup, fresh]
  | cons _ _ ih => simp [lookup, ih]

def wrapped (wrapper : Nat) (s : Site) : Site :=
  { s with scope := wrapper :: s.scope }

def answers (names : Names) (sites : List Site) := sites.map (fun s => s.resolve names)

theorem same_bindings (fresh : ∀ s ∈ sites, names wrapper ≠ Site.text s) :
    answers names (sites.map (wrapped wrapper)) = answers names sites := by
  unfold answers
  rw [List.map_map]
  apply List.map_congr_left
  intro s mem
  exact insert_fresh names [] s.scope (fresh s mem)

theorem same_references (fresh : ∀ s ∈ sites, names wrapper ≠ Site.text s) :
    references names (sites.map (wrapped wrapper)) key =
      (references names sites key).map (wrapped wrapper) := by
  induction sites with
  | nil => rfl
  | cons s rest ih =>
    have h : (wrapped wrapper s).resolve names = s.resolve names :=
      insert_fresh names [] s.scope (fresh s (by simp))
    simp only [references, List.map_cons, List.filter_cons, h]
    rw [show List.filter (fun s => s.resolve names == some key) (rest.map (wrapped wrapper)) =
      _ from ih (fun x m => fresh x (List.mem_cons_of_mem _ m))]
    split <;> rfl

/-- The same elaborator consumes the selected bindings. The RHS of
    the synthetic let is checked before any local binder is introduced. -/
theorem query_type (elaborate : List (Option Nat) → Term)
    (fresh : ∀ s ∈ sites, names wrapper ≠ Site.text s) :
    infer atoms ks ctx (elaborate (answers names (sites.map (wrapped wrapper)))) = some t ↔
    HasType atoms ks ctx (elaborate (answers names sites)) t := by
  rw [same_bindings fresh]
  exact ⟨infer_sound _, infer_complete⟩

/-- Classify a query by the result of checking two possible wrappers.
    Rejection in both contexts is distinct from accepting an impure use. -/
inductive Verdict where | pureUse | impureUse | rejected
  deriving DecidableEq

def judge (pureOK ordinaryOK : Bool) : Verdict :=
  if pureOK then .pureUse else if ordinaryOK then .impureUse else .rejected

theorem purity (pureOK ordinaryOK : Bool) :
    (judge pureOK ordinaryOK = .pureUse ↔ pureOK = true) ∧
    (judge pureOK ordinaryOK = .impureUse ↔ pureOK = false ∧ ordinaryOK = true) ∧
    (judge pureOK ordinaryOK = .rejected ↔ pureOK = false ∧ ordinaryOK = false) := by
  cases pureOK <;> cases ordinaryOK <;> simp [judge]

/- Symbolic evaluation can continue around a host result. The flag
   records whether a residual is neutral, so applications of an opaque
   result stay neutral too. Abstractions are closures. -/
inductive Form : Term → Bool → Prop where
  | external : Form (.var i) true
  | unit : Form .unit false
  | pair : Form x a → Form y b → Form (.pair x y) false
  | lam : Form (.lam a b) false
  | tlam : Form (.tlam k b) false
  | apply : Form f true → Form x a → Form (.app f x) true
  | specialize : Form f true → Form (.tapp f a) true

def Stops (e : Term) := ∃ b, Form e b

inductive Step : Term → Term → Prop where
  | beta : Stops x → Step (.app (.lam a b) x) (b.substituteValue x)
  | typeBeta : Step (.tapp (.tlam k b) a) (b.substituteType 0 a)
  | bind : Stops r → Step (.letE r b) (b.substituteValue r)
  | left : Step l l' → Step (.pair l r) (.pair l' r)
  | right : Stops l → Step r r' → Step (.pair l r) (.pair l r')
  | callee : Step f g → Step (.app f x) (.app g x)
  | argument : Stops f → Step x y → Step (.app f x) (.app f y)
  | specialize : Step f g → Step (.tapp f a) (.tapp g a)
  | rhs : Step x y → Step (.letE x e) (.letE y e)

theorem compatible (step : Step x y) : CompatibleStep x y := by
  induction step with
  | beta _ => exact .valueHead .beta
  | typeBeta => exact .typeHead .beta
  | bind _ => exact .valueHead .letE
  | left _ ih => exact .pairLeft ih
  | right _ _ ih => exact .pairRight ih
  | callee _ ih => exact .appCallee ih
  | argument _ _ ih => exact .appArgument ih
  | specialize _ ih => exact .tappCallee ih
  | rhs _ ih => exact .letRhs ih

theorem progress (typed : HasType atoms ks ctx e t) : Stops e ∨ ∃ r, Step e r := by
  induction typed with
  | var => exact .inl ⟨_, .external⟩
  | unit => exact .inl ⟨_, .unit⟩
  | lam => exact .inl ⟨_, .lam⟩
  | tlam => exact .inl ⟨_, .tlam⟩
  | pair _ _ l r =>
    rcases l with ⟨_, x⟩ | ⟨_, h⟩
    · rcases r with ⟨_, y⟩ | ⟨_, h⟩
      · exact .inl ⟨_, .pair x y⟩
      · exact .inr ⟨_, .right ⟨_, x⟩ h⟩
    · exact .inr ⟨_, .left h⟩
  | app callee _ l r =>
    rcases l with ⟨flag, f⟩ | ⟨_, h⟩
    · rcases r with ⟨_, x⟩ | ⟨_, h⟩
      · cases flag with
        | true => exact .inl ⟨_, .apply f x⟩
        | false =>
          cases f <;> cases callee
          exact .inr ⟨_, .beta ⟨_, x⟩⟩
      · exact .inr ⟨_, .argument ⟨_, f⟩ h⟩
    · exact .inr ⟨_, .callee h⟩
  | tapp callee _ _ ih =>
    rcases ih with ⟨flag, f⟩ | ⟨_, h⟩
    · cases flag with
      | true => exact .inl ⟨_, .specialize f⟩
      | false =>
        cases f <;> cases callee
        exact .inr ⟨_, .typeBeta⟩
    · exact .inr ⟨_, .specialize h⟩
  | letE _ _ ih _ =>
    rcases ih with result | ⟨_, h⟩
    · exact .inr ⟨_, .bind result⟩
    · exact .inr ⟨_, .rhs h⟩

inductive Inspect : Term → Term → Prop where
  | finish : Stops e → Inspect e e
  | localStep : Step e r → Inspect r v → Inspect e v

theorem preserves (run : Inspect e v) (typed : HasType atoms ks ctx e t) :
    HasType atoms ks ctx v t ∧ Stops v := by
  induction run with
  | finish stop => exact ⟨typed, stop⟩
  | localStep step _ ih => exact ih ((compatible step).preserves typed)

theorem terminates (typed : HasType atoms ks ctx e t) : ∃ v, Inspect e v := by
  induction Normalization.strongNormalization typed with
  | intro e _ ih =>
    rcases progress typed with done | ⟨r, step⟩
    · exact ⟨_, .finish done⟩
    · have h := compatible step
      obtain ⟨_, run⟩ := ih r h (h.preserves typed)
      exact ⟨_, .localStep step run⟩

theorem inspect_query (elaborate : List (Option Nat) → Term)
    (fresh : ∀ s ∈ sites, names wrapper ≠ Site.text s)
    (typed : HasType atoms ks ctx (elaborate (answers names sites)) t) :
    ∃ v, Inspect (elaborate (answers names (sites.map (wrapped wrapper)))) v ∧
      HasType atoms ks ctx v t ∧ Stops v := by
  rw [same_bindings fresh]
  obtain ⟨v, run⟩ := terminates typed
  exact ⟨v, run, preserves run typed⟩

theorem stable (value : Form e b) (step : Step e r) : False := by
  induction value generalizing r with
  | external | unit | lam | tlam => cases step
  | pair _ _ l r =>
    cases step with
    | left h => exact l h
    | right _ h => exact r h
  | apply f _ l r =>
    cases step with
    | beta => cases f
    | callee h => exact l h
    | argument _ h => exact r h
  | specialize f ih =>
    cases step with
    | typeBeta => cases f
    | specialize h => exact ih h

theorem opaque_call (head : Form f true) (arg : Form x a) (run : Inspect (.app f x) v) :
    v = .app f x := by
  cases run with
  | finish => rfl
  | localStep step _ => exact (stable (.apply head arg) step).elim

end Kio.Repl

import KioPrime.ResolvedCore
import KioSurface.Editor

namespace Kio.Repl
open Kio.Prime Kio.Editor

/- A path key has the same identity in both inventories. A failed
   read is distinct from a successful read of an empty file. -/
def needsReload (checked disk : List Nat) (text : Nat → String)
    (read : Nat → Option String) (layoutValid : Bool) :=
  !layoutValid || (disk.any (fun p => !(checked.contains p) || read p != some (text p)) ||
    checked.any (fun p => !(disk.contains p)))

theorem unchanged {checked disk : List Nat} {text : Nat → String}
    {read : Nat → Option String} {layoutValid : Bool} :
    needsReload checked disk text read layoutValid = false ↔
      layoutValid = true ∧
      (∀ p, p ∈ disk ↔ p ∈ checked) ∧ (∀ p ∈ disk, read p = some (text p)) := by
  cases layoutValid <;> simp [needsReload]
  constructor
  · rintro ⟨forward, backward⟩
    exact ⟨fun p => ⟨fun h => (forward p h).1, backward p⟩, fun p h => (forward p h).2⟩
  · rintro ⟨keys, values⟩
    exact ⟨fun p h => ⟨(keys p).mp h, values p h⟩, fun p => (keys p).mpr⟩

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

/- In a prompt module, each node is one editable declaration. An explicit
   recursive group is a single node. Edges go from users to prerequisites. -/
def Ordered (g : Graph) (rank : Nat → Nat) :=
  ∀ a b, g a b → rank b < rank a

theorem prerequisite (valid : Ordered g rank) (path : Needs g a b) :
    rank b ≤ rank a := by
  induction path with
  | here => exact Nat.le_refl _
  | dependency _ edge ih => exact Nat.le_trans (Nat.le_of_lt (valid _ _ edge)) ih

theorem cycle (edge : g a b) (back : Needs g b a) : ¬ Ordered g rank := by
  intro valid
  exact Nat.not_lt_of_ge (prerequisite valid back) (valid _ _ edge)

/-- A recursive removal keeps the largest dependency-closed subset that
    excludes the selected declaration. -/
def survives (g : Graph) (removed item : Nat) := ¬ Needs g item removed

theorem removal_closed (keep : survives g removed a) (edge : g a b) :
    survives g removed b := by
  intro path
  apply keep
  clear keep
  induction path with
  | here => exact .dependency .here edge
  | dependency _ next ih => exact .dependency ih next

theorem removal_maximal {keep : Nat → Prop} (gone : ¬ keep removed)
    (closed : ∀ a b, keep a → g a b → keep b) (retained : keep item) :
    survives g removed item := by
  intro path
  apply gone
  exact least (roots := [item]) (by simp [retained]) closed ⟨item, by simp, path⟩

/- Restrict one successful expression to the requests for one prompt let.
   A request can select a different component each time. Forcing a fresh
   value can advance the evaluator's supply of residual binder names. -/
def projections {S V A : Type} (run : S → V × S) (slot : Option V)
    (state : S) : List (V → A) → List A × S × Nat
  | [] => ([], state, 0)
  | get :: rest =>
    let (v, next, cost) := match slot with
      | some value => (value, state, 0)
      | none => let (value, fresh) := run state
                (value, fresh, 1)
    let (answers, finalState, more) := projections run (some v) next rest
    (get v :: answers, finalState, cost + more)

theorem bound_projections {S V A : Type} (run : S → V × S) (v : V)
    (state : S) (uses : List (V → A)) :
    projections run (some v) state uses = (uses.map (· v), state, 0) := by
  induction uses with
  | nil => rfl
  | cons get rest ih => simp only [projections, ih, List.map_cons, Nat.zero_add]

theorem initializer_once {S V A : Type} (run : S → V × S) (state : S)
    (first : V → A) (rest : List (V → A)) :
    projections run none state (first :: rest) =
      ((first :: rest).map (· (run state).1), (run state).2, 1) := by
  simp only [projections, bound_projections, List.map_cons, Nat.add_zero]

/-- An edit leaves the facts for unrelated declarations unchanged if
    checking depends only on local text and selected prerequisites. -/
theorem unaffected {Fact : Type} {rank : Nat → Nat} (valid : Ordered g rank)
    (before after : Nat → Fact)
    (locality : ∀ i, i ≠ edited → (∀ j, g i j → before j = after j) → before i = after i)
    (keep : survives g edited i) : before i = after i := by
  suffices all : ∀ n j, rank j < n → survives g edited j → before j = after j from
    all (rank i + 1) i (Nat.lt_succ_self _) keep
  intro n
  induction n with
  | zero => intro j small; exact False.elim (Nat.not_lt_zero _ small)
  | succ n ih =>
    intro j small safe
    apply locality j
    · rintro rfl
      exact safe .here
    · intro k edge
      apply ih k _ (removal_closed safe edge)
      exact Nat.lt_of_lt_of_le (valid j k edge) (Nat.le_of_lt_succ small)

/- The checker supplies the verdict for one declaration when its
   prerequisites are available. The rank bound decreases on each edge.
   No previous answer participates in recovery. -/
def usable (g : Graph) (passes : Nat → Prop) : Nat → Nat → Prop
  | 0, _ => False
  | n + 1, i => passes i ∧ ∀ j, g i j → usable g passes n j

theorem recovery {passes : Nat → Prop} (valid : Ordered g rank)
    (enough : rank i < n) :
    usable g passes n i ↔ ∀ j, Needs g i j → passes j := by
  induction n generalizing i with
  | zero => exact False.elim (Nat.not_lt_zero _ enough)
  | succ n ih =>
    have lower : ∀ j, g i j → rank j < n := fun j edge =>
      Nat.lt_of_lt_of_le (valid i j edge) (Nat.le_of_lt_succ enough)
    rw [usable]
    constructor
    · rintro ⟨ok, all⟩ j path
      have reachable : j = i ∨ ∃ k, g i k ∧ Needs g k j := by
        induction path with
        | here => exact .inl rfl
        | dependency _ edge prev =>
          rcases prev with rfl | ⟨k, first, rest⟩
          · exact .inr ⟨_, edge, .here⟩
          · exact .inr ⟨k, first, .dependency rest edge⟩
      rcases reachable with rfl | ⟨k, first, rest⟩
      · exact ok
      · exact (ih (lower k first)).mp (all k first) j rest
    · intro all
      refine ⟨all i .here, ?_⟩
      intro j edge
      apply (ih (lower j edge)).mpr
      intro k path
      apply all
      induction path with
      | here => exact .dependency .here edge
      | dependency _ next prev => exact .dependency prev next

/- A visit adds one fresh consumer of existing modules. Its imports can
   include scratch even when scratch already depends on the visited file. -/
def visitGraph (g : Graph) (query : Nat) (imports : Nat → Prop) : Graph :=
  fun a b => g a b ∨ (a = query ∧ imports b)

theorem visit_isolated (fresh : ∀ a, ¬ g a query) (original : start ≠ query)
    (imports : Nat → Prop) :
    Needs (visitGraph g query imports) start finish ↔ Needs g start finish := by
  constructor
  · intro path
    have result : Needs g start finish ∧ finish ≠ query := by
      induction path with
      | here => exact ⟨.here, original⟩
      | dependency _ edge prev =>
        rcases edge with old | ⟨eq, _⟩
        · exact ⟨.dependency prev.1 old, fun eq => fresh _ (eq ▸ old)⟩
        · exact False.elim (prev.2 eq)
    exact result.1
  · intro path
    induction path with
    | here => exact .here
    | dependency _ edge prev => exact .dependency prev (.inl edge)

/- A draft is grouped by module. Each declaration binds a list of names
   and is kept or removed as a whole, including after leaving its module. -/
abbrev Drafts := Nat → List (List Nat)

def reviseDraft (drafts : Drafts) (owner : Nat) (next : List (List Nat)) : Drafts :=
  fun m => if m = owner then next else drafts m

theorem local_revision (drafts : Drafts) (owner : Nat) (next : List (List Nat)) :
    reviseDraft drafts owner next owner = next ∧
    ∀ m, m ≠ owner → reviseDraft drafts owner next m = drafts m := by
  exact ⟨ite_eq_left rfl, fun _ h => ite_eq_right h⟩

def afterSave (drafts : Drafts) (taken : Nat → Nat → Bool) : Drafts :=
  fun m => (drafts m).filter fun group => !(group.any (taken m))

theorem saved_priority (drafts : Drafts) (taken : Nat → Nat → Bool)
    (m : Nat) (group : List Nat) :
    group ∈ afterSave drafts taken m ↔
      group ∈ drafts m ∧ ∀ name ∈ group, taken m name = false := by
  simp [afterSave]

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

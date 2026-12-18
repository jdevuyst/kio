import KioPrime.AliasMembers

namespace Kio.Prime.AliasMembers.Scope

open Header

/-- An alias argument is either a bare parameter name or a shape
    that cannot forward one. The latter includes qualified names. -/
inductive Arg where
  | bare (name : Nat)
  | other
  deriving DecidableEq

abbrev Params := List (Nat × Kind)

def positional : Params → List Arg → Bool
  | [], [] => true
  | (n,_) :: ps, .bare m :: args => n == m && positional ps args
  | _, _ => false

theorem identity (ps : Params) (args : List Arg) :
    positional ps args = true ↔ args = ps.map (fun p => .bare p.1) := by
  induction ps generalizing args with
  | nil => cases args <;> simp [positional]
  | cons p ps ih =>
    cases args with
    | nil => simp [positional]
    | cons a args =>
      cases a <;> simp [positional, ih]
      exact fun _ => eq_comm

/-- A qualified name has a module alias, intervening path segments
    and a final name. A selective import may rename its source. -/
inductive Head where
  | bare (name : Nat)
  | qualified (name : Nat) (path : Path) (leaf : Nat)

def qualify (c : Path) : Head → Origin → Option Key
  | .bare _, .item p s => some (p,s)
  | .bare n, .localItem _ => some (c,n)
  | .qualified _ tail n, .qualifier p => some (p ++ tail,n)
  | _, _ => none

def first : Head → Nat
  | .bare n | .qualified n .. => n

/-- Keep the set of prior local types separate. A self import can
    make a name available through an import before its own definition. -/
structure Context where
  bindings : Header
  localTypes : List Nat

def eligible (env : Context) (c : Path) (k : Key) :=
  !k.1.isEmpty && (k.1 != c || k.2 ∈ env.localTypes)

def target (env : Context) (c : Path) (h : Head) :=
  ((find (first h) env.bindings).bind (qualify c h)).filter (eligible env c)

/-- The written import determines the provider. A renamed import
    still refers to its source spelling. -/
inductive Names (env : Context) (c : Path) : Head → Key → Prop where
  | localName : (n, .localItem i) ∈ env.bindings → Names env c (.bare n) (c,n)
  | selective : (n, .item p s) ∈ env.bindings → Names env c (.bare n) (p,s)
  | qualified : (n, .qualifier p) ∈ env.bindings →
      Names env c (.qualified n tail leaf) (p ++ tail,leaf)

theorem lookup {env : Context} (ok : admit env.bindings = true) :
    target env c h = some k ↔ Names env c h k ∧ eligible env c k = true := by
  rw [target, Option.filter_eq_some_iff]
  apply and_congr_left
  intro _
  rw [Option.bind_eq_some_iff]
  constructor
  · rintro ⟨o,found,hit⟩
    have mem := (member _ ok).mp found
    cases h <;> cases o <;> simp only [qualify, Option.some.injEq] at hit <;> cases hit
    · exact .selective mem
    · exact .localName mem
    · exact .qualified mem
  · intro hit
    cases hit with
    | localName m => exact ⟨_,(member _ ok).mpr m,rfl⟩
    | selective m => exact ⟨_,(member _ ok).mpr m,rfl⟩
    | qualified m => exact ⟨_,(member _ ok).mpr m,rfl⟩

/-- Even a self import must not give early access to a later local type. -/
theorem localTarget {env : Context} (seen : target env c h = some (c,n)) :
    n ∈ env.localTypes := by
  have vis := (Option.filter_eq_some_iff.mp seen).2
  exact (show c ≠ [] ∧ n ∈ env.localTypes by simpa [eligible] using vis).2

structure Extension (env more : Context) : Prop where
  old : admit env.bindings = true
  new : admit more.bindings = true
  add : env.bindings ⊆ more.bindings
  locals : env.localTypes ⊆ more.localTypes

theorem retained (e : Extension env more) (seen : target env c h = some k) :
    target more c h = some k := by
  obtain ⟨hit,vis⟩ := Option.filter_eq_some_iff.mp seen
  obtain ⟨o,look,chosen⟩ := Option.bind_eq_some_iff.mp hit
  apply Option.filter_eq_some_iff.mpr
  refine ⟨Option.bind_eq_some_iff.mpr ⟨o,keep e.old e.new e.add look,chosen⟩,?_⟩
  simp only [eligible, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at vis ⊢
  exact ⟨vis.1,vis.2.imp_right (fun h => e.locals h)⟩

/-- Index only nominal declarations and path-shaped aliases. The
    header at each key contains the imports and declarations in scope
    at that definition, including members of its recursive group. -/
inductive Definition where
  | nominal (kinds : List Kind)
  | alias (params : Params) (head : Head) (args : List Arg)

def node (env : Context) (c : Path) : Definition → Option Node
  | .nominal bs => some (.nominal bs)
  | .alias ps h args =>
    if positional ps args then
      (target env c h).map fun k => .alias k (ps.map Prod.snd)
    else none

theorem exactEdge (ps : Params) (h : Head) (args : List Arg) :
    node env c (.alias ps h args) = some (.alias k bs) ↔
      args = ps.map (fun p => .bare p.1) ∧ target env c h = some k ∧ bs = ps.map Prod.snd := by
  obtain ⟨p,n⟩ := k
  simp [node, identity, Option.map_eq_some_iff]
  grind

abbrev Source := Key → Option Definition
abbrev Scopes := Key → Context

def graph (defs : Source) (scopes : Scopes) : Table :=
  fun k => (defs k).bind (node (scopes k) k.1)

theorem extend {defs defs' : Source} {scopes scopes' : Scopes}
    (add : ∀ k d, defs k = some d → defs' k = some d)
    (more : ∀ k, Extension (scopes k) (scopes' k)) :
    ∀ k d, graph defs scopes k = some d → graph defs' scopes' k = some d := by
  intro k d hit
  obtain ⟨decl,lookup,built⟩ := Option.bind_eq_some_iff.mp hit
  apply Option.bind_eq_some_iff.mpr
  refine ⟨decl,add k decl lookup,?_⟩
  cases decl with
  | nominal => exact built
  | alias ps h args =>
    simp only [node] at built ⊢
    split at built
    · rename_i yes
      obtain ⟨dst,selected,eq⟩ := Option.map_eq_some_iff.mp built
      rw [ite_eq_left yes, retained (more k) selected, Option.map_some, eq]
    · cases built

end Kio.Prime.AliasMembers.Scope

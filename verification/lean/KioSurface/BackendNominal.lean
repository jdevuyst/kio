import KioPrime.AliasScope
import KioSurface.BackendErasure

namespace Kio.Backend.Typed.Nominal

open Kio.Prime.Header Erasure

structure Decl where
  outer : Visibility
  constructorVis : Visibility
  projectorVis : Visibility

inductive Surface where
  | opaqueType | make | read | both
  deriving DecidableEq

def exported : Visibility → Bool
  | .all => true
  | _ => false

def select (bridge : Bool) (d : Decl) : Option Surface :=
  if bridge && exported d.outer then
    match exported d.constructorVis, exported d.projectorVis with
    | false, false => some .opaqueType
    | true, false => some .make
    | false, true => some .read
    | true, true => some .both
  else none

def constructor : Option Surface → Bool
  | some .make | some .both => true
  | _ => false

def projector : Option Surface → Bool
  | some .read | some .both => true
  | _ => false

def payload : Option Surface → Bool
  | none | some .opaqueType => false
  | _ => true

theorem exactSurface (b : Bool) (d : Decl) :
    ((select b d).isSome = true ↔ b = true ∧ d.outer = .all) ∧
    (constructor (select b d) = true ↔ b = true ∧ d.outer = .all ∧ d.constructorVis = .all) ∧
    (projector (select b d) = true ↔ b = true ∧ d.outer = .all ∧ d.projectorVis = .all) ∧
    (payload (select b d) = true ↔ b = true ∧ d.outer = .all ∧
      (d.constructorVis = .all ∨ d.projectorVis = .all)) := by
  obtain ⟨o, c, p⟩ := d
  cases b <;> cases o <;> cases c <;> cases p <;>
    simp [select, exported, constructor, projector, payload]

abbrev Inventory := Path → Nat → Option Decl

def site (bridge : Path → Bool) (decls : Inventory) (p : Path) (i : Nat) :=
  (decls p i).bind (select (bridge p))

theorem stable {w w' : Inventory} {b b' : Path → Bool}
    (add : ∀ p i d, w p i = some d → w' p i = some d)
    (retain : ∀ p, b p = true → b' p = true)
    (seen : site b w p i = some s) : site b' w' p i = some s := by
  obtain ⟨d, lookup, eq⟩ := Option.bind_eq_some_iff.mp seen
  have on : b p = true := ((exactSurface _ d).1.mp (by rw [eq]; rfl)).1
  simp only [site, add _ _ _ lookup, Option.bind_some, retain p on, ← on]
  exact eq

/-- Importing an alias changes the route to the declaration. The host
    gets the terminal declaration's independently selected bridge surface. -/
def via (head : Option Resolved) (w : Kio.Prime.AliasMembers.Table)
    (keys : List Kio.Prime.AliasMembers.Key) (bridge : Path → Bool) (decls : Inventory) :=
  (Kio.Prime.AliasMembers.through w keys head).bind fun r =>
    (site bridge decls r.1.1 r.1.2).map fun s => (r.1, s)

open Kio.Prime.AliasMembers in
theorem terminalSurface {w : Table} {owner : Key}
    (all : Covers w keys) (alias : w (p,n) = some (.alias y ks)) :
    via (some (.imported p n d)) w keys bridge decls = some (owner,s) ↔
      (∃ kinds, Reaches w (p,n) (owner,kinds)) ∧
      site bridge decls owner.1 owner.2 = some s := by
  simp only [via, through, Option.bind_eq_some_iff, Option.map_eq_some_iff]
  constructor
  · rintro ⟨⟨actual,kinds⟩,hit,surface,chosen,eq⟩
    cases eq
    exact ⟨⟨kinds, (indexed all alias _).mp hit⟩,chosen⟩
  · rintro ⟨⟨kinds,reached⟩,chosen⟩
    exact ⟨_,(indexed all alias _).mpr reached,s,chosen,rfl⟩

open Kio.Prime.AliasMembers in
theorem sameOwner {result : Key × Surface} {defs defs' : Scope.Source}
    {scopes scopes' : Scope.Scopes} {decls decls' : Inventory}
    {b b' : Path → Bool} (grow : Grows heads heads')
    (ok : admit env = true) (also : admit more = true) (add : env ⊆ more)
    (definitions : ∀ k d, defs k = some d → defs' k = some d)
    (contexts : ∀ k, Scope.Extension (scopes k) (scopes' k))
    (old : Covers (Scope.graph defs scopes) before) (new : Covers (Scope.graph defs' scopes') after)
    (selected : resolve heads env locals c use = some (.imported p n d))
    (alias : (Scope.graph defs scopes) (p,n) = some (.alias y ks))
    (keep : ∀ p i d, decls p i = some d → decls' p i = some d)
    (retain : ∀ p, b p = true → b' p = true)
    (hit : via (resolve heads env locals c use) (Scope.graph defs scopes) before b decls = some result) :
    via (resolve heads' more locals c use) (Scope.graph defs' scopes') after b' decls' = some result := by
  obtain ⟨r,path,chosen⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨s,seen,rfl⟩ := Option.map_eq_some_iff.mp chosen
  have later := survives grow ok also add (Scope.extend definitions contexts) old new selected alias path
  rw [via, later, Option.bind_some, stable keep retain seen]
  rfl

/-- Resource labels describe the values legitimately available to an
    ordinary client. They can include handles returned by another export.
    Projection and construction have independent closure conditions. -/
structure Access (V : Type) where
  box : Raw V → Prop
  content : Raw V → Prop

def Permitted (s : Option Surface) (a : Access V)
    (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V)) :=
  (constructor s = true → ∀ x, a.content x → a.box (packBox x)) ∧
  (projector s = true → ∀ x, a.box x → ∃ y, openBox x = some y ∧ a.content y)

def leaf (a : Access V) : Params (fun _ => Unit) V :=
  fun i _ v => if i = 0 then a.box v else a.content v

/-- A client may use products, sums and functions, including higher order
    callbacks. All supplied operations have to respect the available
    values. There is no assumption that the client's result does so. -/
theorem confinement (h : Host V) (a : Access V) (d : Expr g (.param i))
    (x : Value (fun _ => Unit) g) (args out : Raw V)
    (allowed : Represents h (leaf a) g x args) (run : Runs h (lower d) args out) :
    if i = 0 then a.box out else a.content out := by
  obtain ⟨w, got, valid⟩ := correct d allowed
  rw [unique run got]
  exact valid

def operation (enabled : Bool) (dom cod : Nat) : Shape :=
  if enabled then .arrow (.param dom) (.param cod) else .unit

def methods (s : Option Surface) : Shape :=
  .pair (operation (constructor s) 1 0) (operation (projector s) 0 1)

def trivialOp (b : Bool) (i j : Nat) : Value (fun _ => Unit) (operation b i j) :=
  match b with
  | true => fun _ => ()
  | false => ()

def nativeOp (b : Bool) (index : Nat) : Raw V :=
  if b then .host index else .unit

def provided (s : Option Surface) : Raw V :=
  .pair (nativeOp (constructor s) 0) (nativeOp (projector s) 1)

def operations (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V)) : Host V
  | 0, x => some (packBox x)
  | 1, x => openBox x
  | _, _ => none

theorem supports (a : Access V) (grant : Permitted s a packBox openBox) :
    Represents (operations packBox openBox) (leaf a) (methods s)
      (trivialOp (constructor s) 1 0, trivialOp (projector s) 0 1) (provided s) := by
  refine ⟨_, _, rfl, ?_, ?_⟩
  · cases h : constructor s with
    | false => rfl
    | true =>
      intro _ x allowed
      exact ⟨packBox x, .host rfl, grant.1 h x allowed⟩
  · cases h : projector s with
    | false => rfl
    | true =>
      intro _ x allowed
      obtain ⟨v, got, ok⟩ := grant.2 h x allowed
      exact ⟨v, .host got, ok⟩

theorem client (a : Access V) (grant : Permitted s a packBox openBox)
    (d : Expr (.pair (methods s) g) (.param i))
    (x : Value (fun _ => Unit) g) (inputs out : Raw V)
    (allowed : Represents (operations packBox openBox) (leaf a) g x inputs)
    (run : Runs (operations packBox openBox) (lower d) (.pair (provided s) inputs) out) :
    if i = 0 then a.box out else a.content out :=
  confinement _ a d (_, x) _ out ⟨_, _, rfl, supports a grant, allowed⟩ run

theorem privateConstructor (s : Option Surface) (closed : constructor s = false)
    (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V)) :
    Permitted s ⟨fun _ => False, fun _ => True⟩ packBox openBox := by
  simp [Permitted, closed]

theorem privateProjector (s : Option Surface) (closed : projector s = false)
    (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V)) :
    Permitted s ⟨fun _ => True, fun _ => False⟩ packBox openBox := by
  simp [Permitted, closed]

theorem noFabrication (absent : constructor s = false)
    (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V))
    (d : Expr (.pair (methods s) (.param 1)) (.param 0)) (input out : Raw V) :
    ¬ Runs (operations packBox openBox) (lower d) (.pair (provided s) input) out :=
  fun run => client _ (privateConstructor s absent packBox openBox) d () input out
    (by simp [Represents, leaf]) run

theorem noProjection (absent : projector s = false)
    (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V))
    (d : Expr (.pair (methods s) (.param 0)) (.param 1)) (input out : Raw V) :
    ¬ Runs (operations packBox openBox) (lower d) (.pair (provided s) input) out :=
  fun run => client _ (privateProjector s absent packBox openBox) d () input out
    (by simp [Represents, leaf]) run

theorem cannotBuild (absent : constructor s = false) :
    ¬ Nonempty (Expr (.pair (methods s) (.param 1)) (.param 0)) := by
  rintro ⟨d⟩
  have op := supports _ (privateConstructor s absent (id : Raw Unit → _) some)
  have input : Represents (operations id some)
      (leaf (V := Unit) ⟨fun _ => False, fun _ => True⟩) (.param 1) () .unit := by
    simp [Represents, leaf]
  obtain ⟨out, run, _⟩ := correct (ρ := fun _ => Unit) (V := Unit) (h := operations id some)
    d (e := (_, ())) (v := .pair (provided s) .unit) ⟨_, _, rfl, op, input⟩
  exact noFabrication absent id some d .unit out run

theorem cannotRead (absent : projector s = false) :
    ¬ Nonempty (Expr (.pair (methods s) (.param 0)) (.param 1)) := by
  rintro ⟨d⟩
  have op := supports _ (privateProjector s absent (id : Raw Unit → _) some)
  have input : Represents (operations id some)
      (leaf (V := Unit) ⟨fun _ => True, fun _ => False⟩) (.param 0) () .unit := by
    simp [Represents, leaf]
  obtain ⟨out, run, _⟩ := correct (ρ := fun _ => Unit) (V := Unit) (h := operations id some)
    d (e := (_, ())) (v := .pair (provided s) .unit) ⟨_, _, rfl, op, input⟩
  exact noProjection absent id some d .unit out run

def roundTrip : Expr (.pair (methods (some .both)) (.param 1)) (.param 1) :=
  .call (.right (.left .env)) (.call (.left (.left .env)) (.right .env))

theorem roundTripResult (packBox : Raw V → Raw V) (openBox : Raw V → Option (Raw V))
    (valid : openBox (packBox x) = some x) :
    Runs (operations packBox openBox) (lower roundTrip)
      (.pair (provided (some .both)) x) x := by
  have build : Runs (operations packBox openBox) .enter (.pair (.host 0) x) (packBox x) :=
    .host rfl
  have read : Runs (operations packBox openBox) .enter (.pair (.host 1) (packBox x)) x :=
    .host valid
  exact .call (.snd (.fst .env)) (.call (.fst (.fst .env)) (.snd .env) build) read

/-- A member pair operates on the very same witness, including when the
    payload family depends on a hidden type or value. -/
structure Carrier (W : Type) (F : W → Type) (V : Type) where
  wrap : ((w : W) × F w) → Raw V
  unwrap : Raw V → Option ((w : W) × F w)
  inverse : ∀ x, unwrap (wrap x) = some x

def visit {W V : Type} {F : W → Type} (c : Carrier W F V) (v : Raw V)
    (consumer : (w : W) → F w → R) : Option R :=
  (c.unwrap v).map (fun x => consumer x.1 x.2)

theorem sameWitness {W V : Type} {F : W → Type} (c : Carrier W F V)
    (w : W) (x : F w) (f : (u : W) → F u → R) :
    visit c (c.wrap ⟨w,x⟩) f = some (f w x) := by
  simp [visit, c.inverse]

end Kio.Backend.Typed.Nominal

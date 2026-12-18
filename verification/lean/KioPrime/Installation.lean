import KioPrime.Components
import KioPrime.Payloads

namespace Kio.Prime.Normalization.Installation

open Component Components Linkage Modules Positivity

variable {M : Type} {ar : M → Nat} {pick : Nat → Option M}

inductive Operation where
  | construct
  | project

/-- A single use of a member at its public type arguments. Only include
    the operations that are visible at this interface. -/
structure Request (ar : M → Nat) where
  key : Nat
  member : M
  args : Fin (ar member) → Ty
  op : Operation

def port (table : Payloads.Table ar pick) (r : Request ar) : Port :=
  let row := table r.member
  let t := Payloads.instanceType row r.args
  let p := Payloads.payload row r.args
  (r.key, match r.op with
    | .construct => p.scheme t
    | .project => .binary .arrow t (view p))

def operation (table : Payloads.Table ar pick) (r : Request ar) : Expr :=
  match r.op with
  | .construct => makeBox (table r.member).witnesses.length
  | .project => Primitive.unit

def install (table : Payloads.Table ar pick) (rs : List (Request ar)) (env : Nat → Expr) :=
  rs.foldr (fun r acc => Expr.cons (operation table r) acc) env

theorem block (table : Payloads.Table ar pick) (rs : List (Request ar))
    (withinScope : ∀ r ∈ rs, Within used (port table r).2)
    (a : Env) (ys : Layout) (env : Nat → Expr) :
    Supply pick a (Payloads.bodies table a) used (types ys) env
      (types (rs.map (port table) ++ ys)) (install table rs env) := by
  induction rs with
  | nil => exact .empty
  | cons r rest ih =>
    refine Supply.give (ih fun q h => withinScope q (List.mem_cons_of_mem _ h))
      (withinScope r (by simp)) ?_
    have both := Payloads.exports table r.member r.args a
    rcases r with ⟨key,m,args,op⟩
    cases op
    · exact both.1
    · exact both.2

theorem shapeIndependent {P : Type} (slots : SlotsOf ar) (a b : Env)
    (f : Payloads.Field ar pick P n r) :
    shape slots (Payloads.equation a f) = shape slots (Payloads.equation b f) := by
  induction f with
  | unit | bottom | external | param | bound => rfl
  | arrow _ _ l h | product _ _ l h | sum _ _ l h | apply _ _ l h =>
    simp only [Payloads.equation, shape, l, h]
  | all _ _ ih => simp only [Payloads.equation, shape, ih]
  | member _ m _ xs ih =>
    simp only [Payloads.equation, shape]
    congr 2
    funext i
    exact congrArg (fun sh => (slots m i, sh)) (ih i)

def Positive (index : Numbering ar) (fields : List (Component.Field ar))
    (table : Payloads.Table ar pick) (a : Env) :=
  let b := Payloads.bodies table a
  positiveBodies (localSlots index) (inferTable (rows index fields b)) b

theorem fixed (table : Payloads.Table ar pick) (index : Numbering ar)
    (fields : List (Component.Field ar)) (a b : Env) :
    Positive index fields table a = Positive index fields table b := by
  have same (m : M) : shape (localSlots index) (Payloads.bodies table a m) =
      shape (localSlots index) (Payloads.bodies table b m) := by
    unfold Payloads.bodies
    split <;> simp only [shape, shapeIndependent _ a b]
  simp only [Positive, positiveBodies, rows, same]

/-- Resolved groups arrive in dependency order. Each group has its
    own parameter numbering and its own set of recursive members. -/
inductive Resolved : Scope → Layout → (Nat → Expr) → Prop where
  | external (used : Scope) (ys : Layout) : Resolved used ys Expr.var
  | group {M : Type} {ar : M → Nat} {pick : Nat → Option M}
      (table : Payloads.Table ar pick) (rs : List (Request ar))
      (prior : Resolved used ys env)
      (fresh : Fresh used pick)
      {index : Numbering ar} {fields : List (Component.Field ar)}
      (numbered : covers index fields)
      (ok : Positive index fields table (fun _ => trivial))
      (withinScope : ∀ r ∈ rs, Within (add used pick) (port table r).2) :
      Resolved (add used pick) (rs.map (port table) ++ ys) (install table rs env)

theorem ready (resolved : Resolved used ys env) :
    ∃ a, Ready used a (types ys) env := by
  induction resolved with
  | external => exact ⟨_, start _ (fun _ => trivial) _⟩
  | group table rs _ fresh numbered ok withinScope ih =>
    obtain ⟨a, prev⟩ := ih
    obtain ⟨next,_,done⟩ := step prev fresh (Payloads.bodies table a) numbered
      ((fixed table _ _ _ a).mp ok) (block table rs withinScope a _ _)
    exact ⟨next, done⟩

theorem normalizes (resolved : Resolved used ys env)
    (checked : Admitted k ys us) (scope : needs ⊆ available ys us)
    (typed : infer k [] (types needs) e = some t) :
    Acc (fun u v => Unfolding.Reduce
      (Unfolding.definitions (Unfolding.imports env) (assemble ys us)) v u)
      (erase (e.renameValue (locate needs (available ys us)))) := by
  obtain ⟨_, envReady⟩ := ready resolved
  exact Components.client envReady checked scope typed

end Kio.Prime.Normalization.Installation

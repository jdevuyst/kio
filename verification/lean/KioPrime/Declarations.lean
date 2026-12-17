import KioPrime.ResolvedCore

namespace Kio.Prime.Normalization.Declarations
open Expr Candidate

/-- Names have been resolved to slots. An entry sees the previous slots
    with the most recent at zero. Type binders are local to its signature. -/
structure Entry where
  signature : Ty
  body : Term

def accepts (k : AtomKinds) (ctx : List Ty) : List Entry → Bool
  | [] => true
  | d :: ds =>
    decide (kindOf k [] d.signature = some .star) &&
    decide (infer k [] ctx d.body = some d.signature) &&
    accepts k (d.signature :: ctx) ds

def extend (ctx : List Ty) (ds : List Entry) :=
  ds.foldl (fun prev d => d.signature :: prev) ctx

def link (env : Nat → Expr) (ds : List Entry) :=
  ds.foldl (fun prev d => cons ((erase d.body).sub prev) prev) env

/-- Adding declarations preserves every earlier body including all of
    its resolved dependencies. No purity or closure condition is needed. -/
theorem stable (ctx : List Ty) (env : Nat → Expr) (ds more : List Entry) (i : Nat) :
    (extend ctx (ds ++ more))[i + more.length]? = (extend ctx ds)[i]? ∧
    link env (ds ++ more) (i + more.length) = link env ds i := by
  unfold extend link
  rw [List.foldl_append, List.foldl_append]
  generalize List.foldl _ _ ds = xs
  generalize List.foldl _ _ ds = ys
  induction more generalizing xs ys i with
  | nil => simp
  | cons d more ih =>
    rw [List.foldl_cons, List.foldl_cons, List.length_cons, ← Nat.add_assoc,
        Nat.add_right_comm i more.length 1]
    exact ih _ _ _

/-- Candidate lookup is total for use under substitution. An index outside
    the finite typing context can never be read by an accepted body. -/
def slot (a ρ : Env) (ctx : List Ty) (i : Nat) : Candidate :=
  match ctx[i]? with
  | some t => interpret a ρ t []
  | none => top

def Valid (a ρ : Env) (ctx : List Ty) (env : Nat → Expr) :=
  ∀ i, (slot a ρ ctx i).mem (env i)

theorem explicit (ok : infer k [] ctx e = some t) (a ρ : Env) :
    Checked (slot a ρ ctx) (erase e) (interpret a ρ t []) := by
  apply Checked.explicit (infer_sound e ok)
  intro i u h
  simp [slot, h]

theorem linked (ok : accepts k ctx ds = true) (valid : Valid a ρ ctx env) :
    Valid a ρ (extend ctx ds) (link env ds) := by
  induction ds generalizing ctx env with
  | nil => exact valid
  | cons d ds ih =>
    simp only [accepts, Bool.and_eq_true, decide_eq_true_eq] at ok
    apply ih ok.2
    intro i
    cases i with
    | zero => exact (explicit ok.1.2 a ρ).substitution valid
    | succ i => exact valid i

theorem imports (a ρ : Env) (ctx : List Ty) : Valid a ρ ctx var :=
  fun i => variable_mem _ i

theorem entry_normalizes (ok : accepts k ctx ds = true) (valid : Valid a ρ ctx env)
    (found : (extend ctx ds)[i]? = some t) :
    (interpret a ρ t []).mem (link env ds i) ∧
    Acc (fun u v => CoreStep v u) (link env ds i) := by
  have mem := linked ok valid i
  simp only [slot, found] at mem
  refine ⟨mem, ?_⟩
  have acc := ((interpret a ρ t []).sn mem).transGen
  clear mem found ok valid
  generalize link env ds i = x at *
  induction acc with
  | intro x _ ih => exact .intro _ fun y hy => ih y hy.contracts

theorem use_checked (ok : accepts k ctx ds = true) (valid : Valid a ρ ctx env)
    (body : Checked (slot a ρ (extend ctx ds)) e t) :
    t.mem (e.sub (link env ds)) :=
  body.substitution (linked ok valid)

end Kio.Prime.Normalization.Declarations

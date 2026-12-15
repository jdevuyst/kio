import KioPrime.Meaning

namespace Kio.Prime.Normalization
open Expr Candidate

def Realizes (a ρ : Env) (σ : Nat → Expr) (Γ : List Ty) : Prop :=
  ∀ i t, Γ[i]? = some t → (interpret a ρ t []).mem (σ i)

theorem Realizes.extend (env : Realizes a ρ σ Γ) (ok : (interpret a ρ t []).mem x) :
    Realizes a ρ (cons x σ) (t :: Γ) := by
  intro i u lookup
  cases i with
  | zero =>
    have : t = u := by simpa using lookup
    exact this ▸ ok
  | succ i => exact env i u lookup

theorem Realizes.lift (env : Realizes a ρ σ Γ) (y : Family) :
    Realizes a (cons y ρ) σ (Γ.map (liftAt 0)) := by
  intro i u lookup
  rw [List.getElem?_map] at lookup
  cases found : Γ[i]? with
  | none => simp [found] at lookup
  | some t =>
    have eq : liftAt 0 t = u := by simpa [found] using lookup
    rw [← eq, interp_lift _ _ (Inserted.head ρ y)]
    exact env _ _ found

theorem fundamental (typed : HasType kinds ks Γ e t) (env : Realizes a ρ σ Γ) :
    (interpret a ρ t []).mem ((erase e).sub σ) := by
  induction typed generalizing ρ σ with
  | var lookup => exact env _ _ lookup
  | unit => exact (arrow top top).sn (identity_mem top)
  | pair _ _ l r =>
    simp only [erase, pack, sub, delayed_sub]
    exact introPair (l env) (r env)
  | lam _ _ ih =>
    apply introArrow
    intro x hx
    rw [open_push]
    exact ih (env.extend hx)
  | tlam _ ih =>
    simp only [erase, delay, sub, delayed_sub]
    apply introDelay trivial
    exact fun y => ih (env.lift y)
  | app _ _ left right => exact (left env).2 _ (right env)
  | @letE _ _ _ arg expr result _ _ rhs body =>
    have f : (arrow (interpret a ρ arg []) (interpret a ρ result [])).mem
        (lam ((erase expr).sub (push σ))) := by
      apply introArrow
      intro x hx
      rw [open_push]
      exact body (env.extend hx)
    exact f.2 _ (rhs env)
  | @tapp _ _ _ _ _ arg _ _ _ repl ih =>
    rw [← subst_complete repl, interp_subst _ _ _ (Inserted.head ρ _)]
    exact Candidate.force (ih env) (interpret a ρ arg)

theorem strongNormalization (typed : HasType kinds ks Γ e t) :
    Acc (fun u v => CompatibleStep v u) e := by
  let ρ : Env := fun _ => trivial
  have env : Realizes ρ ρ var Γ := fun _ _ _ => variable_mem _ _
  have h := (interpret ρ ρ t []).sn (fundamental typed env)
  rw [sub_id] at h
  exact pullback erase (fun s => simulation s) h

theorem closedEvaluation (typed : HasType kinds ks [] e t) :
    ∃ v, Execution.Steps Execution.CBV e v ∧ PureValue v ∧ HasType kinds ks [] v t :=
  Execution.returnsValue (strongNormalization typed) typed

theorem noClosedBottom : ¬ HasType kinds ks [] e .bottom :=
  fun h => Execution.noClosedBottom (strongNormalization h) h

end Kio.Prime.Normalization

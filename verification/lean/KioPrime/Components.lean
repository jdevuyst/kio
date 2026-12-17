import KioPrime.Modules

namespace Kio.Prime.Normalization.Components

open Expr Declarations Unfolding Component Linkage Positivity

abbrev Scope := Nat → Prop

def Within (used : Scope) : Ty → Prop
  | .unit | .bottom | .bound _ => True
  | .atom i => used i
  | .binary _ a b => Within used a ∧ Within used b
  | .all _ body => Within used body

def Extends (used : Scope) (a next : Env) := ∀ i, used i → next i = a i

theorem unchanged (h : Extends used a next) (stable : Within used t) (ρ : Env) :
    interpret next ρ t = interpret a ρ t := by
  induction t generalizing ρ with
  | unit | bottom | bound => rfl
  | atom i => exact h i stable
  | binary op l r il ir => rw [interpret, interpret, il stable.1, ir stable.2]
  | all _ t ih =>
    simp only [interpret]
    funext _
    congr 1
    funext x
    rw [ih stable]

/-- Opaque imports have no body equation. A supplied constructor or
    projector must stay valid under all later choices for new atoms. -/
structure Ready (used : Scope) (a : Env) (ts : List Ty) (env : Nat → Expr) : Prop where
  valid : ∀ next, Extends used a next → ∀ ρ, Valid next ρ ts env
  lookup : ClosedImports env

theorem start (used : Scope) (a : Env) (ts : List Ty) : Ready used a ts var :=
  ⟨fun _ _ _ => Declarations.imports _ _ _, by intro i e h; contradiction⟩

variable {M : Type} {ar : M → Nat} {pick : Nat → Option M}

def add (used : Scope) (pick : Nat → Option M) : Scope :=
  fun i => used i ∨ ∃ m, pick i = some m

def Fresh (used : Scope) (pick : Nat → Option M) :=
  ∀ i, used i → pick i = none

theorem preserve (old : Ready used a ts env) (fresh : Fresh used pick)
    (x : Index ar → Candidate) :
    Ready (add used pick) (atoms pick a x) ts env := by
  refine ⟨fun next ext => old.valid next ?_, old.lookup⟩
  intro i h
  rw [ext i (.inl h)]
  funext xs
  simp [atoms, fresh i h]

inductive Supply (pick : Nat → Option M) (a : Env) (b : Body ar) (allowed : Scope)
    (ts : List Ty) (env : Nat → Expr) : List Ty → (Nat → Expr) → Prop where
  | empty : Supply pick a b allowed ts env ts env
  | give : Supply pick a b allowed ts env current values →
      Within allowed t → Provides pick a b t e →
      Supply pick a b allowed ts env (t :: current) (cons e values)

theorem supply (old : Ready used (atoms pick a x) ts env)
    (eq : Equation b x) (items : Supply pick a b used ts env types values) :
    Ready used (atoms pick a x) types values := by
  induction items with
  | empty => exact old
  | @give current prev t e _ stable member ih =>
    constructor
    · intro next extendsEnv ρ i
      cases i with
      | zero =>
        change (interpret next ρ t []).mem e
        rw [unchanged extendsEnv stable]
        exact realizes eq member ρ
      | succ i => exact ih.valid next extendsEnv ρ i
    · exact ih.lookup.push member

theorem step (old : Ready used a ts env) (fresh : Fresh used pick)
    (b : Body ar) (numbered : covers index fields)
    (ok : positiveBodies (localSlots index) (inferTable (rows index fields b)) b)
    (items : Supply pick a b (add used pick) ts env types values) :
    ∃ next, Extends used a next ∧ Ready (add used pick) next types values := by
  obtain ⟨x, eq⟩ := equations_hold b numbered ok
  refine ⟨atoms pick a x.get, ?_, supply (preserve old fresh _) eq items⟩
  intro i h
  funext xs
  simp [atoms, fresh i h]

open Modules

theorem client (importsReady : Ready used a (types ys) env)
    (checked : Admitted k ys us) (scope : needs ⊆ available ys us)
    (typed : infer k [] (types needs) e = some t) :
    Acc (fun u v => Reduce (definitions (Unfolding.imports env) (assemble ys us)) v u)
      (erase (e.renameValue (locate needs (available ys us)))) := by
  obtain ⟨accepted,layout⟩ := assembled checked
  let ρ : Env := fun _ => trivial
  have valid := importsReady.valid a (fun _ _ => rfl) ρ
  apply use accepted (fun i => marked (valid i)) importsReady.lookup.initial
  refine explicit (k := k) (t := t) ?_ a ρ
  rw [layout]
  exact infer_complete ((infer_sound _ typed).renameValue _ (covered scope))

end Kio.Prime.Normalization.Components

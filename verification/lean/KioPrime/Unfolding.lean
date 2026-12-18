import KioPrime.Linkage

namespace Kio.Prime.Normalization.Unfolding

open Expr Candidate Declarations

abbrev Table := Nat → Option Expr

/-- Insert a new slot, shifting the right-hand sides along with the indices.
    A local variable is opaque. A declaration sees only previous slots. -/
def extendTable (value : Option Expr) (δ : Table) : Table :=
  fun i => (cons value δ i).map (rename Nat.succ)

inductive Reduce : Table → Expr → Expr → Prop where
  | core : CoreStep e f → Reduce δ e f
  | lookup : δ i = some e → Reduce δ (var i) e
  | under : Reduce (extendTable none δ) e f → Reduce δ (lam e) (lam f)
  | left : Reduce δ e f → Reduce δ (app e a) (app f a)
  | right : Reduce δ e f → Reduce δ (app x e) (app x f)

/-- Inlining for free would translate a lookup into equality. Keep a
    beta redex for each use, even for a reference to another reference. -/
def mark (e : Expr) := Normalization.force (delay e)

theorem unmark (e : Expr) : Step (mark e) e := by
  have step := Step.beta (b := e.rename Nat.succ) (a := Primitive.unit)
  rw [open_shift] at step
  exact step

variable {c : Candidate}

theorem marked (h : c.mem e) : c.mem (mark e) :=
  Candidate.force (introDelay (family := fun _ : Unit => c) () (fun _ => h)) ()

def Models (δ : Table) (σ : Nat → Expr) :=
  ∀ i e, δ i = some e → Step (σ i) (e.sub σ)

theorem enter (h : Models δ σ) : Models (extendTable none δ) (push σ) := by
  intro i e found
  cases i with
  | zero => contradiction
  | succ i =>
    change (δ i).map (rename Nat.succ) = some e at found
    obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp found
    rw [delayed_sub]
    exact (h _ _ hx).rename _

theorem declare (h : Models δ σ) (e : Expr) :
    Models (extendTable (some e) δ) (cons (mark (e.sub σ)) σ) := by
  intro i y found
  cases i with
  | zero =>
    change some (e.rename Nat.succ) = some y at found
    cases found
    rw [sub_rename]
    exact unmark (e.sub σ)
  | succ i =>
    change (δ i).map (rename Nat.succ) = some y at found
    obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp found
    rw [sub_rename]
    exact h _ _ hx

theorem simulate (s : Reduce δ e f) (h : Models δ σ) :
    Contracts (e.sub σ) (f.sub σ) := by
  induction s generalizing σ with
  | core step => exact step.contracts.map (sub σ) (fun p => p.substitute _)
  | lookup found => exact Contracts.first (h _ _ found)
  | under _ ih => exact (ih (enter h)).map lam Step.body
  | left _ ih => exact (ih h).apply
  | right _ ih => exact (ih h).map (app _) Step.right

def definitions (δ : Table) (ds : List Entry) :=
  ds.foldl (fun prev d => extendTable (some (erase d.body)) prev) δ

def expansion (env : Nat → Expr) (ds : List Entry) :=
  ds.foldl (fun prev d => cons (mark ((erase d.body).sub prev)) prev) env

theorem expansion_ok (ok : accepts k ctx ds = true) (env : Valid a ρ ctx σ)
    (matchEnv : Models δ σ) :
    Valid a ρ (extend ctx ds) (expansion σ ds) ∧
    Models (definitions δ ds) (expansion σ ds) := by
  induction ds generalizing ctx σ δ with
  | nil => exact ⟨env, matchEnv⟩
  | cons d ds ih =>
    simp only [accepts, Bool.and_eq_true, decide_eq_true_eq] at ok
    refine ih ok.2 ?_ (declare matchEnv (erase d.body))
    intro i
    cases i with
    | zero => exact marked ((explicit ok.1.2 a ρ).substitution env)
    | succ i => exact env i

theorem normalizes (mem : c.mem (e.sub σ)) (h : Models δ σ) :
    Acc (fun u v => Reduce δ v u) e := by
  have acc := InvImage.accessible (fun x : Expr => x.sub σ) (c.sn mem).transGen
  clear mem
  induction acc with
  | intro _ _ ih => exact .intro _ fun y step => ih y (simulate step h)

theorem use (ok : accepts k ctx ds = true) (env : Valid a ρ ctx σ)
    (h : Models δ σ) (typed : Checked (slot a ρ (extend ctx ds)) e t) :
    Acc (fun u v => Reduce (definitions δ ds) v u) e := by
  obtain ⟨linked, sim⟩ := expansion_ok ok env h
  exact normalizes (typed.substitution linked) sim

open Nominal.Payload (count)
open Component Linkage Positivity

/-- A host slot stays opaque. The only reducible imports in a binding
    environment are the intrinsics, constructors and accessors. -/
def imports (env : Nat → Expr) : Table :=
  fun i => match env i with
    | .var _ => none
    | e => some e

private theorem closedDelay (n : Nat) (h : ∀ σ, e.sub σ = e) :
    ∀ σ, (delays n e).sub σ = delays n e := by
  induction n with
  | zero => exact h
  | succ n ih =>
    intro σ
    simp only [delays, delay, sub, delayed_sub, ih]

private theorem closedMember (member : Provides pick other b t e) :
    ∀ σ, e.sub σ = e := by
  induction member with
  | intrinsic binding => exact binding.closed
  | intro p _ =>
    cases count p with
    | zero => exact fun _ => rfl
    | succ n =>
      apply closedDelay
      intro σ
      simp only [sub, wrap, delay, delayed_sub, stages_sub]
      rfl
  | project => exact fun _ => rfl
  | generalize _ _ ih =>
    intro σ
    simp only [delay, sub, delayed_sub, ih]

def ClosedImports (env : Nat → Expr) :=
  ∀ i e, imports env i = some e → env i = e ∧ ∀ σ, e.sub σ = e

theorem ClosedImports.push (h : ClosedImports env) (member : Provides pick other b t e) :
    ClosedImports (cons e env) := by
  intro i item he
  cases i with
  | zero =>
    simp only [imports, cons] at he
    split at he
    · contradiction
    · cases he; exact ⟨rfl, closedMember member⟩
  | succ i => exact h _ _ he

theorem ClosedImports.initial (closed : ClosedImports env) :
    Models (imports env) (fun i => mark (env i)) := by
  intro i e he
  obtain ⟨rfl, h⟩ := closed i e he
  rw [h]
  exact unmark _

theorem initial (providers : Bindings pick other b ts env) :
    Models (imports env) (fun i => mark (env i)) := by
  apply ClosedImports.initial
  induction providers with
  | external => intro i e h; contradiction
  | prepend _ member ih => exact ih.push member

/-- Reductions can now interleave uses of earlier definitions with
    contractions in the body. No fully expanded term is an input. -/
theorem package (b : Body ar) (numbered : covers index fields)
    (ok : positiveBodies (localSlots index) (inferTable (rows index fields b)) b)
    (providers : Bindings pick other b ts env) (checked : accepts k ts ds = true)
    (typed : infer k [] (extend ts ds) e = some t) :
    Acc (fun u v => Reduce (definitions (imports env) ds) v u) (erase e) := by
  obtain ⟨x, eq⟩ := equations_hold b numbered ok
  let ρ : Env := fun _ => trivial
  have valid := ready (x := x.get) eq providers ρ
  exact use checked (fun i => marked (valid i)) (initial providers) (explicit typed _ _)

end Kio.Prime.Normalization.Unfolding

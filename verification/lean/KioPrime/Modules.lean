import KioPrime.Unfolding

namespace Kio.Prime.Normalization.Modules

open Expr Declarations

/-- Keys encode resolved origins. Equal types do not identify two imports. -/
abbrev Port := Nat × Ty
abbrev Layout := List Port
abbrev Code := List (Nat × Entry)

def types (xs : Layout) := xs.map Prod.snd

def locate (src dst : Layout) (i : Nat) : Nat :=
  match src[i]? with
  | none => 0
  | some port => dst.idxOf port

theorem origin (h : xs ⊆ ys) (seen : xs[i]? = some port) :
    ys[locate xs ys i]? = some port := by
  have existsAt := List.idxOf_lt_length_iff.mpr (h (List.mem_of_getElem? seen))
  simp only [locate, seen]
  rw [List.getElem?_eq_getElem existsAt, List.getElem_idxOf existsAt]

def Keeps (src dst : List Ty) (f : Nat → Nat) :=
  ∀ i t, src[i]? = some t → dst[f i]? = some t

theorem covered {xs ys : Layout} (h : xs ⊆ ys) :
    Keeps (types xs) (types ys) (locate xs ys) := by
  intro i t found
  simp only [types, List.getElem?_map] at *
  cases hi : xs[i]? with
  | none => simp [hi] at found
  | some p => simpa [origin h hi] using (show some p.snd = some t by simpa [hi] using found)

def move (f : Nat → Nat) : Code → List Entry
  | [] => []
  | (_, d) :: ds => { d with body := d.body.renameValue f } :: move (up f) ds

theorem accepted (ok : accepts k src (ds.map Prod.snd) = true) (h : Keeps src dst f) :
    accepts k dst (move f ds) = true := by
  induction ds generalizing src dst f with
  | nil => rfl
  | cons d ds ih =>
    rcases d with ⟨name, d⟩
    simp only [List.map_cons, move, accepts, Bool.and_eq_true, decide_eq_true_eq] at *
    refine ⟨⟨ok.1.1, infer_complete ((infer_sound _ ok.1.2).renameValue f h)⟩, ih ok.2 ?_⟩
    intro i t found
    cases i with
    | zero => exact found
    | succ i => exact h i t found

def after (ys : Layout) (ds : Code) :=
  ds.foldl (fun ctx defn => (defn.1, defn.2.signature) :: ctx) ys

theorem layout (ys : Layout) (ds : Code) (f : Nat → Nat) :
    extend (types ys) (move f ds) = types (after ys ds) := by
  induction ds generalizing ys f with
  | nil => rfl
  | cons d ds ih =>
    exact ih ((d.1,d.2.signature) :: ys) (up f)

def shift : Nat → (Nat → Nat) → Nat → Nat
  | 0, f => f
  | n+1, f => shift n (up f)

theorem shift_import (n i : Nat) (f : Nat → Nat) : shift n f (i+n) = f i+n := by
  induction n generalizing i f with
  | zero => rfl
  | succ n ih =>
    rw [shift, show i + (n+1) = (i+1)+n by omega, ih]
    change f i + 1 + n = _
    omega

theorem shift_local (h : i < n) (f : Nat → Nat) : shift n f i = i := by
  induction n generalizing f with
  | zero => omega
  | succ n ih =>
    rw [shift]
    by_cases lt : i < n
    · exact ih lt (up f)
    · have eq : i = n := by omega
      subst i
      simpa [up, cons] using shift_import n 0 (up f)

theorem sameBody (ds : Code) (env : Nat → Expr) (f : Nat → Nat) (i : Nat) :
    link env (move f ds) (shift ds.length f i) =
      link (fun j => env (f j)) (ds.map Prod.snd) i := by
  induction ds generalizing env f with
  | nil => rfl
  | cons d ds ih =>
    simp only [move, link, List.map_cons, List.foldl_cons, List.length_cons,
      shift, erase_rename, sub_rename]
    have lift (x : Expr) :
        (fun j => cons x env (up f j)) = cons x (fun j => env (f j)) := by
      funext j
      cases j <;> rfl
    unfold link at ih
    rw [ih, lift]

structure UnitPlan where
  needs : Layout
  code : Code

inductive Admitted (k : AtomKinds) : Layout → List UnitPlan → Prop where
  | done : Admitted k ys []
  | next : u.needs ⊆ ys →
      accepts k (types u.needs) (u.code.map Prod.snd) = true →
      Admitted k (after ys u.code) us → Admitted k ys (u :: us)

def assemble (ys : Layout) : List UnitPlan → List Entry
  | [] => []
  | u :: us => move (locate u.needs ys) u.code ++ assemble (after ys u.code) us

def available (ys : Layout) (us : List UnitPlan) :=
  us.foldl (fun ctx u => after ctx u.code) ys

theorem append (a b : List Entry) (x : accepts k ts a = true)
    (y : accepts k (extend ts a) b = true) : accepts k ts (a ++ b) = true := by
  induction a generalizing ts with
  | nil => exact y
  | cons d ds ih =>
    simp only [List.cons_append, accepts, Bool.and_eq_true] at *
    exact ⟨x.1, ih x.2 y⟩

theorem assembled (ok : Admitted k ys us) :
    accepts k (types ys) (assemble ys us) = true ∧
    extend (types ys) (assemble ys us) = types (available ys us) := by
  induction ok with
  | done => exact ⟨rfl, rfl⟩
  | next scope first _ ih =>
    rw [assemble]
    constructor
    · apply append _ _ (accepted first (covered scope))
      rw [layout]
      exact ih.1
    · have join (ts : List Ty) (a b : List Entry) :
          extend ts (a ++ b) = extend (extend ts a) b := by
        simp only [extend, List.foldl_append]
      rw [join, layout]
      exact ih.2

open Linkage Component Positivity

theorem normalizes (b : Body ar) (numbered : covers index fields)
    (ok : positiveBodies (localSlots index) (inferTable (rows index fields b)) b)
    (providers : Bindings pick other b (types ys) env)
    (checked : Admitted k ys us)
    (scope : needs ⊆ available ys us)
    (typed : infer k [] (types needs) e = some t) :
    Acc (fun u v => Unfolding.Reduce
      (Unfolding.definitions (Unfolding.imports env) (assemble ys us)) v u)
      (erase (e.renameValue (locate needs (available ys us)))) := by
  have parts := assembled checked
  apply Unfolding.package b numbered ok providers parts.1 (t := t)
  rw [parts.2]
  exact infer_complete ((infer_sound _ typed).renameValue _ (covered scope))

end Kio.Prime.Normalization.Modules

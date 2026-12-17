import KioPrime.Declarations
import KioPrime.PositivityRules

namespace Kio.Prime.Normalization.Component
open Positivity Candidate

/- The arity fixes the slots of each resolved nominal. Arguments denote
   families. Passing a constructor preserves its response to subsequent
   arguments. A proper type needs only the empty spine. Local binders
   are separate from the outer slots. -/
inductive Tree {M : Type} (arity : M → Nat) (P : Type) where
  | constant (value : Family)
  | param (slot : P)
  | bound (i : Nat)
  | arrow (left right : Tree arity P)
  | product (left right : Tree arity P)
  | sum (left right : Tree arity P)
  | all (body : Tree arity P)
  | hide (n : Nat) (body : Tree arity P)
  | apply (head arg : Tree arity P)
  | proper (body : Tree arity P)
  | member (m : M) (args : Fin (arity m) → Tree arity P)

variable {M P : Type} {arity : M → Nat}
abbrev Params (arity : M → Nat) (m : M) := Fin (arity m)
abbrev SlotsOf (arity : M → Nat) := (m : M) → Params arity m → Slot
abbrev Body (arity : M → Nat) := (m : M) → Tree arity (Params arity m)
abbrev Index (arity : M → Nat) := (m : M) × (Params arity m → Family)

def LE (f g : Family) := ∀ xs, Incl (f xs) (g xs)

def moves (v : Variance) (f g : Family) :=
  ∀ s, admits v s = true → directed LE s f g

inductive Change (slots : SlotsOf arity) (t : Table) : Index arity → Index arity → Prop where
  | args {m : M} {f g : Params arity m → Family} :
      (∀ i, moves (lookup t (slots m i)) (f i) (g i)) → Change slots t ⟨m, f⟩ ⟨m, g⟩

abbrev Mark (M P : Type) := Sum M P
abbrev ShapeOf (M P : Type) := Payload (Mark M P) Position

def spine (head : ShapeOf M P) : List (Slot × ShapeOf M P) → ShapeOf M P
  | [] => head
  | (s, arg) :: rest => spine (.node (.argument s) head arg) rest

def shape (slots : SlotsOf arity) : Tree arity P → ShapeOf M P
  | .constant _ | .bound _ => .fixed 0
  | .param i => .member (.inr i)
  | .arrow a b => .node .arrow (shape slots a) (shape slots b)
  | .product a b | .sum a b => .node .components (shape slots a) (shape slots b)
  | .all b | .hide _ b => .node .underBinder (shape slots b) (.fixed 0)
  | .apply h x => .node (.argument .unknown)
      (.node .abstractHead (shape slots h) (.fixed 0)) (shape slots x)
  | .proper b => shape slots b
  | .member m args => spine (.member (.inl m))
      (List.ofFn fun i => (slots m i, shape slots (args i)))

def evaluate (x : Index arity → Candidate) (params : P → Family) (ρ : Env) :
    Tree arity P → Family
  | .constant f => f
  | .param i => params i
  | .bound i => ρ i
  | .arrow a b => combine .arrow (evaluate x params ρ a) (evaluate x params ρ b)
  | .product a b => combine .product (evaluate x params ρ a) (evaluate x params ρ b)
  | .sum a b => combine .sum (evaluate x params ρ a) (evaluate x params ρ b)
  | .all b => fun _ => forallC fun v : Family => evaluate x params (Expr.cons v ρ) b []
  | .hide n b => fun _ => hidden n (fun vs => evaluate x params (vs.foldl (fun r v => Expr.cons v r) ρ) b [])
  | .apply h v => combine .apply (evaluate x params ρ h) (evaluate x params ρ v)
  | .proper b => fun _ => evaluate x params ρ b []
  | .member m args => fun _ => x ⟨m, fun i => evaluate x params ρ (args i)⟩

variable {slots : SlotsOf arity} {t : Table}

/-- A supplied constructor may already have consumed some arguments.
    Appending more arguments inside the callee must extend that prefix. -/
def specializeHead (head : Tree arity P) (xs : List (Tree arity P)) :=
  xs.foldl Tree.apply head

def inputs (x : Index arity → Candidate) (p : P → Family) (ρ : Env)
    (xs : List (Tree arity P)) :=
  xs.map fun t => evaluate x p ρ t []

theorem specialized (x : Index arity → Candidate) (p : P → Family) (ρ : Env)
    (head : Tree arity P) (xs : List (Tree arity P)) (tail : List Candidate) :
    evaluate x p ρ (specializeHead head xs) tail =
      evaluate x p ρ head (inputs x p ρ xs ++ tail) := by
  induction xs generalizing head with
  | nil => rfl
  | cons a xs ih => exact ih (.apply head a)

/-- The parameter at each recursive call site receives the whole
    remaining family. The body can apply it at different arguments. -/
theorem forward (x : Index arity → Candidate) (p : P → Family) (ρ : Env) (m : M)
    (heads : Params arity m → Tree arity P)
    (initial : Params arity m → List (Tree arity P)) :
    evaluate x p ρ (.member m fun j => specializeHead (heads j) (initial j)) [] =
      x ⟨m, fun j tail => evaluate x p ρ (heads j) (inputs x p ρ (initial j) ++ tail)⟩ := by
  simp only [evaluate]
  congr 2
  funext j tail
  exact specialized x p ρ _ _ _

theorem spine_head (args : List (Slot × ShapeOf M P))
    (h : Occurs (positions t) i head s) :
    Occurs (positions t) i (spine (M := M) (P := P) head args) s := by
  induction args generalizing head with
  | nil => exact h
  | cons a xs ih => exact ih (.left (a := .pos) rfl h)

theorem spine_arg {args : List (Slot × ShapeOf M P)}
    (mem : (slot, arg) ∈ args) (v : admits (lookup t slot) sign = true)
    (h : Occurs (positions t) i arg s) (head : ShapeOf M P) :
    Occurs (positions t) i (spine head args) (sign.times s) := by
  induction args generalizing head with
  | nil => contradiction
  | cons a xs ih =>
    rcases List.mem_cons.mp mem with eq | later
    · subst a
      exact spine_head xs (.right v h)
    · exact ih later _

theorem ordered (e : Tree arity P) (x y : Indexed (Change slots t))
    (p q : P → Family) (ρ : Env)
    (recOK : ∀ m s, Occurs (positions t) (.inl m) (shape slots e) s →
        directed (@Indexed.Below _ (Change slots t)) s x y)
    (paramOK : ∀ i s, Occurs (positions t) (.inr i) (shape slots e) s →
        directed LE s (p i) (q i)) :
    LE (evaluate x.get p ρ e) (evaluate y.get q ρ e) := by
  induction e generalizing x y p q ρ with
  | constant | bound => exact fun _ _ h => h
  | param i => exact paramOK i .pos .here
  | arrow a b ha hb =>
    intro _
    apply arrow_mono
    · apply ha y x q p ρ
      · intro m s h; cases s <;> exact recOK m _ (.left (a := .neg) rfl h)
      · intro i s h; cases s <;> exact paramOK i _ (.left (a := .neg) rfl h)
    · exact hb x y p q ρ (fun m _ h => recOK m _ (.right (a := .pos) rfl h))
        (fun i _ h => paramOK i _ (.right (a := .pos) rfl h)) []
  | product a b ha hb | sum a b ha hb =>
    have l := ha x y p q ρ (fun m _ h => recOK m _ (.left (a := .pos) rfl h))
      (fun i _ h => paramOK i _ (.left (a := .pos) rfl h)) []
    have r := hb x y p q ρ (fun m _ h => recOK m _ (.right (a := .pos) rfl h))
      (fun i _ h => paramOK i _ (.right (a := .pos) rfl h)) []
    first | exact fun _ => both_mono l r | exact fun _ => either_mono l r
  | all b ih =>
    exact fun _ => arrow_mono (fun _ h => h) (meet_mono fun v =>
      ih x y p q (Expr.cons v ρ) (fun m _ h => recOK m _ (.left (a := .pos) rfl h))
        (fun i _ h => paramOK i _ (.left (a := .pos) rfl h)) [])
  | hide n b ih =>
    exact fun _ => hidden_mono fun vs =>
      ih x y p q (vs.foldl (fun r v => Expr.cons v r) ρ)
        (fun m _ h => recOK m _ (.left (a := .pos) rfl h))
        (fun i _ h => paramOK i _ (.left (a := .pos) rfl h)) []
  | apply f a hf ha =>
    have fwd := ha x y p q ρ (fun m _ h => recOK m _ (.right (a := .pos) rfl h))
      (fun i _ h => paramOK i _ (.right (a := .pos) rfl h)) []
    have back := ha y x q p ρ
      (by intro m s h; cases s <;> exact recOK m _ (.right (a := .neg) rfl h))
      (by intro i s h; cases s <;> exact paramOK i _ (.right (a := .neg) rfl h)) []
    intro xs
    simp only [evaluate, combine, fwd.antisymm back]
    apply hf x y p q ρ
    · exact fun m _ h => recOK m _ (.left (a := .pos) rfl (.left (a := .pos) rfl h))
    · exact fun i _ h => paramOK i _ (.left (a := .pos) rfl (.left (a := .pos) rfl h))
  | proper _ ih => exact fun _ => ih x y p q ρ recOK paramOK []
  | member m args ih =>
    intro _
    have xy : Indexed.Below x y := recOK m .pos (spine_head _ .here)
    apply Indexed.reindex xy
    apply Change.args
    intro i s allowed
    have mem : (slots m i, shape slots (args i)) ∈
        List.ofFn (fun j => (slots m j, shape slots (args j))) := List.mem_ofFn.mpr ⟨i,rfl⟩
    cases s with
    | pos =>
      intro tail
      apply ih i x y p q ρ _ _ tail
      · exact fun m _ h => recOK m _ (spine_arg mem allowed h _)
      · exact fun j _ h => paramOK j _ (spine_arg mem allowed h _)
    | neg =>
      intro tail
      apply ih i y x q p ρ _ _ tail
      · intro m s h; cases s <;> exact recOK m _ (spine_arg mem allowed h _)
      · intro j s h; cases s <;> exact paramOK j _ (spine_arg mem allowed h _)

def marked (keep : Mark M P → Bool) : ShapeOf M P → Positivity.Shape
  | .fixed i => .fixed i
  | .member j => if keep j then .member 0 else .fixed 0
  | .node op a b => .node op (marked keep a) (marked keep b)

theorem selected {e : ShapeOf M P} {keep : Mark M P → Bool}
    (hit : keep i = true) (o : Occurs (positions t) i e s) :
    Occurs (positions t) 0 (marked keep e) s := by
  induction o with
  | here => simp only [marked, hit, ite_true]; exact .here
  | left h _ ih => exact .left h ih
  | right h _ ih => exact .right h ih

def recursive : Mark M P → Bool
  | .inl _ => true
  | .inr _ => false

def parameter {m : M} (i : Params arity m) : Mark M (Params arity m) → Bool
  | .inl _ => false
  | .inr j => decide (i = j)

def positiveBodies (slots : SlotsOf arity) (t : Table) (b : Body arity) :=
  ∀ m, check (positions t) .pos (marked recursive (shape slots (b m))) = true

def accurate (slots : SlotsOf arity) (t : Table) (b : Body arity) :=
  ∀ m i, Included
    (Positivity.infer (positions t) (marked (parameter i) (shape slots (b m))))
    (lookup t (slots m i))

def transform (b : Body arity) (correct : accurate slots t b)
    (x : Indexed (Change slots t)) : Indexed (Change slots t) where
  get idx := evaluate x.get idx.2 (fun _ => trivial) (b idx.1) []
  respects := by
    rintro _ _ ⟨h⟩
    apply ordered
    · intro _ s _; cases s <;> exact fun _ _ h => h
    · intro i s path
      apply h i s
      apply correct
      exact (Positivity.infer_iff _ _ _).mpr ⟨0, selected (by simp [parameter]) path⟩

theorem monotone (b : Body arity) (correct : accurate slots t b)
    (ok : positiveBodies slots t b) {x y : Indexed (Change slots t)}
    (le : Indexed.Below x y) : Indexed.Below (transform b correct x) (transform b correct y) := by
  rintro ⟨m, args⟩
  apply ordered
  · intro i s path
    cases s with
    | pos => exact le
    | neg => exact False.elim ((check_iff _ _).mp (ok m) ⟨0, selected rfl path⟩)
  · intro _ s _; cases s <;> exact fun _ _ h => h

abbrev Numbering (arity : M → Nat) := (m : M) → Params arity m → Nat
abbrev Field (arity : M → Nat) := (m : M) × Params arity m

def localSlots (index : Numbering arity) : SlotsOf arity :=
  fun m i => .localSlot (index m i)

def rows (index : Numbering arity) (fields : List (Field arity)) (b : Body arity) :=
  fields.map fun f => marked (parameter f.2) (shape (localSlots index) (b f.1))

def covers (index : Numbering arity) (fields : List (Field arity)) :=
  ∀ m i, fields[index m i]? = some ⟨m, i⟩

private theorem stable_sign {v : Variance} (stable : addSigns i v t = t) (inside : i < t.length) :
    Included v (lookup t (.localSlot i)) := by
  induction t generalizing i with
  | nil => simp at inside
  | cons x xs ih =>
    cases i with
    | zero =>
      have same : join x v = x := (List.cons.inj stable).1
      change Included v x
      intro s h
      rw [← same]
      exact (join_iff _ _ _).mpr (.inr h)
    | succ i => exact ih (List.cons.inj stable).2 (by simpa using inside)

theorem inferred (b : Body arity) (numbered : covers index fields) :
    accurate (localSlots index) (inferTable (rows index fields b)) b := by
  intro m i
  let rs := rows index fields b
  have atRow : rs[index m i]? =
      some (marked (parameter i) (shape (localSlots index) (b m))) := by
    simp only [rs, rows, List.getElem?_map, numbered m i]; rfl
  have inside : index m i < rs.length := (List.getElem?_eq_some_iff.mp atRow).choose
  have fixed := inferTable_stable rs (index m i) inside
  simp only [equations, atRow, Option.map_some, Option.getD_some] at fixed
  exact stable_sign fixed (by rw [inferTable_length]; exact inside)

/-- Obtain every equation simultaneously. The only positivity premise is
    the executable occurrence check on each tree at the computed table. -/
theorem equations_hold (b : Body arity) (numbered : covers index fields)
    (ok : positiveBodies (localSlots index) (inferTable (rows index fields b)) b) :
    ∃ x : Indexed (Change (localSlots index) (inferTable (rows index fields b))),
      ∀ m args, evaluate x.get args (fun _ => trivial) (b m) [] = x.get ⟨m, args⟩ := by
  let f := transform b (inferred b numbered)
  let closed y := Indexed.Below (f y) y
  let x := Indexed.infimum closed
  have least : ∀ y, closed y → Indexed.Below x y :=
    fun y hy _ _ h => h.2 ⟨y, hy⟩
  have fx : closed x := by
    intro i e h
    refine ⟨((f x).get i).sn h, ?_⟩
    rintro ⟨y, hy⟩
    exact hy i e (monotone b (inferred b numbered) ok (least y hy) i e h)
  have eq := Indexed.antisymm fx (least (f x) (monotone b (inferred b numbered) ok fx))
  refine ⟨x, fun m args => ?_⟩
  change (f x).get ⟨m, args⟩ = _
  rw [eq]

def application (head : Ty) (xs : List Ty) := xs.foldl (Ty.binary .apply) head

theorem applied (a ρ : Env) (head : Ty) (xs : List Ty) (rest : List Candidate) :
    interpret a ρ (application head xs) rest =
      interpret a ρ head (xs.map (fun t => interpret a ρ t []) ++ rest) := by
  induction xs generalizing head with
  | nil => rfl
  | cons x xs ih => exact ih (.binary .apply head x)

/-- Explicit type applications consume proper arguments. Defaulting a
    missing slot to top is unobservable at the stipulated arity. -/
def arguments (xs : List Candidate) (n : Nat) (i : Fin n) : Family :=
  fun _ => xs[i.val]?.getD top

def atoms (select : Nat → Option M) (other : Env) (x : Index arity → Candidate) : Env :=
  fun i xs => match select i with
    | none => other i xs
    | some m => x ⟨m, arguments xs (arity m)⟩

theorem arguments_exact (xs : List Ty) (h : xs.length = n)
    (i : Fin n) (a ρ : Env) (tail : List Candidate) :
    arguments (xs.map (fun t => interpret a ρ t [])) n i tail =
      interpret a ρ (xs[i.val]'(h.symm ▸ i.isLt)) [] := by
  have ok : i.val < xs.length := h.symm ▸ i.isLt
  simp only [arguments, List.getElem?_map, List.getElem?_eq_getElem ok, Option.map_some,
             Option.getD_some]

/-- The introduction rule depends on whether the outer declaration binds
    witnesses. A hidden constructor takes the body at the supplied witnesses.
    Its accessor returns the package with those witnesses hidden. -/
def Introduce (x : Index arity → Candidate) (p : P → Family)
    (nominal : Candidate) (body : Tree arity P) : Prop :=
  match body with
  | .hide n inner =>
    ∀ (ws : List Family), ws.length = n → ∀ Γ e,
      Checked Γ e (evaluate x p (ws.foldl (fun r v => Expr.cons v r) (fun _ => trivial)) inner []) →
      Checked Γ (wrap n e) nominal
  | other => ∀ Γ e, Checked Γ e (evaluate x p (fun _ => trivial) other []) →
      Checked Γ (.app Primitive.unit e) nominal

private theorem introduce (x : Index arity → Candidate) (p : P → Family)
    (body : Tree arity P) : Introduce x p (evaluate x p (fun _ => trivial) body []) body := by
  cases body <;> try exact fun _ _ => .box rfl
  case hide n inner =>
    intro ws size Γ e h
    subst n
    exact Checked.hide (p := fun vs =>
      evaluate x p (vs.foldl (fun r v => Expr.cons v r) (fun _ => trivial)) inner []) ws rfl h

/-- The resolved introduction and elimination rules work for all
    parameter families, including partially applied constructors. -/
theorem atFamilies (b : Body arity) (x : Index arity → Candidate)
    (eq : ∀ m p, evaluate x p (fun _ => trivial) (b m) [] = x ⟨m, p⟩)
    (m : M) (p : Params arity m → Family) :
    let nominal := x ⟨m, p⟩
    let payload := evaluate x p (fun _ => trivial) (b m) []
    nominal = payload ∧ Introduce x p nominal (b m) ∧
      ∀ Γ e, Checked Γ e nominal → Checked Γ (.app Primitive.unit e) payload := by
  dsimp only
  rw [← eq]
  exact ⟨rfl, introduce _ _ _, fun _ _ => .get rfl⟩

/-- Resolve a member at any explicit instantiation. Each occurrence uses
    the same simultaneous solution, including under a different binder. -/
theorem instantiate (b : Body arity) (numbered : covers index fields)
    (ok : positiveBodies (localSlots index) (inferTable (rows index fields b)) b)
    (select : Nat → Option M) (other : Env) :
    ∃ x : Index arity → Candidate,
      ∀ i m, select i = some m → ∀ (ρ : Env) (xs : List Ty) (size : xs.length = arity m),
        let a := atoms select other x
        let p := fun j : Fin (arity m) => fun _ : List Candidate =>
          interpret a ρ (xs[j.val]'(size.symm ▸ j.isLt)) []
        let nominal := interpret a ρ (application (.atom i) xs) []
        let payload := evaluate x p (fun _ => trivial) (b m) []
        nominal = payload ∧ Introduce x p nominal (b m) ∧
          ∀ Γ e, Checked Γ e nominal → Checked Γ (.app Primitive.unit e) payload := by
  obtain ⟨x, eq⟩ := equations_hold b numbered ok
  refine ⟨x.get, fun i m found ρ xs size => ?_⟩
  dsimp only
  let a := atoms select other x.get
  have arg := funext fun j => funext (arguments_exact xs size j a ρ)
  have unfoldApp : interpret a ρ (application (.atom i) xs) [] =
      x.get ⟨m, arguments (xs.map (fun t => interpret a ρ t [])) (arity m)⟩ := by
    rw [applied, List.append_nil]
    simp only [a, interpret, atoms, found]
  rw [unfoldApp, arg]
  exact atFamilies b x.get eq m _

end Kio.Prime.Normalization.Component

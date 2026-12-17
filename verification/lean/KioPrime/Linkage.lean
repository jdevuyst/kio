import KioPrime.Component

namespace Kio.Prime.Normalization.Linkage
open Expr Candidate Component Nominal.Payload

/- A constructor can escape as a value, be supplied just some of its
   hidden arguments or be used through an import. Link it at the full
   type in the context, before checking any of those uses. -/
def count : Nominal.Payload → Nat
  | .body _ => 0
  | .bind _ p => count p + 1

def inner : Nominal.Payload → Ty
  | .body t => t
  | .bind _ p => inner p

def stack (ρ : Env) (xs : List Family) := xs.foldl (fun r x => cons x r) ρ

def read (a ρ : Env) (p : Nominal.Payload) (xs : List Family) :=
  interpret a (stack ρ xs) (inner p) []

theorem scheme_eq (a ρ : Env) (p : Nominal.Payload) (t : Ty) :
    interpret a ρ (p.scheme t) [] = handler (count p) (read a ρ p) (interpret a ρ t []) := by
  induction p generalizing ρ t with
  | body => rfl
  | bind k p ih =>
    simp only [scheme, interpret, count, handler]
    apply congrArg forallC
    funext x
    rw [ih, interp_lift _ _ (Inserted.head ρ x)]
    rfl

private theorem lift_read (a : Env) (p : Nominal.Payload) (h : Inserted ρ τ i x)
    (xs : List Family) (size : xs.length = count p) :
    read a τ (p.lift i) xs = read a ρ p xs := by
  induction p generalizing ρ τ i xs with
  | body t =>
    have : xs = [] := List.eq_nil_of_length_eq_zero size
    subst xs
    exact congrFun (interp_lift a t h) []
  | bind k p ih =>
    cases xs with
    | nil => simp [count] at size
    | cons v vs => exact ih (h.next v) vs (Nat.succ.inj size)

private theorem same_handler {p q : List Family → Candidate}
    (h : ∀ xs, xs.length = n → p xs = q xs) (r : Candidate) :
    handler n p r = handler n q r := by
  induction n generalizing p q with
  | zero => simp only [handler, h [] rfl]
  | succ n ih =>
    simp only [handler]
    apply congrArg forallC
    exact funext fun _ => ih (fun xs size => h _ (congrArg Nat.succ size))

theorem answer_eq (a ρ : Env) (p : Nominal.Payload) :
    interpret a ρ (Nominal.answer p) [] = hidden (count p) (read a ρ p) := by
  have len (i : Nat) : count (p.lift i) = count p := by
    induction p generalizing i with
    | body => rfl
    | bind _ _ ih => exact congrArg Nat.succ (ih (i+1))
  have h (f : Family) :
      interpret a (cons f ρ) (Nominal.handler p) [] = handler (count p) (read a ρ p) (f []) := by
    rw [Nominal.handler, scheme_eq, len]
    exact same_handler (lift_read a p (Inserted.head ρ f)) _
  simp only [Nominal.answer, interpret, combine, h, cons, hidden, forallC]
  apply congrArg (arrow top)
  apply Incl.antisymm
  · intro e he
    exact introMeet top fun r => he.2 (fun _ => r)
  · intro e he
    exact introMeet trivial fun f => he.2 (f [])

def delays : Nat → Expr → Expr
  | 0, e => e
  | n+1, e => delay (delays n e)

private theorem supply {p : List Family → Candidate} {b : Candidate}
    (ok : ∀ xs, xs.length = n → (arrow (p xs) b).mem e) :
    (handler n p b).mem (delays n e) := by
  induction n generalizing p with
  | zero => exact ok [] rfl
  | succ n ih =>
    apply introDelay trivial
    exact fun x => ih (p := fun xs => p (x :: xs))
      fun xs size => ok (x :: xs) (congrArg Nat.succ size)

def makeBox : Nat → Expr
  | 0 => Primitive.unit
  | n+1 => delays (n+1) (lam (wrap (n+1) (var 0)))

def view : Nominal.Payload → Ty
  | .body t => t
  | p@(.bind _ _) => Nominal.answer p

theorem constructor (p : Nominal.Payload)
    (eq : interpret a ρ t [] = interpret a ρ (view p) []) :
    (interpret a ρ (p.scheme t) []).mem (makeBox (count p)) := by
  rw [scheme_eq, eq]
  cases p with
  | body u => exact identity_mem _
  | bind k p =>
    rw [view, answer_eq]
    apply supply
    intro xs size
    apply introArrow
    intro v hv
    have m := wrap_mem xs hv
    rw [size] at m
    change (hidden _ _).mem ((wrap (count p + 1) (var 0)).sub (cons v var))
    simp only [wrap, delay, Expr.sub, delayed_sub, stages_sub]
    exact m

private theorem stages_lift (n : Nat) (h : Contracts f g) :
    Contracts (stages n f) (stages n g) := by
  induction n generalizing f g with
  | zero => exact h
  | succ _ ih => exact ih h.apply

theorem discharge (n : Nat) (b v : Expr) :
    Contracts (app (stages n (delays n (lam b))) v) (b.openAt v) := by
  induction n with
  | zero => exact Contracts.first .beta
  | succ n ih =>
    exact (stages_lift n (Primitive.discard _ _)).apply.follow ih

/-- The linked entries contract to the typed accessor result, even after
    partial type application. A primitive step cannot vanish on erasure. -/
theorem expose (p : Nominal.Payload) (us : List Ty) (v : Term) (h : us.length = n+1) :
    Contracts (app Primitive.unit (app (stages (n+1) (makeBox (n+1))) (erase v)))
      (erase (Nominal.expose p us v)) := by
  rw [erase_expose, h]
  apply Contracts.thenStep .beta
  have a := discharge (n+1) (wrap (n+1) (var 0)) (erase v)
  simp only [openAt, wrap, delay, Expr.sub, delayed_sub, stages_sub] at a
  exact a

theorem direct (v : Expr) : Contracts (app Primitive.unit (app (makeBox 0) v)) v :=
  CoreStep.contracts .direct

variable {M P : Type} {ar : M → Nat}
def raiseBy : Nat → Ty → Ty
  | 0, t => t
  | n+1, t => liftAt 0 (raiseBy n t)

/-- A syntactic correspondence. The explicit type and the variance
    tree use the same slots, the same outer parameters and the same
    recursive applications. The first index counts local binders and
    the second counts pending applications. Public arguments are proper
    types. A witness cannot become a free parameter. -/
inductive Fits (pick : Nat → Option M) (other : Env) (args : P → Ty) :
    Nat → Nat → Ty → Tree ar P → Prop where
  | unit : Fits pick other args n 0 .unit (.constant trivial)
  | bottom : Fits pick other args n 0 .bottom (.constant (fun _ => meet id))
  | external : pick i = none → Fits pick other args n r (.atom i) (.constant (other i))
  | param : Fits pick other args n 0 (raiseBy n (args i)) (.param i)
  | bound : i < n → Fits pick other args n r (.bound i) (.bound i)
  | arrow : Fits pick other args n 0 s u → Fits pick other args n 0 t v →
      Fits pick other args n 0 (.binary .arrow s t) (.arrow u v)
  | product : Fits pick other args n 0 s u → Fits pick other args n 0 t v →
      Fits pick other args n 0 (.binary .product s t) (.product u v)
  | sum : Fits pick other args n 0 s u → Fits pick other args n 0 t v →
      Fits pick other args n 0 (.binary .sum s t) (.sum u v)
  | apply : Fits pick other args n (r+1) s u → Fits pick other args n 0 t v →
      Fits pick other args n r (.binary .apply s t) (.apply u v)
  | all : Fits pick other args (n+1) 0 t v → Fits pick other args n 0 (.all k t) (.all v)
  | member {m : M} {children : Fin (ar m) → Tree ar P} {xs : List Ty} (found : pick i = some m) (size : xs.length = ar m)
      (sub : ∀ j : Fin (ar m), Fits pick other args n 0
        (xs[j.val]'(size.symm ▸ j.isLt)) (children j)) :
      Fits pick other args n 0 (application (.atom i) xs) (.member m fun j => .proper (children j))

private theorem fromRight {motive : List Family → Prop} (xs : List Family)
    (nil : motive []) (snoc : ∀ xs x, motive xs → motive (xs ++ [x])) : motive xs := by
  rw [← List.reverse_reverse xs]
  generalize xs.reverse = ys
  induction ys with
  | nil => exact nil
  | cons y ys ih => rw [List.reverse_cons]; exact snoc _ y ih

private theorem skip (a ρ : Env) (xs : List Family) (t : Ty) :
    interpret a (stack ρ xs) (raiseBy xs.length t) = interpret a ρ t := by
  induction xs using fromRight with
  | nil => rfl
  | snoc xs x ih =>
    simp only [List.length_append, List.length_singleton, raiseBy, stack,
               List.foldl_append, List.foldl_cons, List.foldl_nil]
    rw [interp_lift _ _ (Inserted.head _ x)]
    exact ih

private theorem recent (ρ τ : Env) (xs : List Family) (ok : i < xs.length) :
    stack ρ xs i = stack τ xs i := by
  induction xs using fromRight generalizing i with
  | nil => contradiction
  | snoc xs x ih =>
    cases i with
    | zero => simp [stack, cons]
    | succ i =>
      simp only [stack, List.foldl_append, List.foldl_cons, List.foldl_nil]
      exact ih (by simpa using ok)

def supplied (a ρ : Env) (args : P → Ty) (i : P) : Family :=
  fun _ => interpret a ρ (args i) []

theorem corresponds (x : Index ar → Candidate) (ρ : Env)
    (h : Fits pick other args n r t (tree : Tree ar P)) (xs : List Family)
    (size : xs.length = n) (tail : List Candidate) (len : tail.length = r) :
    let a := atoms pick other x
    interpret a (stack ρ xs) t tail =
      evaluate x (supplied a ρ args) (stack (fun _ => trivial) xs) tree tail := by
  induction h generalizing xs tail with
  | unit | bottom => rfl
  | external h => simp only [interpret, atoms, h, evaluate]
  | bound lt => exact congrFun (recent _ _ _ (size.symm ▸ lt)) tail
  | param =>
    simp only [← size, List.eq_nil_of_length_eq_zero len, skip]
    rfl
  | arrow _ _ l r | sum _ _ l r | product _ _ l r =>
    simp only [interpret, evaluate, combine, l xs size [] rfl, r xs size [] rfl]
  | apply _ _ l r =>
    simp only [interpret, evaluate, combine, r xs size [] rfl]
    exact l xs size _ (congrArg Nat.succ len)
  | all _ ih =>
    simp only [interpret, evaluate]
    apply congrArg forallC
    funext y
    simpa only [stack, List.foldl_append, List.foldl_cons, List.foldl_nil] using
      ih (xs ++ [y]) (by simp [size]) [] rfl
  | @member i _ m children ts found sz _ ih =>
    simp only [applied, interpret, atoms, found, evaluate]
    congr 2
    funext j rest
    have lt : j.val < ts.length := sz.symm ▸ j.isLt
    have ok : j.val < (ts.map (fun t => interpret (atoms pick other x) (stack ρ xs) t [])).length := by
      simpa using lt
    simp only [arguments, List.getElem?_append_left ok,
               List.getElem?_map, List.getElem?_eq_getElem lt, Option.map_some, Option.getD_some]
    exact ih j xs size [] rfl

def shapeFor (p : Nominal.Payload) (e : Tree ar P) : Tree ar P :=
  match p with
  | .body _ => e
  | .bind _ _ => .hide (count p) e

def Equation (b : Body ar) (x : Index ar → Candidate) :=
  ∀ m args, evaluate x args (fun _ => trivial) (b m) [] = x ⟨m, args⟩

inductive Describes (pick : Nat → Option M) (other : Env) (b : Body ar) :
    Ty → Nominal.Payload → Prop where
  | slot {ts : List Ty} (found : pick i = some m) (size : ts.length = ar m)
      (matchesBody : Fits pick other (fun j : Fin (ar m) => ts[j.val]'(size.symm ▸ j.isLt))
        (count p) 0 (inner p) e)
      (field : b m = shapeFor p e) : Describes pick other b (application (.atom i) ts) p

theorem layout {b : Body ar} (eq : Equation b x) (fits : Describes pick other b t p) (ρ : Env) :
    let a := atoms pick other x
    interpret a ρ t [] = interpret a ρ (view p) [] := by
  cases fits with
  | @slot i m p e ts found size ok field =>
    dsimp only
    rw [applied, List.append_nil]
    let a := atoms pick other x
    let args := fun j : Fin (ar m) => ts[j.val]'(size.symm ▸ j.isLt)
    have agree : arguments (ts.map (fun t => interpret a ρ t [])) _ =
        supplied a ρ args := funext fun j => funext (arguments_exact ts size j a ρ)
    have lhs : interpret a ρ (.atom i) (ts.map (fun t => interpret a ρ t [])) =
        x ⟨m, supplied a ρ args⟩ := by simp only [interpret, a, atoms, found, agree]
    rw [lhs, ← eq, field]
    cases p with
    | body => exact (corresponds x ρ ok [] rfl [] rfl).symm
    | bind k p =>
      rw [view, answer_eq]
      unfold shapeFor
      rw [evaluate]
      unfold hidden
      apply congrArg forallC
      funext r
      exact congrArg (fun f => arrow f r)
        (same_handler (fun xs h => (corresponds x ρ ok xs h [] rfl).symm) r)

inductive Provides (pick : Nat → Option M) (other : Env) (b : Body ar) :
    Ty → Expr → Prop where
  | intro (p : Nominal.Payload) : Describes pick other b t p →
      Provides pick other b (p.scheme t) (makeBox (count p))
  | project : Describes pick other b t p →
      Provides pick other b (.binary .arrow t (view p)) Primitive.unit
  | generalize (k : Kind) : Provides pick other b t e →
      Provides pick other b (.all k t) (delay e)

/-- Importing a projector and importing a constructor are independent.
    Nothing here grants clients either one automatically. -/
inductive Bindings (pick : Nat → Option M) (other : Env) (b : Body ar) :
    List Ty → (Nat → Expr) → Prop where
  | external (ts : List Ty) : Bindings pick other b ts var
  | prepend (rest : Bindings pick other b ts env)
      (primitive : Provides pick other b t e) :
      Bindings pick other b (t :: ts) (cons e env)

theorem realizes (eq : Equation b x) (d : Provides pick other b t e) (ρ : Env) :
    (interpret (atoms pick other x) ρ t []).mem e := by
  induction d generalizing ρ with
  | intro p h => exact constructor p (layout eq h ρ)
  | project h =>
    simp only [interpret, combine, layout eq h ρ]
    exact identity_mem _
  | generalize _ _ ih => exact introDelay trivial (fun y => ih (cons y ρ))

theorem ready (eq : Equation b x) (d : Bindings pick other b ts env) (ρ : Env) :
    Declarations.Valid (atoms pick other x) ρ ts env := by
  induction d with
  | external => exact Declarations.imports _ _ _
  | prepend _ hd ih =>
    intro i
    cases i with
    | zero => exact realizes eq hd ρ
    | succ i => exact ih i

open Declarations Positivity

/-- In particular the semantic validity of constructor and accessor slots
    need not be a premise of open-module normalization. -/
theorem package (b : Body ar) (numbered : covers index fields)
    (ok : positiveBodies (localSlots index) (inferTable (rows index fields b)) b)
    (providers : Bindings pick other b ts env) (checked : accepts k ts ds = true)
    (entry : (extend ts ds)[i]? = some t) :
    Acc (fun u v => CoreStep v u) (link env ds i) := by
  obtain ⟨x, eq⟩ := equations_hold b numbered ok
  exact (entry_normalizes checked (ready (x := x.get) eq providers (fun _ => trivial)) entry).2

end Kio.Prime.Normalization.Linkage

import KioSurface.StructuralRecursion

namespace Kio.StructuralRecursion.Programs

/-- Monomorphic instances of the product and function types used by the helper.
    An atom stands for an interpreted Kio type. -/
inductive Ty where
  | atom (name : Nat)
  | prod (left right : Ty)
  | arr (domain result : Ty)

structure Atoms where
  carrier : Nat → Type
  good : (i : Nat) → carrier i → Prop
  fault : (i : Nat) → Fault → carrier i
  faultGood : ∀ i f, good i (fault i f)

def Val (a : Atoms) : Ty → Type
  | .atom i => a.carrier i
  | .prod l r => Val a l × Val a r
  | .arr l r => Val a l → Run (Val a r)

def Good (a : Atoms) : (t : Ty) → Val a t → Prop
  | .atom i, x => a.good i x
  | .prod l r, x => Good a l x.1 ∧ Good a r x.2
  | .arr l r, f => ∀ x, Good a l x → Computes (Good a r) (f x)

def neutral (a : Atoms) : (t : Ty) → Fault → Val a t
  | .atom i, e => a.fault i e
  | .prod l r, e => (neutral a l e, neutral a r e)
  | .arr _ r, e => fun _ => ret (neutral a r e)

theorem neutralGood (a : Atoms) (t : Ty) (e : Fault) : Good a t (neutral a t e) := by
  induction t with
  | atom i => exact a.faultGood i e
  | prod _ _ l r => exact ⟨l, r⟩
  | arr _ _ _ r => exact fun _ _ => ⟨_, rfl, r⟩

inductive Var : List Ty → Ty → Type where
  | here : Var (t :: ctx) t
  | there : Var ctx t → Var (u :: ctx) t

abbrev Env (a : Atoms) (ctx : List Ty) := ∀ {t}, Var ctx t → Val a t

def extend (env : Env a ctx) (x : Val a t) : Env a (t :: ctx)
  | _, .here => x
  | _, .there v => env v

def callbackTy (f s r : Ty) := Ty.arr (.prod f s) r
def stepTy (f s r : Ty) := Ty.arr (.prod (callbackTy f s r) (.prod f s)) r

/-- A helper expression may occur anywhere, including in its step expression.
    Other primitive operations arrive through the environment. -/
inductive Expr : List Ty → Ty → Type where
  | var : Var ctx t → Expr ctx t
  | lam : Expr (u :: ctx) t → Expr ctx (.arr u t)
  | app : Expr ctx (.arr u t) → Expr ctx u → Expr ctx t
  | pair : Expr ctx l → Expr ctx r → Expr ctx (.prod l r)
  | fst : Expr ctx (.prod l r) → Expr ctx l
  | snd : Expr ctx (.prod l r) → Expr ctx r
  | recur : Expr ctx f → Expr ctx s → Expr ctx (stepTy f s r) → Expr ctx r

variable (a : Atoms) (measure : (t : Ty) → Measures (Val a t))

def eval : Expr ctx t → Env a ctx → Run (Val a t)
  | .var v, env => ret (env v)
  | .lam body, env => ret (fun x => eval body (extend env x))
  | .app f x, env => bind (eval f env) fun fn => bind (eval x env) fn
  | .pair l r, env => bind (eval l env) fun x => bind (eval r env) fun y => ret (x, y)
  | .fst x, env => bind (eval x env) fun v => ret v.1
  | .snd x, env => bind (eval x env) fun v => ret v.2
  | @Expr.recur _ f _ r fuel state action, env =>
    bind (eval fuel env) fun initial =>
    bind (eval state env) fun input =>
    bind (eval action env) fun step =>
    enter (measure f) (neutral a r) (fun u s cb => step ((fun p => cb p.1 p.2), u, s)) initial input

theorem fundamental (e : Expr ctx t) (env : Env a ctx)
    (envOK : ∀ {u} (v : Var ctx u), Good a u (env v)) :
    Computes (Good a t) (eval a measure e env) := by
  induction e with
  | var v => exact ⟨_, rfl, envOK v⟩
  | lam _ body =>
    refine ⟨_, rfl, fun x hx => body (extend env x) ?_⟩
    intro u v
    cases v with
    | here => exact hx
    | there v => exact envOK v
  | app _ _ f x => exact computesBind (f env envOK) fun _ fn => computesBind (x env envOK) fn
  | pair _ _ l r =>
    exact computesBind (l env envOK) fun x hx => computesBind (r env envOK) fun y hy =>
      ⟨_, rfl, ⟨hx, hy⟩⟩
  | fst _ x => exact computesBind (x env envOK) fun _ hx => ⟨_, rfl, hx.1⟩
  | snd _ x => exact computesBind (x env envOK) fun _ hx => ⟨_, rfl, hx.2⟩
  | @recur _ f s r _ _ _ fuel state action =>
    apply computesBind (fuel env envOK)
    intro initial hi
    apply computesBind (state env envOK)
    intro input hs
    apply computesBind (action env envOK)
    intro step hstep
    apply computesEnter (fuelOK := Good a f) (stateOK := Good a s) _ (neutralGood a r) _ _ hi hs
    intro u st cb hu hst hcb
    apply hstep
    exact ⟨fun p hp => hcb p.1 p.2 hp.1 hp.2, hu, hst⟩

end Kio.StructuralRecursion.Programs

namespace Kio.Prime.Normalization

/-- The target of a strict simulation. Type abstractions also map to lambdas,
    so type beta is a real contraction even when its binder is unused. -/
inductive Expr where
  | var (i : Nat)
  | lam (b : Expr)
  | app (f a : Expr)
  deriving Repr, DecidableEq

namespace Expr

def cons (x : α) (xs : Nat → α) : Nat → α
  | 0 => x
  | i+1 => xs i

def up (f : Nat → Nat) := cons 0 (fun i => f i + 1)

def rename (f : Nat → Nat) : Expr → Expr
  | .var i => .var (f i)
  | .lam b => .lam (rename (up f) b)
  | .app a b => .app (rename f a) (rename f b)

def push (σ : Nat → Expr) := cons (Expr.var 0) (fun i => (σ i).rename Nat.succ)

def sub (σ : Nat → Expr) : Expr → Expr
  | .var i => σ i
  | .lam b => .lam (sub (push σ) b)
  | .app a b => .app (sub σ a) (sub σ b)

def openAt (b v : Expr) := b.sub (cons v var)

@[simp] theorem sub_id (e : Expr) : e.sub var = e := by
  have h : push var = var := by funext i; cases i <;> rfl
  induction e <;> simp_all [sub]

theorem rename_comp (e : Expr) (g f : Nat → Nat) :
    (e.rename f).rename g = e.rename (fun i => g (f i)) := by
  induction e generalizing f g with
  | var => rfl
  | app _ _ ih jh => simp only [rename, ih, jh]
  | lam _ ih =>
    have h : (fun i => up g (up f i)) = up (fun i => g (f i)) := by
      funext i; cases i <;> rfl
    simp only [rename, ih, h]

theorem rename_sub (e : Expr) (g : Nat → Nat) (σ : Nat → Expr) :
    (e.sub σ).rename g = e.sub (fun i => (σ i).rename g) := by
  induction e generalizing g σ with
  | var => rfl
  | app _ _ ih jh => simp only [sub, rename, ih, jh]
  | lam _ ih =>
    have h : (fun i => (push σ i).rename (up g)) = push (fun i => (σ i).rename g) := by
      funext i
      cases i with
      | zero => rfl
      | succ i => exact (rename_comp (σ i) (up g) Nat.succ).trans (rename_comp (σ i) Nat.succ g).symm
    simp only [sub, rename, ih, h]

theorem sub_rename (e : Expr) (σ : Nat → Expr) (f : Nat → Nat) :
    (e.rename f).sub σ = e.sub (fun i => σ (f i)) := by
  induction e generalizing f σ with
  | var => rfl
  | app _ _ ih jh => simp only [sub, rename, ih, jh]
  | lam _ ih =>
    have h : (fun i => push σ (up f i)) = push (fun i => σ (f i)) := by
      funext i; cases i <;> rfl
    simp only [sub, rename, ih, h]

theorem sub_comp (e : Expr) (σ τ : Nat → Expr) :
    (e.sub σ).sub τ = e.sub (fun i => (σ i).sub τ) := by
  induction e generalizing σ τ with
  | var => rfl
  | app _ _ ih jh => simp only [sub, ih, jh]
  | lam _ ih =>
    have h : (fun i => (push σ i).sub (push τ)) = push (fun i => (σ i).sub τ) := by
      funext i
      cases i with
      | zero => rfl
      | succ i => exact (sub_rename (σ i) (push τ) Nat.succ).trans (rename_sub (σ i) Nat.succ τ).symm
    simp only [sub, ih, h]

@[simp] theorem open_shift (e x : Expr) : openAt (e.rename Nat.succ) x = e := by
  simp [openAt, sub_rename, cons]

theorem open_push (e : Expr) (σ : Nat → Expr) (x : Expr) :
    (e.sub (push σ)).openAt x = e.sub (cons x σ) := by
  unfold openAt
  rw [sub_comp]
  congr 1
  funext i
  cases i with
  | zero => rfl
  | succ i => exact open_shift (σ i) x

theorem sub_open (b x : Expr) (σ : Nat → Expr) :
    (b.openAt x).sub σ = (b.sub (push σ)).openAt (x.sub σ) := by
  rw [open_push]
  unfold openAt
  rw [sub_comp]
  congr 1
  funext i
  cases i <;> rfl

inductive Step : Expr → Expr → Prop where
  | beta : Step (.app (.lam b) a) (b.openAt a)
  | body : Step b b' → Step (.lam b) (.lam b')
  | left : Step f f' → Step (.app f a) (.app f' a)
  | right : Step a a' → Step (.app f a) (.app f a')

theorem Step.substitute (h : Step a b) (σ : Nat → Expr) :
    Step (a.sub σ) (b.sub σ) := by
  induction h generalizing σ with
  | beta => rw [sub_open]; exact .beta
  | body _ ih => exact .body (ih _)
  | left _ ih => exact .left (ih _)
  | right _ ih => exact .right (ih _)

end Expr
end Kio.Prime.Normalization

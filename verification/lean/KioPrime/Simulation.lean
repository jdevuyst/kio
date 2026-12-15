import KioPrime.Candidates
import KioPrime.Execution

namespace Kio.Prime.Normalization
open Expr

theorem Expr.Step.rename (s : Step e u) (f : Nat → Nat) :
    Step (e.rename f) (u.rename f) := by
  have h (x : Expr) : x.rename f = x.sub (fun i => var (f i)) := by
    rw [← sub_id x, rename_sub, sub_id]
    rfl
  rw [h, h]
  exact s.substitute _

def delay (e : Expr) := lam (e.rename Nat.succ)
def force (e : Expr) := app e (lam (var 0))
def pack (x y : Expr) :=
  lam (app (app (var 0) (x.rename Nat.succ)) (y.rename Nat.succ))

def erase : Term → Expr
  | .var i => var i
  | .unit => lam (var 0)
  | .pair a b => pack (erase a) (erase b)
  | .lam _ b => lam (erase b)
  | .tlam _ b => delay (erase b)
  | .app f x => app (erase f) (erase x)
  | .tapp f _ => force (erase f)
  | .letE r b => app (lam (erase b)) (erase r)

@[simp] theorem delayed_rename (x : Expr) (f : Nat → Nat) :
    (x.rename Nat.succ).rename (up f) = (x.rename f).rename Nat.succ := by
  rw [rename_comp, rename_comp]; rfl

@[simp] theorem delayed_sub (x : Expr) (σ : Nat → Expr) :
    (x.rename Nat.succ).sub (push σ) = (x.sub σ).rename Nat.succ := by
  rw [sub_rename, rename_sub]; rfl

@[simp] theorem erase_lift (e : Term) (n : Nat) : erase (e.liftType n) = erase e := by
  induction e generalizing n <;> simp [Term.liftType, erase, *]

@[simp] theorem erase_type (e : Term) (n : Nat) (a : Ty) :
    erase (e.substituteType n a) = erase e := by
  induction e generalizing n a <;> simp [Term.substituteType, erase, *]

theorem erase_rename (e : Term) (f : Nat → Nat) :
    erase (e.renameValue f) = (erase e).rename f := by
  induction e generalizing f <;>
    simp [Term.renameValue, erase, pack, delay, force, rename, *] <;> rfl

theorem erase_sub (e : Term) (σ : Nat → Term) :
    erase (e.substituteValues σ) = (erase e).sub (fun i => erase (σ i)) := by
  induction e generalizing σ <;>
    simp [Term.substituteValues, erase, pack, delay, force, sub, *] <;>
    congr 2 <;> funext i <;> cases i <;> first | rfl | exact erase_rename _ _

theorem erase_open (b x : Term) :
    erase (b.substituteValue x) = (erase b).openAt (erase x) := by
  unfold Term.substituteValue openAt
  rw [erase_sub]
  congr 1
  funext i; cases i <;> rfl

theorem simulation (s : CompatibleStep e e') : Step (erase e) (erase e') := by
  induction s with
  | valueHead h => cases h <;> rw [erase_open] <;> exact .beta
  | typeHead h =>
    cases h
    rw [erase_type]
    simpa only [erase, force, delay, open_shift] using
      (Step.beta (b := (erase _).rename Nat.succ) (a := lam (var 0)))
  | pairLeft _ ih => exact .body (.left (.right (ih.rename _)))
  | pairRight _ ih => exact .body (.right (ih.rename _))
  | lamBody _ ih => exact .body ih
  | tlamBody _ ih => exact .body (ih.rename _)
  | appCallee _ ih => exact .left ih
  | appArgument _ ih => exact .right ih
  | tappCallee _ ih => exact .left ih
  | letRhs _ ih => exact .right ih
  | letBody _ ih => exact .left (.body ih)

end Kio.Prime.Normalization

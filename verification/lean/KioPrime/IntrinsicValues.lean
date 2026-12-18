import KioPrime.ResolvedCore

namespace Kio.Prime.Normalization.Intrinsic

open Expr Primitive

private abbrev arr := Ty.binary .arrow
private abbrev pair := Ty.binary .product
private abbrev binary (t : Ty) := Ty.all .star (.all .star t)

def left (e : Expr) := app e first
def right (e : Expr) := app e second
def choose (p : Expr) := app (app (left p) (left (right p))) (right (right p))

def injectionValue (s : Sums.Side) := delay (delay (lam (inject s (var 0))))
def eitherValue := delay (delay (delay (lam (choose (var 0)))))
def pairValue := delay (delay (lam (var 0)))
def fstValue := delay (delay (lam (left (var 0))))
def sndValue := delay (delay (lam (right (var 0))))
def absurdValue := delay (lam (var 0))
def branchValue := delay (lam (choose (var 0)))
def logicalValue (on : Sums.Side) := lam (short on (left (var 0)) (right (var 0)))

/-- A resolved constant before its ordinary type applications. Boolean
    operations enter this table only after the concrete role check. -/
inductive Binding (flag : Nat → Prop) : Ty → Expr → Prop where
  | injection (s : Sums.Side) :
      Binding flag (Sums.injectionScheme s) (injectionValue s)
  | either :
      Binding flag Sums.eliminationScheme eitherValue
  | pack :
      Binding flag (binary (arr (pair (.bound 1) (.bound 0)) (pair (.bound 1) (.bound 0))))
        pairValue
  | fst :
      Binding flag (binary (arr (pair (.bound 1) (.bound 0)) (.bound 1)))
        fstValue
  | snd :
      Binding flag (binary (arr (pair (.bound 1) (.bound 0)) (.bound 0)))
        sndValue
  | absurd :
      Binding flag (.all .star (arr .bottom (.bound 0))) absurdValue
  | branch : flag i →
      Binding flag (.all .star (arr (pair (.atom i)
        (pair (arr .unit (.bound 0)) (arr .unit (.bound 0)))) (.bound 0)))
        branchValue
  | logical (on : Sums.Side) : flag i →
      Binding flag (arr (pair (.atom i) (arr .unit (.atom i))) (.atom i))
        (logicalValue on)

theorem Binding.closed (d : Binding flag t e) (σ : Nat → Expr) : e.sub σ = e := by
  cases d with
  | injection s | logical s _ => cases s <;> rfl
  | _ => rfl

open Candidate

private theorem selection (h : Checked Γ p
    (both (either a b) (both (arrow a c) (arrow b c)))) :
    Checked Γ (choose p) c :=
  .dispatch (.fst h) (.fst (.snd h)) (.snd (.snd h))

theorem Binding.typed (d : Binding flag t e) (a ρ : Env)
    (role : ∀ i, flag i → a i [] = bool) :
    Checked Γ e (interpret a ρ t []) := by
  cases d with
  | injection s =>
    cases s <;> exact .all fun _ => .all fun _ => .lam (.inject .ref)
  | either =>
    exact .all fun _ => .all fun _ => .all fun _ => .lam (selection .ref)
  | pack => exact .all fun _ => .all fun _ => .lam .ref
  | fst => exact .all fun _ => .all fun _ => .lam (.fst .ref)
  | snd => exact .all fun _ => .all fun _ => .lam (.snd .ref)
  | absurd => exact .all fun _ => .lam (.absurd .ref)
  | branch h =>
    simp only [interpret, combine, role _ h]
    exact .all fun _ => .lam (selection .ref)
  | logical on h =>
    simp only [interpret, combine, role _ h]
    exact .lam (.short (.fst .ref) (.snd .ref))

/- These contractions are for strong normalization. They allow reduction
   under a binder and say nothing about the order of observable effects. -/

theorem injection_call (s : Sums.Side) (x : Expr) :
    Contracts (app (stages 2 (injectionValue s)) x) (inject s x) := by
  cases s <;> exact discharge 2 _ _

theorem pair_call (x y : Expr) :
    Contracts (app (stages 2 pairValue) (pack x y)) (pack x y) :=
  discharge 2 (var 0) _

theorem fst_call (x y : Expr) :
    Contracts (app (stages 2 fstValue) (pack x y)) x :=
  (discharge 2 (left (var 0)) (pack x y)).follow (fst_beta x y)

theorem snd_call (x y : Expr) :
    Contracts (app (stages 2 sndValue) (pack x y)) y :=
  (discharge 2 (right (var 0)) (pack x y)).follow (snd_beta x y)

private theorem select_call (n : Nat) (s : Sums.Side) (x l r : Expr) :
    Contracts (app (stages n (delays n (lam (choose (var 0)))))
      (pack (inject s x) (pack l r))) (app (s.select l r) x) := by
  let p := pack (inject s x) (pack l r)
  apply (discharge n (choose (var 0)) p).follow
  change Contracts (choose p) _
  apply ((fst_beta (inject s x) (pack l r)).apply.apply).follow
  apply (dispatch s x (left (right p)) (right (right p))).follow
  have tail := snd_beta (inject s x) (pack l r)
  cases s
  · exact (tail.apply.follow (fst_beta l r)).apply
  · exact (tail.apply.follow (snd_beta l r)).apply

theorem either_call (s : Sums.Side) (x l r : Expr) :
    Contracts (app (stages 3 eitherValue) (pack (inject s x) (pack l r)))
      (app (s.select l r) x) := select_call 3 s x l r

theorem branch_call (s : Sums.Side) (l r : Expr) :
    Contracts (app (stages 1 branchValue) (pack (literal s) (pack l r)))
      (app (s.select l r) unit) := select_call 1 s unit l r

theorem logical_call (on actual : Sums.Side) (r : Expr) :
    Contracts (app (logicalValue on) (pack (literal actual) r))
      (if on = actual then app r unit else literal actual) := by
  let p := pack (literal actual) r
  have start : Contracts (app (logicalValue on) p) (short on (left p) (right p)) := by
    cases on <;> exact Contracts.first .beta
  apply start.follow
  apply ((fst_beta (literal actual) r).apply.apply).follow
  apply (dispatch actual unit (on.select (right p) (drop (left p)))
    (on.select (drop (left p)) (right p))).follow
  cases on <;> cases actual
  · exact (snd_beta _ _).apply
  · exact (discard _ _).follow (fst_beta _ _)
  · exact (discard _ _).follow (fst_beta _ _)
  · exact (snd_beta _ _).apply

end Kio.Prime.Normalization.Intrinsic

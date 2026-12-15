import KioPrime.Fundamental

namespace Kio.Prime.Normalization
open Expr Candidate

/-- Nonempty simulation. A silent self-loop would invalidate the argument. -/
def Contracts (x y : Expr) := Relation.TransGen (fun u v => Step v u) y x

theorem Contracts.first (s : Step x y) : Contracts x y := .single s
theorem Contracts.thenStep (s : Step x y) (t : Contracts y z) : Contracts x z := .tail t s

theorem Contracts.map (h : Contracts x y) (f : Expr → Expr)
    (lift : ∀ {x y}, Step x y → Step (f x) (f y)) : Contracts (f x) (f y) := by
  unfold Contracts at *
  induction h with
  | single s => exact .single (lift s)
  | tail _ s ih => exact .tail ih (lift s)

theorem Contracts.apply (h : Contracts x y) : Contracts (app x a) (app y a) :=
  h.map (fun e => app e a) Step.left

theorem Contracts.follow (h : Contracts x y) (k : Contracts y z) : Contracts x z :=
  Relation.TransGen.trans k h

/-- Strict simulations compose with the substitution theorem, including
    interpretations for resolved primitive and opaque host slots. -/
theorem linkedNormalization {step : α → α → Prop} (lower : α → Expr)
    (simulation : ∀ {x y}, step x y → Contracts (lower x) (lower y))
    (typed : HasType kinds ks Γ e t) (env : Realizes a ρ σ Γ)
    (entry : lower source = (erase e).sub σ) : Acc (fun u v => step v u) source := by
  have sn := (interpret a ρ t []).sn (fundamental typed env)
  rw [← entry] at sn
  have h := InvImage.accessible lower sn.transGen
  clear entry sn
  induction h with
  | intro _ _ ih => exact .intro _ fun y hy => ih y (simulation hy)

namespace Primitive

def unit := lam (var 0)
def first := lam (lam (var 1))
def second := lam (lam (var 0))

theorem fst_typed (p : (both a b).mem e) : a.mem (app e first) := by
  apply (p.2 a).2
  apply introArrow
  intro x hx
  apply introArrow
  intro y _
  exact (open_shift x y).symm ▸ hx

theorem snd_typed (p : (both a b).mem e) : b.mem (app e second) :=
  (p.2 b).2 _ (introArrow fun _ _ => introArrow fun _ hy => hy)

theorem unpack (a b k : Expr) : Contracts (app (pack a b) k) (app (app k a) b) := by
  apply Contracts.first
  unfold pack
  simpa [openAt, sub, cons, sub_rename] using
    (Step.beta (b := app (app (var 0) (a.rename Nat.succ)) (b.rename Nat.succ)) (a := k))

theorem fst_beta (a b : Expr) : Contracts (app (pack a b) first) a := by
  apply (unpack a b first).follow
  apply Contracts.thenStep (.left .beta)
  change Contracts (app (lam (a.rename Nat.succ)) b) a
  exact Contracts.first (by simpa using (Step.beta (b := a.rename Nat.succ) (a := b)))

theorem snd_beta (a b : Expr) : Contracts (app (pack a b) second) b :=
  (unpack a b second).follow (.thenStep (.left .beta) (.first .beta))

def inject (s : Sums.Side) (e : Expr) :=
  lam (lam (app (s.select (var 1) (var 0)) ((e.rename Nat.succ).rename Nat.succ)))

theorem injection (s : Sums.Side) (h : (s.select a b : Candidate).mem e) :
    (either a b).mem (inject s e) := by
  apply introMeet top
  intro r
  apply introArrow
  intro l hl
  apply introArrow
  intro k hk
  cases s with
  | left =>
    simpa [openAt, sub, push, cons, sub_rename, sub_comp, Sums.Side.select] using hl.2 e h
  | right =>
    simpa [openAt, sub, push, cons, sub_rename, sub_comp, Sums.Side.select] using hk.2 e h

theorem dispatch (s : Sums.Side) (e l k : Expr) :
    Contracts (app (app (inject s e) l) k) (app (s.select l k) e) := by
  apply Contracts.thenStep (.left .beta)
  apply Contracts.first
  have beta := Step.beta (b := (app (s.select (var 1) (var 0))
    ((e.rename Nat.succ).rename Nat.succ)).sub (push (cons l var))) (a := k)
  cases s <;> simpa [openAt, sub, push, cons, sub_rename, sub_comp, Sums.Side.select] using beta

theorem eliminate (p : (either a b).mem e) (l : (arrow a r).mem x)
    (k : (arrow b r).mem y) : r.mem (app (app e x) y) :=
  ((p.2 r).2 _ l).2 _ k

theorem unit_mem : top.mem unit := (arrow top top).sn (identity_mem top)

def bool := either top top
def literal (s : Sums.Side) := inject s unit

theorem literal_mem (s : Sums.Side) : bool.mem (literal s) :=
  injection s (by cases s <;> exact unit_mem)

def drop (x : Expr) := lam (x.rename Nat.succ)

theorem ignore {b : Candidate} (x : b.mem e) : (arrow a b).mem (drop e) := by
  apply introArrow
  intro y _
  rwa [open_shift]

theorem discard (x y : Expr) : Contracts (app (drop x) y) x :=
  .first (by simpa [drop] using (Step.beta (b := x.rename Nat.succ) (a := y)))

/-- For AND, select the right thunk on true. For OR, select it on false.
    The skipped arm returns the original left value. -/
def short (on : Sums.Side) (x r : Expr) :=
  app (app x (on.select r (drop x))) (on.select (drop x) r)

theorem short_mem (on : Sums.Side) (left : bool.mem x) (right : (arrow top bool).mem r) :
    bool.mem (short on x r) := by
  cases on
  · exact eliminate left right (ignore left)
  · exact eliminate left (ignore left) right

theorem short_beta (on actual : Sums.Side) (r : Expr) :
    Contracts (short on (literal actual) r)
      (if on = actual then app r unit else literal actual) := by
  unfold short literal
  cases on <;> cases actual
  · exact dispatch .left _ _ _
  · exact (dispatch .right _ _ _).follow (discard _ _)
  · exact (dispatch .left _ _ _).follow (discard _ _)
  · exact dispatch .right _ _ _

end Primitive
end Kio.Prime.Normalization

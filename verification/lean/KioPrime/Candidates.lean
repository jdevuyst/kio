import KioPrime.Erasure

namespace Kio.Prime.Normalization
open Expr

abbrev SN (e : Expr) := Acc (fun u v => Step v u) e
def Neutral (e : Expr) := ∀ b, e ≠ lam b

/-- Pull accessibility back along a simulation which takes a real step. -/
theorem pullback {r : α → α → Prop} (f : α → Expr)
    (step : ∀ {x y}, r y x → Step (f x) (f y)) (h : SN (f a)) : Acc r a := by
  have inv := InvImage.accessible f h
  clear h
  induction inv with
  | intro _ _ ih => exact .intro _ fun y hy => ih y (step hy)

structure Candidate where
  mem : Expr → Prop
  sn : ∀ {e}, mem e → SN e
  red : ∀ {e v}, mem e → Step e v → mem v
  expand : ∀ {e}, Neutral e → (∀ v, Step e v → mem v) → mem e

namespace Candidate

theorem variable_mem (a : Candidate) (i : Nat) : a.mem (var i) :=
  a.expand (by intro b h; cases h) (by intro e h; cases h)

def top : Candidate where
  mem := SN
  sn h := h
  red h s := h.inv s
  expand _ h := .intro _ h

/-- The empty intersection still requires strong normalization. -/
def meet (f : ι → Candidate) : Candidate where
  mem e := SN e ∧ ∀ i, (f i).mem e
  sn h := h.1
  red h s := ⟨h.1.inv s, fun i => (f i).red (h.2 i) s⟩
  expand n h := ⟨.intro _ fun v hv => (h v hv).1,
    fun i => (f i).expand n fun v hv => (h v hv).2 i⟩

def arrow (a b : Candidate) : Candidate where
  mem f := SN f ∧ ∀ x, a.mem x → b.mem (app f x)
  sn h := h.1
  red h s := ⟨h.1.inv s, fun x hx => b.red (h.2 x hx) (.left s)⟩
  expand := by
    intro f n h
    refine ⟨.intro _ fun v hv => (h v hv).1, ?_⟩
    intro x hx
    induction a.sn hx with
    | intro x _ ih =>
      apply b.expand (by intro body eq; cases eq)
      intro v hv
      cases hv with
      | beta => exact False.elim (n _ rfl)
      | left s => exact (h _ s).2 x hx
      | right s => exact ih _ s (a.red hx s)

theorem lam_sn (h : SN body) : SN (lam body) := by
  induction h with
  | intro b _ ih =>
    apply Acc.intro
    intro v step
    cases step with
    | body s => exact ih _ s

theorem introArrow {a b : Candidate}
    (ok : ∀ x, a.mem x → b.mem (openAt body x)) :
    (arrow a b).mem (lam body) := by
  have sn : SN body := pullback (sub (cons (var 0) var))
    (fun step => Step.substitute step _) (b.sn (ok _ (a.variable_mem 0)))
  refine ⟨lam_sn sn, ?_⟩
  induction sn with
  | intro body _ bodyIH =>
    intro x hx
    induction a.sn hx with
    | intro x _ argIH =>
      apply b.expand (by intro t eq; cases eq)
      intro v s
      cases s with
      | beta => exact ok x hx
      | left s =>
        cases s with
        | body t =>
          exact bodyIH _ t (fun u hu => b.red (ok u hu) (t.substitute _)) x hx
      | right s => exact argIH _ s (a.red hx s)

def both (a b : Candidate) :=
  meet fun r : Candidate => arrow (arrow a (arrow b r)) r

def either (a b : Candidate) :=
  meet fun r : Candidate => arrow (arrow a r) (arrow (arrow b r) r)

theorem introMeet {family : ι → Candidate} (i : ι) (ok : ∀ j, (family j).mem e) :
    (meet family).mem e := ⟨(family i).sn (ok i), ok⟩

theorem identity_mem (a : Candidate) : (arrow a a).mem (lam (var 0)) :=
  introArrow fun _ hx => hx

theorem introPair {a b : Candidate} (l : a.mem x) (r : b.mem y) :
    (both a b).mem (lam (app (app (var 0) (x.rename Nat.succ)) (y.rename Nat.succ))) := by
  apply introMeet top
  intro result
  apply introArrow
  intro k hk
  simpa [openAt, sub, cons, sub_rename] using (hk.2 _ l).2 _ r

/-- The type argument carries no computation. Its term representative
    is discarded by the first contraction. -/
def forallC (family : ι → Candidate) := arrow top (meet family)

theorem introDelay {family : ι → Candidate} (i : ι) (ok : ∀ j, (family j).mem e) :
    (forallC family).mem (lam (e.rename Nat.succ)) := by
  apply introArrow
  intro x _
  rw [open_shift]
  exact introMeet i ok

theorem force {family : ι → Candidate} (f : (forallC family).mem e) (i : ι) :
    (family i).mem (app e (lam (var 0))) :=
  (f.2 _ ((arrow top top).sn (identity_mem top))).2 i

end Candidate
end Kio.Prime.Normalization

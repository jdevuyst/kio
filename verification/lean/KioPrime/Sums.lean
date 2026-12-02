import KioPrime.Typing
import KioPrime.TypeSubstitution

namespace Kio.Prime.Sums

private abbrev arrow := Ty.binary .arrow
private abbrev sum := Ty.binary .sum
private abbrev product := Ty.binary .product

inductive Side where
  | left | right
  deriving DecidableEq, Repr

def Side.select (side : Side) (left right : α) : α :=
  match side with | .left => left | .right => right

def injectionType (side : Side) (a b : Ty) : Ty :=
  arrow (side.select a b) (sum a b)

def eliminationType (a b c : Ty) : Ty :=
  arrow (product (sum a b) (product (arrow a c) (arrow b c))) c

/-- Types of the three constants in the resolved primitive environment. The
    terms naming those constants are ordinary references in a typing context. -/
def injectionScheme (side : Side) : Ty :=
  .all .star (.all .star (injectionType side (.bound 1) (.bound 0)))

def eliminationScheme : Ty :=
  .all .star (.all .star (.all .star (eliminationType (.bound 2) (.bound 1) (.bound 0))))

def inject (primitive : Term) (a b : Ty) (payload : Term) : Term :=
  .app (.tapp (.tapp primitive a) b) payload

def eliminate (primitive : Term) (a b c : Ty) (scrutinee left right : Term) : Term :=
  .app (.tapp (.tapp (.tapp primitive a) b) c) (.pair scrutinee (.pair left right))

theorem elimination_after_one (primitive : HasType atoms ks ctx p eliminationScheme)
    (ka : HasKind atoms ks a .star) :
    HasType atoms ks ctx (.tapp p a)
      (.all .star (.all .star (eliminationType (liftAt 0 (liftAt 0 a)) (.bound 1) (.bound 0)))) :=
  .tapp primitive ka (subst_sound 0 a _)

theorem elimination_after_two (primitive : HasType atoms ks ctx p eliminationScheme)
    (ka : HasKind atoms ks a .star) (kb : HasKind atoms ks b .star) :
    HasType atoms ks ctx (.tapp (.tapp p a) b)
      (.all .star (eliminationType (liftAt 0 a) (liftAt 0 b) (.bound 0))) := by
  have first := elimination_after_one primitive ka
  have h := HasType.tapp first kb (subst_sound 0 b _)
  have cancels : substAt 1 (liftAt 0 b) (liftAt 0 (liftAt 0 a)) = liftAt 0 a := by
    rw [lift_commute a 0 0 (Nat.le_refl 0), subst_lift]
  simpa [eliminationType, substAt, cancels] using h

private theorem elimination_typed (primitive : HasType atoms ks ctx p eliminationScheme)
    (ka : HasKind atoms ks a .star) (kb : HasKind atoms ks b .star)
    (kc : HasKind atoms ks c .star) :
    HasType atoms ks ctx (.tapp (.tapp (.tapp p a) b) c) (eliminationType a b c) := by
  have h := HasType.tapp (elimination_after_two primitive ka kb) kc (subst_sound 0 c _)
  simpa only [eliminationType, substAt, subst_lift, ↓reduceIte] using h

private theorem injection_typed (primitive : HasType atoms ks ctx p (injectionScheme side))
    (ka : HasKind atoms ks a .star) (kb : HasKind atoms ks b .star) :
    HasType atoms ks ctx (.tapp (.tapp p a) b) (injectionType side a b) := by
  cases side <;>
    exact (by
      have first := HasType.tapp primitive ka (subst_sound 0 a _)
      have next := HasType.tapp first kb (subst_sound 0 b _)
      simpa [injectionType, Side.select, substAt, subst_lift] using next)

private theorem app_iff (hf : HasType atoms ks ctx f (arrow a b)) :
    HasType atoms ks ctx (.app f x) b ↔ HasType atoms ks ctx x a := by
  constructor
  · intro h
    cases h with
    | app other arg =>
      have same := (infer_complete hf).symm.trans (infer_complete other)
      cases same
      exact arg
  · exact .app hf

private theorem pair_iff :
    HasType atoms ks ctx (.pair l r) (product a b) ↔
      HasType atoms ks ctx l a ∧ HasType atoms ks ctx r b := by
  constructor
  · intro h; cases h with | pair l r => exact ⟨l, r⟩
  · rintro ⟨l, r⟩; exact .pair l r

theorem injection_iff (primitive : HasType atoms ks ctx p (injectionScheme side))
    (ka : HasKind atoms ks a .star) (kb : HasKind atoms ks b .star) :
    HasType atoms ks ctx (inject p a b payload) (sum a b) ↔
      HasType atoms ks ctx payload (side.select a b) :=
  app_iff (injection_typed primitive ka kb)

theorem elimination_iff (primitive : HasType atoms ks ctx p eliminationScheme)
    (ka : HasKind atoms ks a .star) (kb : HasKind atoms ks b .star)
    (kc : HasKind atoms ks c .star) :
    HasType atoms ks ctx (eliminate p a b c scrutinee l r) c ↔
      HasType atoms ks ctx scrutinee (sum a b) ∧
        HasType atoms ks ctx l (arrow a c) ∧ HasType atoms ks ctx r (arrow b c) := by
  unfold eliminate
  rw [app_iff (elimination_typed primitive ka kb kc), pair_iff, pair_iff]

/-- At the value-dispatch step, the selected handler applied to the original
    payload retains the result type. This is a typing statement; eager
    evaluation of the three source expressions is a separate premise of iota. -/
theorem dispatch_preserves (introduction : HasType atoms ks ctx i (injectionScheme side))
    (elimination : HasType atoms ks ctx e eliminationScheme)
    (ka : HasKind atoms ks a .star) (kb : HasKind atoms ks b .star)
    (kc : HasKind atoms ks c .star)
    (redex : HasType atoms ks ctx (eliminate e a b c (inject i a b x) l r) c) :
    HasType atoms ks ctx (.app (side.select l r) x) c := by
  obtain ⟨scrutinee, hl, hr⟩ := (elimination_iff elimination ka kb kc).mp redex
  have payload := (injection_iff introduction ka kb).mp scrutinee
  cases side with
  | left => exact .app hl payload
  | right => exact .app hr payload

end Kio.Prime.Sums

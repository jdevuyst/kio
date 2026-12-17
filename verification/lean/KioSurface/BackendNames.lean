import KioSurface.Backend

namespace Kio.Backend

/- A native member may share its spelling with members that cannot apply
   to the same receiver. Visibility below is for one particular use site.
   The overlap test may conservatively reject more combinations. -/
def visible (applies : Nat → Bool) (env : Entries) :=
  env.filter fun p => applies p.2

def busy (overlaps : Nat → Nat → Bool) (env : Entries) (key owner : Nat) :=
  env.any fun p => p.1 == key && overlaps owner p.2

/-- Project successful reservations to the single-scope lookup model.
    Keys that do not apply here contribute no request. -/
theorem project_reservation (overlaps : Nat → Nat → Bool) (applies : Nat → Bool)
    (sound : ∀ a b, applies a = true → applies b = true → overlaps a b = true)
    (env : Entries) (key owner : Nat) (free : busy overlaps env key owner = false) :
    if applies owner then
      claim (visible applies env) owner [key] = some (visible applies ((key, owner) :: env))
    else visible applies ((key, owner) :: env) = visible applies env := by
  cases here : applies owner with
  | false => simp [visible, here]
  | true =>
    have vacant : resolve key (visible applies env) = none := by
      induction env with
      | nil => rfl
      | cons p ps ih =>
        obtain ⟨k, a⟩ := p
        simp [busy] at free
        have tail := ih (by simpa [busy] using free.2)
        cases h : applies a with
        | false => simpa [visible, h] using tail
        | true =>
          have neq : key ≠ k := by
            intro eq
            subst k
            specialize sound owner a here h
            simp [sound] at free
          simp [visible, h, resolve, neq] at tail ⊢
          exact tail
    simp only [ite_true, claim, vacant]
    simp [visible, here]

/- Log successful choices in allocation order. Entries already in the
   environment are the surviving legal assignments of the previous epoch. -/
def record (overlaps : Nat → Nat → Bool) : Entries → Entries → Option Entries
  | env, [] => some env
  | env, (key, owner) :: more =>
    if busy overlaps env key owner then none
    else record overlaps ((key, owner) :: env) more

def requests (applies : Nat → Bool) (choices : Entries) :=
  (visible applies choices).map fun p => (p.2, [p.1])

theorem shared_history (overlaps : Nat → Nat → Bool) (applies : Nat → Bool)
    (sound : ∀ a b, applies a = true → applies b = true → overlaps a b = true)
    (env choices out : Entries) (ok : record overlaps env choices = some out) :
    Extends (visible applies env) (visible applies out) := by
  apply history (requests applies choices)
  induction choices generalizing env with
  | nil =>
    simp [record] at ok
    subst out
    rfl
  | cons p ps ih =>
    obtain ⟨k, n⟩ := p
    cases h : busy overlaps env k n with
    | true => simp [record, h] at ok
    | false =>
      simp [record, h] at ok
      have step := project_reservation overlaps applies sound env k n h
      have tail := ih _ ok
      cases hn : applies n with
      | false => simpa [visible, requests, hn] using tail
      | true =>
        simp only [hn, ite_true] at step
        have head : requests applies ((k, n) :: ps) = (n, [k]) :: requests applies ps := by
          simp [requests, visible, hn]
        rw [head]
        rw [extend, step]
        exact tail

end Kio.Backend

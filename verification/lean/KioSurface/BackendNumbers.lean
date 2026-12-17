namespace Kio.Backend.Numbers

/-- Exact mathematical value after treating a signed spelling of zero as zero. -/
def integer (minus : Bool) (m : Nat) : Int :=
  if minus then -(m : Int) else (m : Int)

def fits (signed minus : Bool) (limit m : Nat) : Bool :=
  let negative := minus && m != 0
  if signed then decide (m ≤ limit - if negative then 0 else 1)
  else !negative && decide (m < limit)

theorem integral (signed minus : Bool) (r : 0 < limit) :
    fits signed minus limit m = true ↔
      (if signed then -(limit : Int) else 0) ≤ integer minus m ∧
      integer minus m < limit := by
  cases signed <;> cases minus <;> simp [fits, integer] <;> (try split) <;> omega

def digits (xs : List Nat) := xs.foldl (fun n d => 10 * n + d) 0

def extend (p : Nat × Int) (t : Nat) : Nat × Int :=
  (p.1 * 10^t, p.2 - t)

theorem zeroes (n : Nat) :
    (List.replicate t 0).foldl (fun x d => 10 * x + d) n = n * 10^t := by
  induction t with
  | zero => simp
  | succ t ih =>
    rw [List.replicate_succ' (n := t), List.foldl_append, ih]
    simp [Nat.pow_succ, Nat.mul_comm, Nat.mul_left_comm]

/-- The exponent attached to the entire original coefficient equals
    the new coefficient's exponent after restoring discarded places.
    The sign travels independently, including at zero. -/
theorem point (e : Int) (k l t : Nat) (ds : List Nat) :
    (digits (List.replicate l 0 ++ ds ++ List.replicate t 0),
      e + k - (l : Int) - ds.length - t) =
    extend (digits ds, (e + k - (l : Int) - 1) - ((ds.length : Int) - 1)) t := by
  simp only [digits, extend, List.foldl_append, zeroes, Nat.zero_mul, Prod.mk.injEq]
  exact ⟨trivial, by omega⟩

/-- Clamping to the i128 range affects only exponents that are already
    unambiguously overflow or underflow, even after moving the point. -/
def clamp (bound e : Int) := max (-bound) (min bound e)

theorem extremes (e shift bound : Int) (low : -bound + 400 ≤ shift)
    (high : shift ≤ bound - 400) (large : 400 < bound) :
    clamp 400 (max (-bound - 1) (min bound (clamp bound e + shift))) = clamp 400 (e + shift) := by
  unfold clamp
  omega

/-- Strict containment of rounding cells for a widened value. The
    units can be any common power of two or ten clearing denominators. -/
theorem narrow {v x left right step : Int} (spacing : 0 < step)
    (roundTrip : -step ≤ 2 * (x - v) ∧ 2 * (x - v) ≤ step)
    (prev : 268435456 * step ≤ v - left) (next : 268435456 * step ≤ right - v) :
    left + v < 2 * x ∧ 2 * x < v + right := by
  omega

end Kio.Backend.Numbers

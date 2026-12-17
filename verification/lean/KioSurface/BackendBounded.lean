import KioSurface.BackendAllocation

namespace Kio.Backend.Bounded

/- Work on the ASCII leaf after any case folding. A separator survives
   case folding, as do decimal digits. The limit excludes the parent and
   any extension or other storage suffix. Index zero means ordinal one. -/
def candidate (leaf : List Char) (limit : Nat) (sep : Char) (i : Nat) :=
  let count := i + 1
  if leaf.length + count ≤ limit then
    some (leaf ++ List.replicate count sep)
  else
    let digits := Nat.toDigits 10 count
    let keep := min (limit - (1 + digits.length)) leaf.length
    if keep = 0 then none else some (leaf.take keep ++ sep :: digits)

def ordinal (width : Nat) (name : List Char) :=
  let digits := (name.reverse.takeWhile Char.isDigit).reverse
  if digits.isEmpty then name.length - width
  else Nat.ofDigitChars 10 digits 0

private theorem digit_run (xs ys : List Char) (sep : Char) (stop : sep.isDigit = false)
    (digits : ∀ x ∈ xs, x.isDigit = true) :
    (xs ++ sep :: ys).takeWhile Char.isDigit = xs := by
  induction xs with
  | nil => simp [stop]
  | cons a xs ih =>
    simp only [List.cons_append, List.takeWhile, digits a (by simp)]
    rw [ih (fun x mem => digits x (List.mem_cons_of_mem _ mem))]

theorem recover (leaf : List Char) (limit : Nat) (sep : Char) (i : Nat)
    (stop : sep.isDigit = false) {out : List Char} (ok : candidate leaf limit sep i = some out) :
    out.length ≤ limit ∧ ordinal leaf.length out = i + 1 := by
  unfold candidate at ok
  dsimp only at ok
  split at ok
  · rename_i fits
    obtain rfl := Option.some.inj ok
    constructor
    · simpa using fits
    · unfold ordinal
      rw [List.reverse_append, List.reverse_replicate, List.replicate_succ]
      simp [stop]
  · split at ok
    · contradiction
    · rename_i room
      obtain rfl := Option.some.inj ok
      constructor
      · simp only [List.length_append, List.length_take, List.length_cons]
        omega
      · let ds := Nat.toDigits 10 (i + 1)
        have run : ∀ x ∈ ds.reverse, Char.isDigit x = true := by
          intro x mem
          exact Nat.isDigit_of_mem_toDigits (by decide : 0 < 10) (by decide)
            (List.mem_reverse.mp mem)
        have nonempty : ds.isEmpty = false := by
          exact List.isEmpty_eq_false_iff.mpr Nat.toDigits_ne_nil
        simp only [ordinal, List.reverse_append, List.reverse_cons, List.append_assoc,
          List.singleton_append]
        rw [digit_run _ _ sep stop run, List.reverse_reverse, nonempty]
        exact Nat.ofDigitChars_ten_toDigits

theorem fits (leaf : List Char) (limit : Nat) (sep : Char) (i : Nat)
    (hasStem : 0 < leaf.length) (room : 3 ≤ limit)
    (bound : i + 1 < 10 ^ (limit - 2)) :
    ∃ out, candidate leaf limit sep i = some out := by
  have len := (Nat.length_toDigits_le_iff (by decide : 1 < 10)
    (show 0 < limit - 2 by omega)).mpr bound
  unfold candidate
  dsimp only
  split
  · exact ⟨_, rfl⟩
  · split
    · omega
    · exact ⟨_, rfl⟩

/-- ASCII case folding can be applied before truncating. -/
theorem folded (normalize : Char → Char) (leaf : List Char) (limit i : Nat) (sep : Char)
    (fixed : normalize sep = sep)
    (digit : ∀ c : Char, c.isDigit = true → normalize c = c) :
    (candidate leaf limit sep i).map (List.map normalize) =
      candidate (leaf.map normalize) limit sep i := by
  have decimal : (Nat.toDigits 10 (i + 1)).map normalize = Nat.toDigits 10 (i + 1) := by
    calc
      _ = (Nat.toDigits 10 (i + 1)).map id := List.map_inj_left.mpr fun c mem =>
        digit c (Nat.isDigit_of_mem_toDigits (by decide : 0 < 10) (by decide) mem)
      _ = _ := List.map_id _
  simp only [candidate, List.length_map]
  split
  · simp [List.map_replicate, fixed]
  · split
    · rfl
    · simp [List.map_take, fixed, decimal]

/-- Use the recovered ordinal as the rank of a fallback key. The native
    key decoder removes the fixed directory and retrieves the normalized
    leaf. Other keys in the same scope need no rank guarantee. -/
theorem assigned (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (rs : List Request) (r : Request) (mem : r ∈ rs)
    (leaf : List Char) (limit : Nat) (sep : Char)
    (hasStem : 0 < leaf.length) (room : 3 ≤ limit) (stop : sep.isDigit = false)
    (bound : r.excluded.length + env.length + rs.length < 10 ^ (limit - 2))
    (native : Nat → Nat) (decode : Nat → List Char)
    (supply : ∀ i < r.excluded.length + env.length + rs.length,
        ∀ out, candidate leaf limit sep i = some out →
          native i ∈ r.fallbacks ∧ decode (native i) = out) :
    Found site (allocate o env rs).1 r r.keys := by
  apply suffix_lookup o site sound env rs r mem native (fun k => ordinal leaf.length (decode k)) 1
  intro i hi
  obtain ⟨out, ok⟩ := fits leaf limit sep i hasStem room (by omega)
  obtain ⟨included, dec⟩ := supply i hi out ok
  exact ⟨included, by rw [dec, (recover leaf limit sep i stop ok).2, Nat.add_comm]⟩

end Kio.Backend.Bounded

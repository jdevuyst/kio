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

/-- The compact Java fallback enumerates by width. A key stores the
    initial letter index and the trailing digits in extraction order,
    least significant first. The leading alphabet excludes the ten digits. -/
abbrev Key := Nat × List Nat

def digits : Nat → Nat → List Nat
  | 0, _ => []
  | n+1, i => i % 38 :: digits n (i / 38)

def readDigits : List Nat → Nat
  | [] => 0
  | x :: xs => x + 38 * readDigits xs

def before : Nat → Nat
  | 0 => 0
  | n+1 => before n + 28 * 38 ^ n

def rank (key : Key) :=
  before key.2.length + (key.1 * 38 ^ key.2.length + readDigits key.2)

def compact (cap : Nat) : Nat → Nat → Nat → Option Key
  | 0, _, _ => none
  | left+1, n, i =>
    let suffixes := min cap (38 ^ n)
    let choices := min cap (28 * suffixes)
    if i < choices then some (i / suffixes, digits n i)
    else compact cap left (n+1) (i - choices)

private theorem places (n i : Nat) :
    (digits n i).length = n ∧ (∀ d ∈ digits n i, d < 38) ∧
    i / 38 ^ n * 38 ^ n + readDigits (digits n i) = i := by
  induction n generalizing i with
  | zero => simp [digits, readDigits]
  | succ n ih =>
    obtain ⟨width, ok, eq⟩ := ih (i / 38)
    refine ⟨by simp [digits, width], ?_, ?_⟩
    · simp only [digits, List.mem_cons]
      rintro d (rfl | mem)
      · omega
      · exact ok d mem
    · rw [digits, readDigits, Nat.pow_succ', ← Nat.div_div_eq_div_mul,
        ← Nat.mul_assoc, Nat.mul_comm _ 38, Nat.mul_assoc]
      have rem := Nat.mod_add_div i 38
      omega

/-- Saturation at the machine limit cannot change the chosen layer,
    the leading digit or the point of exhaustion for a reachable index. -/
theorem enumerate (left n i cap : Nat) (fitsWord : i < cap) :
    if before n + i < before (n + left) then
      ∃ key, compact cap left n i = some key ∧ key.1 < 28 ∧
        (∀ d ∈ key.2, d < 38) ∧ n ≤ key.2.length ∧ key.2.length < n + left ∧
        rank key = before n + i
    else compact cap left n i = none := by
  induction left generalizing n i with
  | zero => simp [compact]
  | succ left ih =>
    rw [compact]
    have pos : 0 < 38 ^ n := Nat.pow_pos (by decide)
    by_cases here : i < 28 * 38 ^ n
    · have lo : before (n+1) ≤ before (n+(left+1)) := by
        clear ih
        induction left with
        | zero => exact Nat.le_refl _
        | succ m h =>
          change before (n+1) ≤ before ((n+(m+1))+1)
          exact Nat.le_trans h (Nat.le_add_right _ _)
      rw [before] at lo
      rw [ite_eq_left (show before n + i < before (n+(left+1)) by omega),
          ite_eq_left (show i < min cap (28 * min cap (38 ^ n)) by omega)]
      have lead : i / min cap (38 ^ n) = i / 38 ^ n := by
        rcases Nat.le_total (38 ^ n) cap with h | h
        · rw [Nat.min_eq_right h]
        · rw [Nat.min_eq_left h, Nat.div_eq_of_lt fitsWord, Nat.div_eq_of_lt (by omega : i < 38 ^ n)]
      obtain ⟨width, valid, value⟩ := places n i
      rw [lead]
      exact ⟨_, rfl, (Nat.div_lt_iff_lt_mul pos).mpr here, valid, by simp [width],
        by simp [width], by simp only [rank, width, value]⟩
    · have exactCount : min cap (28 * min cap (38 ^ n)) = 28 * 38 ^ n := by omega
      rw [exactCount, ite_eq_right here]
      specialize ih (n+1) (i - 28 * 38 ^ n) (by omega)
      have eq : before (n+1) + (i - 28 * 38 ^ n) = before n + i := by rw [before]; omega
      rw [eq, Nat.add_right_comm n 1 left, Nat.add_assoc] at ih
      split
      · rename_i within
        rw [ite_eq_left within] at ih
        obtain ⟨key, hit, first, rest, low, high, back⟩ := ih
        exact ⟨key, hit, first, rest, by omega, high, back⟩
      · rename_i beyond
        rw [ite_eq_right beyond] at ih
        exact ih

/-- Rank only the compact part of the sequence. The readable prefix may
    already have tried some of these keys. Count forbidden names, such
    as a single underscore, among the exclusions. -/
theorem assignedCompact (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (rs : List Request) (r : Request) (mem : r ∈ rs)
    (limit cap : Nat)
    (room : r.excluded.length + env.length + rs.length ≤ min cap (before limit))
    (native : Nat → Nat) (decode : Nat → Key)
    (supply : ∀ i < r.excluded.length + env.length + rs.length,
        ∀ out, compact cap limit 0 i = some out →
          native i ∈ r.fallbacks ∧ decode (native i) = out) :
    Found site (allocate o env rs).1 r r.keys := by
  apply suffix_lookup o site sound env rs r mem native (fun k => rank (decode k)) 0
  intro i hi
  have hit := enumerate limit 0 i cap (by omega)
  simp only [before, Nat.zero_add, ite_eq_left (by omega : i < before limit)] at hit
  obtain ⟨key, present, _, _, _, _, back⟩ := hit
  obtain ⟨used, recovered⟩ := supply i hi key present
  exact ⟨used, by simp [recovered, back]⟩

end Kio.Backend.Bounded

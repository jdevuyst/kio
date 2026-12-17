namespace Kio.Backend.Spelling

/-- Source names and their native components use ASCII. Case conversion
    applies only to the initial of a word after a separator. -/
def lower (n : Nat) := 97 ≤ n ∧ n ≤ 122
def upper (n : Nat) := 65 ≤ n ∧ n ≤ 90
def digit (n : Nat) := 48 ≤ n ∧ n ≤ 57

instance (n : Nat) : Decidable (lower n) := by unfold lower; infer_instance
instance (n : Nat) : Decidable (upper n) := by unfold upper; infer_instance
instance (n : Nat) : Decidable (digit n) := by unfold digit; infer_instance

def rest (digits : Bool) : List Nat → Option (List Nat)
  | [] => some []
  | x :: xs =>
    if x = 95 then
      if xs.all (· == 95) then some (95 :: xs)
      else match xs with
        | [] => none
        | y :: ys => if lower y then (rest false ys).map ((y - 32) :: ·) else none
    else if digit x then (rest true xs).map (x :: ·)
    else if !digits && decide (lower x) then (rest false xs).map (x :: ·)
    else none

def initial (typeName : Bool) (x : Nat) :=
  if typeName then decide (upper x) else decide (lower x)

def body (typeName : Bool) : List Nat → Option (List Nat)
  | [] => none
  | x :: xs =>
    if initial typeName x then
      (rest false xs).map (x :: ·)
    else none

def render (typeName : Bool) : List Nat → Option (List Nat)
  | 95 :: xs => (body typeName xs).map (95 :: ·)
  | xs => body typeName xs

def undo : List Nat → List Nat
  | [] => []
  | c :: cs => if upper c then 95 :: (c + 32) :: undo cs else c :: undo cs

def first : List Nat → List Nat
  | [] => []
  | x :: xs => x :: undo xs

def recover : List Nat → List Nat
  | 95 :: xs => 95 :: first xs
  | xs => first xs

theorem trailing (xs : List Nat) (only : xs.all (· == 95)) : undo xs = xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.all_cons, Bool.and_eq_true, beq_iff_eq] at only
    rw [only.1]
    simp [undo, upper, ih only.2]

theorem undoRest (digits : Bool) (xs : List Nat) :
    ∀ out, rest digits xs = some out → undo out = xs := by
  induction digits, xs using rest.induct with
  | case1 => simp [rest, undo]
  | case2 d xs h =>
    intro out got
    rw [rest.eq_def] at got
    simp only [↓reduceIte, h] at got
    cases Option.some.inj got
    exact trailing _ (by simp only [List.all_cons, h]; rfl)
  | case3 d h => exact False.elim (h rfl)
  | case4 d y ys low ne ih =>
    intro out got
    rw [rest.eq_def] at got
    simp only [↓reduceIte, ne, low] at got
    change (rest false ys).map (fun r => (y-32) :: r) = some out at got
    obtain ⟨r, h, rfl⟩ := Option.map_eq_some_iff.mp got
    have big : upper (y-32) := by unfold upper; unfold lower at low; omega
    have eq : y-32+32 = y := by unfold lower at low; omega
    rw [undo, ite_eq_left big, eq, ih _ h]
  | case5 d y ys low ne =>
    intro out got
    rw [rest.eq_def] at got
    simp only [↓reduceIte, ne, low] at got
    contradiction
  | case6 d y ys sep num ih =>
    intro out got
    rw [rest.eq_def] at got
    simp only [sep, ↓reduceIte, num, Option.map_eq_some_iff] at got
    obtain ⟨r, h, rfl⟩ := got
    rw [undo, ite_eq_right (by unfold upper; unfold digit at num; omega), ih _ h]
  | case7 d y ys sep num letter ih =>
    intro out got
    rw [rest.eq_def] at got
    simp only [sep, num, letter, ↓reduceIte, Option.map_eq_some_iff] at got
    obtain ⟨r, h, rfl⟩ := got
    simp [lower] at letter
    rw [undo, ite_eq_right (by unfold upper; omega), ih _ h]
  | case8 d y ys sep num letter =>
    intro out got
    rw [rest.eq_def] at got
    simp only [sep, num, letter, ↓reduceIte] at got
    contradiction


theorem undoBody (h : body typeName xs = some out) :
    first out = xs ∧ recover out = xs := by
  cases xs with
  | nil => contradiction
  | cons x xs =>
    rw [body] at h
    split at h
    next letter =>
      have sep : x ≠ 95 := by
        cases typeName
        · simp [initial, lower] at letter; omega
        · simp [initial, upper] at letter; omega
      obtain ⟨tail, ok, rfl⟩ := Option.map_eq_some_iff.mp h
      simp [recover, first, sep, undoRest _ _ _ ok]
    next => contradiction

theorem inverse (h : render typeName xs = some out) : recover out = xs := by
  rw [render.eq_def] at h
  split at h
  next =>
    obtain ⟨tail, ok, rfl⟩ := Option.map_eq_some_iff.mp h
    rw [recover, (undoBody ok).1]
  next => exact (undoBody h).2

theorem injective (h : render leftRole xs = some out)
    (g : render rightRole ys = some out) : xs = ys :=
  (inverse h).symm.trans (inverse g)


private theorem slashUndo (xs : List Nat) (has : 47 ∈ xs) : 47 ∈ undo xs := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    rcases List.mem_cons.mp has with rfl | member
    · simp [undo, upper]
    · rw [undo]
      split <;> simp [ih member]

private theorem slashFirst (xs : List Nat) (has : 47 ∈ xs) : 47 ∈ first xs := by
  cases xs with
  | nil => contradiction
  | cons x xs =>
    rcases List.mem_cons.mp has with rfl | member
    · simp [first]
    · simp [first, slashUndo xs member]

theorem separated (ok : render role xs = some out) (valid : 47 ∉ xs) : 47 ∉ out := by
  intro has
  apply valid
  rw [← inverse ok, recover.eq_def]
  split
  next rest =>
    simp at has
    exact .tail _ (slashFirst rest has)
  next => exact slashFirst _ has

def segments (xs : List (List Nat)) : Option (List (List Nat)) := xs.mapM (render false)

theorem unpack (h : segments xs = some ys) (valid : ∀ x ∈ xs, 47 ∉ x) :
    ys.map recover = xs ∧ (∀ y ∈ ys, 47 ∉ y) := by
  unfold segments at h
  induction xs generalizing ys with
  | nil => simp at h; subst ys; simp
  | cons x xs ih =>
    rw [List.mapM_cons] at h
    obtain ⟨y, hy, rest⟩ := Option.bind_eq_some_iff.mp h
    obtain ⟨zs, hz, last⟩ := Option.bind_eq_some_iff.mp rest
    cases Option.some.inj last
    obtain ⟨eq, safe⟩ := ih hz (fun a ha => valid a (.tail _ ha))
    constructor
    · rw [List.map_cons, inverse hy, eq]
    · intro a ha
      rcases List.mem_cons.mp ha with rfl | after
      · exact separated hy (valid _ (.head _))
      · exact safe a after

theorem path (h : segments xs = some ys) (valid : ∀ x ∈ xs, 47 ∉ x)
    (nonempty : xs ≠ []) :
    (([47].intercalate ys).splitOn 47).map recover = xs := by
  obtain ⟨eq, safe⟩ := unpack h valid
  have hne : ys ≠ [] := by rintro rfl; exact nonempty eq.symm
  rw [List.splitOn_intercalate _ safe hne, eq]

end Kio.Backend.Spelling

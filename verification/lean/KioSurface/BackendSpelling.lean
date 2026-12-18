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


private theorem keptUndo (low : ¬ upper sep) (xs : List Nat) (has : sep ∈ xs) : sep ∈ undo xs := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    rcases List.mem_cons.mp has with rfl | member
    · simp [undo, low]
    · rw [undo]
      split <;> simp [ih member]

private theorem keptFirst (low : ¬ upper sep) (xs : List Nat) (has : sep ∈ xs) : sep ∈ first xs := by
  cases xs with
  | nil => contradiction
  | cons x xs =>
    rcases List.mem_cons.mp has with rfl | member
    · simp [first]
    · simp [first, keptUndo low xs member]

theorem separated (low : ¬ upper sep) (ok : render role xs = some out) (valid : sep ∉ xs) : sep ∉ out := by
  intro has
  apply valid
  rw [← inverse ok, recover.eq_def]
  split
  next rest =>
    rcases List.mem_cons.mp has with rfl | later
    · exact .head _
    · exact .tail _ (keptFirst low rest later)
  next => exact keptFirst low _ has

def segments (xs : List (List Nat)) : Option (List (List Nat)) := xs.mapM (render false)

theorem unpack (h : segments xs = some ys) (low : ¬ upper sep) (valid : ∀ x ∈ xs, sep ∉ x) :
    ys.map recover = xs ∧ (∀ y ∈ ys, sep ∉ y) := by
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
      · exact separated low hy (valid _ (.head _))
      · exact safe a after

theorem path (h : segments xs = some ys) (low : ¬ upper sep) (valid : ∀ x ∈ xs, sep ∉ x)
    (nonempty : xs ≠ []) :
    (([sep].intercalate ys).splitOn sep).map recover = xs := by
  obtain ⟨eq, safe⟩ := unpack h low valid
  have hne : ys ≠ [] := by rintro rfl; exact nonempty eq.symm
  rw [List.splitOn_intercalate _ safe hne, eq]

/-- Direct value and module names start with a lowercase letter or
    underscore. Escaped components with an uppercase tag cannot collide
    with them, even when the escaping decision depends on the signature. -/
private theorem head {x out : List Nat} (ok : render false x = some out) :
    ∃ b bs, out = b :: bs ∧ ¬ upper b := by
  rw [render.eq_def] at ok
  split at ok
  next =>
    obtain ⟨a, _, rfl⟩ := Option.map_eq_some_iff.mp ok
    exact ⟨_, _, rfl, by decide⟩
  next =>
    cases x with
    | nil => contradiction
    | cons x xs =>
      rw [body] at ok
      split at ok
      next h =>
        obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp ok
        simp [initial, lower] at h
        exact ⟨_, _, rfl, by unfold upper; omega⟩
      next => contradiction

def keyed (tag : Nat) (exact : List Nat → List Nat) (direct full : List Nat)
    (escape : Bool) := if escape then tag :: exact full else direct

private theorem origin (exact : List Nat → List Nat) (one : ∀ a b, exact a = exact b → a = b)
    (high : upper tag) (left : ∃ b bs, l = b :: bs ∧ ¬ upper b)
    (right : ∃ b bs, r = b :: bs ∧ ¬ upper b)
    (same : keyed tag exact l a x = keyed tag exact r b y) :
    (x = false ∧ y = false ∧ l = r) ∨ a = b := by
  obtain ⟨_, _, rfl, lsmall⟩ := left
  obtain ⟨_, _, rfl, rsmall⟩ := right
  cases x <;> cases y <;> simp [keyed] at same
  · exact .inl ⟨rfl, rfl, by simp [same]⟩
  · exact False.elim (lsmall (same.1.symm ▸ high))
  · exact False.elim (rsmall (same.1 ▸ high))
  · exact .inr (one _ _ same)

theorem member (exact : List Nat → List Nat) (one : ∀ a b, exact a = exact b → a = b)
    (high : upper tag) (hx : render false x = some a) (hy : render false y = some b)
    (same : keyed tag exact a a u = keyed tag exact b b v) : x = y := by
  have found := origin exact one high (head hx) (head hy) same
  have eq := found.elim (fun h => h.2.2) id
  exact injective hx (eq.symm ▸ hy)

def moduleKey (exact : List Nat → List Nat) (xs ys : List (List Nat)) :=
  keyed 75 exact ([95].intercalate ys) ([47].intercalate ys) (xs.any (·.contains 95))

private theorem firstSegment {xs ys : List (List Nat)} (h : segments xs = some ys)
    (ne : xs ≠ []) : ∃ b bs, [95].intercalate ys = b :: bs ∧ ¬ upper b := by
  cases xs with
  | nil => contradiction
  | cons x xs =>
    rw [segments, List.mapM_cons] at h
    obtain ⟨y, hy, rest⟩ := Option.bind_eq_some_iff.mp h
    obtain ⟨zs, _, last⟩ := Option.bind_eq_some_iff.mp rest
    cases Option.some.inj last
    obtain ⟨b, bs, rfl, small⟩ := head hy
    cases zs <;> exact ⟨b, _, rfl, small⟩

theorem modules (exact : List Nat → List Nat) (one : ∀ a b, exact a = exact b → a = b)
    (hx : segments xs = some a) (hy : segments ys = some b)
    (nx : xs ≠ []) (ny : ys ≠ []) (vx : ∀ x ∈ xs, 47 ∉ x) (vy : ∀ y ∈ ys, 47 ∉ y)
    (same : moduleKey exact xs a = moduleKey exact ys b) : xs = ys := by
  rcases origin exact one (tag := 75) (by decide) (firstSegment hx nx) (firstSegment hy ny)
    same with ⟨fx, fy, eq⟩ | eq
  · simp at fx fy
    exact (path (sep := 95) hx (by decide) fx nx).symm.trans
      (eq.symm ▸ path (sep := 95) hy (by decide) fy ny)
  · exact (path (sep := 47) hx (by decide) vx nx).symm.trans
      (eq.symm ▸ path (sep := 47) hy (by decide) vy ny)

end Kio.Backend.Spelling

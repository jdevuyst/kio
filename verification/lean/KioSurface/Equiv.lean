namespace Kio.Equiv

/- An arm carries its original source index. The actual comparison may
   evaluate a closure and fail. It only examines representatives. -/
structure Arm (V : Type) where
  index : Nat
  value : V

structure Group (V : Type) where
  first : Arm V
  rest : List (Arm V)

variable {V E K : Type}

def place (compare : V → V → Except E Bool) (a : Arm V) :
    List (Group V) → Except E (List (Group V))
  | [] => .ok [⟨a, []⟩]
  | g :: gs => match compare g.first.value a.value with
    | .error e => .error e
    | .ok true => .ok ({g with rest := g.rest ++ [a]} :: gs)
    | .ok false => (place compare a gs).map (g :: ·)

def group (compare : V → V → Except E Bool) :
    List (Arm V) → List (Group V) → Except E (List (Group V))
  | [], gs => .ok gs
  | a :: as, gs => match place compare a gs with
    | .error e => .error e
    | .ok next => group compare as next

theorem first_error (compare : V → V → Except E Bool) (a : Arm V) (as : List (Arm V))
    (before : List (Group V)) (hit : Group V) (after : List (Group V))
    (skips : ∀ g ∈ before, compare g.first.value a.value = .ok false)
    (fault : compare hit.first.value a.value = .error e) :
    group compare (a :: as) (before ++ hit :: after) = .error e := by
  have bad : place compare a (before ++ hit :: after) = .error e := by
    induction before with
    | nil => simp [place, fault]
    | cons g gs ih =>
      have step := ih (fun x h => skips x (.tail _ h))
      simp [place, skips g (.head _), step, Except.map]
  simp [group, bad]

variable [DecidableEq K] (key : V → K)

def appendKey (k : K) (keys : List K) :=
  if k ∈ keys then keys else keys ++ [k]

def keys (gs : List (Group V)) : List K := gs.map (fun g => key g.first.value)

def members (k : K) : List (Group V) → List (Arm V)
  | [] => []
  | g :: gs =>
    if k = key g.first.value then g.first :: g.rest else members k gs

def same (key : V → K) (a b : V) : Except E Bool := .ok (decide (key a = key b))

theorem insert (a : Arm V) (gs : List (Group V)) :
    ∃ next, place (E := E) (same key) a gs = .ok next ∧
      keys key next = appendKey (key a.value) (keys key gs) ∧
      ∀ k, members key k next = members key k gs ++
        (if k = key a.value then [a] else []) := by
  induction gs with
  | nil =>
    refine ⟨[⟨a, []⟩], rfl, ?_, ?_⟩
    · simp [keys, appendKey]
    · intro k; simp [members]
  | cons g gs ih =>
    by_cases h : key g.first.value = key a.value
    · refine ⟨{g with rest := g.rest ++ [a]} :: gs, ?_, ?_, ?_⟩
      · simp [place, same, h]
      · simp [keys, appendKey, h]
      · intro k; by_cases c : k = key a.value <;> simp [members, h, c]
    · obtain ⟨next, ran, ks, read⟩ := ih
      refine ⟨g :: next, ?_, ?_, ?_⟩
      · simp [place, same, h, ran, Except.map]
      · simp only [keys, List.map_cons] at ks ⊢
        simp [ks, appendKey, Ne.symm h]
        split <;> rfl
      · intro k
        by_cases c : k = key g.first.value
        · subst k; simp [members, h]
        · simp [members, c, read]

def ordered (xs : List (Arm V)) (prior : List K) :=
  xs.foldl (fun ks a => appendKey (key a.value) ks) prior

theorem groups (xs : List (Arm V)) (prior : List (Group V)) :
    ∃ gs, group (E := E) (same key) xs prior = .ok gs ∧
      keys key gs = ordered key xs (keys key prior) ∧
      ∀ k, members key k gs =
        members key k prior ++ xs.filter (fun a => decide (k = key a.value)) := by
  induction xs generalizing prior with
  | nil => exact ⟨prior, rfl, rfl, by simp⟩
  | cons a as ih =>
    obtain ⟨next, step, ks, read⟩ := insert (E := E) key a prior
    obtain ⟨gs, ran, final, found⟩ := ih next
    refine ⟨gs, by simp [group, step, ran], by rw [final, ks]; rfl, ?_⟩
    intro k
    rw [found, read]
    by_cases h : k = key a.value <;> simp [h]

theorem distinct (xs : List (Arm V)) (prior : List K) (h : prior.Nodup) :
    (ordered key xs prior).Nodup := by
  induction xs generalizing prior with
  | nil => exact h
  | cons a as ih =>
    apply ih
    change (appendKey (key a.value) prior).Nodup
    unfold appendKey
    split
    · exact h
    · rename_i miss
      simp [List.nodup_append, h]
      grind

theorem contains (xs : List (Arm V)) (prior : List K) (k : K) :
    k ∈ ordered key xs prior ↔ k ∈ prior ∨ ∃ a ∈ xs, key a.value = k := by
  induction xs generalizing prior with
  | nil => simp [ordered]
  | cons a as ih =>
    change k ∈ ordered key as (appendKey (key a.value) prior) ↔ _
    rw [ih]
    unfold appendKey
    split <;> simp <;> grind

theorem partition (xs : List (Arm V)) (ran : group (E := E) (same key) xs [] = .ok gs) :
    (keys key gs).Nodup ∧
    (∀ k, k ∈ keys key gs ↔ ∃ a ∈ xs, key a.value = k) ∧
    ∀ k, members key k gs = xs.filter (fun a => decide (k = key a.value)) := by
  obtain ⟨_, hit, ks, read⟩ := groups (E := E) key xs []
  rw [ran] at hit
  cases hit
  rw [ks]
  exact ⟨distinct key xs [] .nil, fun k => by simp [contains, keys],
    fun k => by simpa [members] using read k⟩

theorem pass (a : Arm V) (as : List (Arm V))
    (ran : group (E := E) (same key) (a :: as) [] = .ok gs) :
    gs.length = 1 ↔ ∀ b ∈ a :: as, key b.value = key a.value := by
  obtain ⟨nd, mem, _⟩ := partition key _ ran
  have head := (mem (key a.value)).mpr ⟨a, .head _, rfl⟩
  have length : (keys key gs).length = gs.length := by simp [keys]
  rw [← length]
  generalize keys key gs = ks at *
  cases ks with
  | nil => contradiction
  | cons k ks =>
    constructor
    · intro one b m
      have found := (mem _).mpr ⟨b, m, rfl⟩
      simp at one
      subst ks
      simp only [List.mem_singleton] at found head
      exact found.trans head.symm
    · intro all
      have unique : ∀ x ∈ k :: ks, x = key a.value := by
        intro x h
        obtain ⟨v, pos, rfl⟩ := (mem _).mp h
        exact all v pos
      cases ks with
      | nil => rfl
      | cons x xs =>
        have := unique x (by simp)
        have := unique k (by simp)
        simp_all

/-- Only the final argument of one stuck value application can
    contribute the components of a right-associated packet. -/
inductive Term where
  | atom (x : Nat)
  | pair (a b : Term)
  | apply (f t : Term)
  | specialize (f : Term) (ty : Nat)
  | seq (v b : Term)
  deriving DecidableEq

def components : Term → List Term
  | .pair a b => a :: components b
  | t => [t]

def packet : List Term → List Term
  | [] => []
  | [x] => components x
  | x :: y :: ys => x :: packet (y :: ys)

/-- An explicit cursor on unvisited arguments or on the final pair. -/
inductive Cursor where
  | args (xs : List Term)
  | spine (a b : Term)
  | last (b : Term)

def step : Cursor → Option (Term × Cursor)
  | .args [] => none
  | .args (x :: y :: ys) => some (x, .args (y :: ys))
  | .args [.pair a b] => some (a, match b with
    | .pair l r => .spine l r
    | _ => .last b)
  | .args [x] => some (x, .args [])
  | .spine a b => some (a, match b with
    | .pair l r => .spine l r
    | _ => .last b)
  | .last x => some (x, .args [])

def unread : Cursor → List Term
  | .args xs => packet xs
  | .spine l r => l :: components r
  | .last x => [x]

theorem read (c : Cursor) :
    unread c = match step c with
    | none => []
    | some (a, rest) => a :: unread rest := by
  cases c with
  | args xs =>
    match xs with
    | [] | _ :: _ :: _ => rfl
    | [t] =>
      cases t with
      | pair l r => cases r <;> rfl
      | _ => rfl
  | last => rfl
  | spine l r => cases r <;> rfl

inductive Walk : Cursor → List Term → Prop where
  | stop : step c = none → Walk c []
  | next : step c = some (a, d) → Walk d xs → Walk c (a :: xs)

theorem finite (c : Cursor) : Walk c (unread c) := by
  have eq := read c
  cases h : step c with
  | none => rw [h] at eq; rw [eq]; exact .stop h
  | some t =>
    obtain ⟨a, d⟩ := t
    rw [h] at eq
    rw [eq]
    exact .next h (finite d)
termination_by (unread c).length
decreasing_by simp [eq, h]

theorem correct (trace : Walk c xs) : xs = unread c := by
  induction trace with
  | stop h => rw [read, h]
  | next h _ ih => rw [read, h, ih]

theorem compares (xs ys : List Term) :
    (∃ stream, Walk (.args xs) stream ∧ Walk (.args ys) stream) ↔ packet xs = packet ys := by
  constructor
  · rintro ⟨_, x, y⟩
    exact (correct x).symm.trans (correct y)
  · intro same
    exact ⟨packet xs, finite (.args xs), same.symm ▸ (show Walk (.args ys) (packet ys) from finite _)⟩

end Kio.Equiv

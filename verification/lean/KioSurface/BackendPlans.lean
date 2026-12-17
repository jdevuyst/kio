namespace Kio.Backend.Plans

variable {P K V : Type}

/-- The hash selects an arbitrary bucket. Even a collision at every key
    cannot make an unrelated plan eligible for reuse. -/
def intern [DecidableEq K] (identity : P → K) (plans : List P)
    (bucket : List Nat) (p : P) : List P × Nat :=
  match bucket.find? (fun i => (plans[i]?.map identity) = some (identity p)) with
  | some i => (plans, i)
  | none => (plans ++ [p], plans.length)

theorem fetch [DecidableEq K] (identity : P → K) (plans : List P)
    (bucket : List Nat) (p : P) :
    let next := intern identity plans bucket p
    next.1[next.2]?.map identity = some (identity p) := by
  simp only [intern]
  split
  · rename_i i h
    have yes := List.find?_some h
    exact of_decide_eq_true yes
  · simp

theorem stable [DecidableEq K] (identity : P → K) (plans : List P)
    (bucket : List Nat) (p : P) {i : Nat} (prior : plans[i]? = some old) :
    (intern identity plans bucket p).1[i]? = some old := by
  unfold intern
  split
  · exact prior
  · exact (List.getElem?_append_left (List.getElem?_eq_some_iff.mp prior).choose).trans prior

/-- A projection consumes only fields retained by the identity. The
    separately emitted arrays may use different projections. -/
theorem paired [DecidableEq K] (identity : P → K) (plans : List P)
    (bucket : List Nat) (p : P) (later : List P) (values : K → V) :
    let (new, index) := intern identity plans bucket p
    ((new ++ later).map (values ∘ identity))[index]? = some (values (identity p)) := by
  have hit := fetch identity plans bucket p
  cases e : intern identity plans bucket p with
  | mk new idx =>
    rw [e] at hit
    change new[idx]?.map identity = some _ at hit
    obtain ⟨q, atIndex, same⟩ := Option.map_eq_some_iff.mp hit
    dsimp only
    rw [List.getElem?_map, List.getElem?_append_left
      (List.getElem?_eq_some_iff.mp atIndex).choose, atIndex]
    simp [same]

/-- Plan and node are indices into Java lists. Their unsigned halves
    do not overlap in the 64-bit key. -/
def key (plan node : Nat) := plan * 4294967296 + node

theorem unique (low : n < 4294967296) (other : m < 4294967296) :
    key p n = key q m ↔ p = q ∧ n = m := by
  unfold key
  omega

abbrev Entry (V : Type) := Nat × Nat × V

def register (table : Nat → Option V) (e : Entry V) (k : Nat) :=
  if k = key e.1 e.2.1 then some e.2.2 else table k

theorem retrieve (entries : List (Entry V)) (table : Nat → Option V)
    (bounded : ∀ e ∈ entries, e.2.1 < 4294967296)
    (consistent : ∀ x ∈ entries, ∀ y ∈ entries,
      x.1 = y.1 → x.2.1 = y.2.1 → x.2.2 = y.2.2)
    (hit : (p, n, v) ∈ entries) :
    (entries.foldl register table) (key p n) = some v := by
  rw [← List.reverse_reverse entries] at *
  generalize entries.reverse = es at *
  induction es with
  | nil => simp at hit
  | cons x rest ih =>
    simp only [List.reverse_cons] at *
    rw [List.foldl_append, List.foldl_cons, List.foldl_nil, register]
    split
    · rename_i eq
      obtain ⟨hp,hn⟩ := (unique (bounded _ hit) (bounded x (by simp))).mp eq
      exact congrArg some (consistent x (by simp) _ hit hp.symm hn.symm)
    · rename_i ne
      apply ih (fun e mem => bounded e (by simp [mem]))
        (fun a ha b hb => consistent a (by simp [ha]) b (by simp [hb]))
      rcases List.mem_append.mp hit with h | h
      · exact h
      · cases List.mem_singleton.mp h
        exact False.elim (ne rfl)

theorem divided (blocks : List (List (Entry V))) (table : Nat → Option V) :
    blocks.foldl (fun t block => block.foldl register t) table =
      blocks.flatten.foldl register table := by
  induction blocks generalizing table with
  | nil => rfl
  | cons b bs ih => simp only [List.foldl_cons, List.flatten_cons, List.foldl_append, ih]

end Kio.Backend.Plans

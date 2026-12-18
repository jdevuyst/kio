namespace Kio.Backend.Propagation

/-- Keep the result of a visit, so looking up a bit does not re-evaluate its call edges. -/
structure Facts where
  get : Nat → Bool

instance : CoeFun Facts (fun _ => Nat → Bool) := ⟨Facts.get⟩
abbrev Row := Nat × List Nat
abbrev Graph := List Row

/-- Read the current table or a snapshot taken at the start of the pass. -/
inductive View where
  | live
  | snapshot

def consult (view : View) (start now : Facts) :=
  match view with
  | .live => now
  | .snapshot => start

def visit (view : View) (start now : Facts) (row : Row) : Facts :=
  if row.2.any (consult view start now) then ⟨fun i => i == row.1 || now i⟩ else now

def sweep (view : View) (graph : Graph) (start : Facts) :=
  graph.foldl (visit view start) start

inductive Needs (g : Graph) (seed : Facts) : Nat → Prop where
  | direct : seed i = true → Needs g seed i
  | inherits : (i, cs) ∈ g → j ∈ cs → Needs g seed j → Needs g seed i

def Within (x y : Facts) := ∀ i, x i = true → y i = true
def Sound (g : Graph) (seed x : Facts) := ∀ i, x i = true → Needs g seed i

private theorem keep (view : View) (start now : Facts) (row : Row) :
    Within now (visit view start now row) := by
  intro i h
  unfold visit
  split <;> simp [h]

private theorem increase (rows : Graph) : Within now (rows.foldl (visit view start) now) := by
  induction rows generalizing now with
  | nil => exact fun _ h => h
  | cons r rs ih => exact fun i h => ih i (keep _ _ _ _ i h)

private theorem soundVisit (a : Sound g seed start) (b : Sound g seed now) (h : r ∈ g) :
    Sound g seed (visit view start now r) := by
  intro i fact
  unfold visit at fact
  split at fact
  · rename_i called
    obtain ⟨j, edge, has⟩ := List.any_eq_true.mp called
    simp at fact
    rcases fact with eq | prior
    · rw [eq]
      refine .inherits h edge ?_
      cases view
      · exact b _ has
      · exact a _ has
    · exact b i prior
  · exact b i fact

private theorem soundRows (rows : Graph) (scope : rows ⊆ g) (a : Sound g seed start)
    (b : Sound g seed now) : Sound g seed (rows.foldl (visit view start) now) := by
  induction rows generalizing now with
  | nil => exact b
  | cons r rs ih =>
    exact ih (fun _ hr => scope (List.mem_cons_of_mem _ hr))
      (soundVisit a b (scope (List.mem_cons_self ..)))

private theorem visible {rows : Graph} (included : Within start now) (found : (i, cs) ∈ rows)
    (edge : j ∈ cs) (initial : start j = true) :
    rows.foldl (visit view start) now i = true := by
  induction rows generalizing now with
  | nil => contradiction
  | cons r rs ih =>
    rw [List.foldl_cons]
    rcases List.mem_cons.mp found with eq | member
    · subst r
      apply increase rs
      have used : cs.any (consult view start now) = true := by
        apply List.any_eq_true.mpr
        exact ⟨j, edge, by cases view; exact included _ initial; exact initial⟩
      simp [visit, used]
    · exact ih (fun x h => keep _ _ _ _ x (included _ h)) member

def stable (g : Graph) (a b : Facts) := g.all fun r => a r.1 == b r.1

theorem fixed (s : Sound g seed now) (seeds : Within seed now)
    (stop : stable g now (sweep view g now) = true) : ∀ i, now i = true ↔ Needs g seed i := by
  intro i
  refine ⟨s i, fun h => ?_⟩
  induction h with
  | direct h => exact seeds _ h
  | inherits row edge _ ih =>
    have eq := beq_iff_eq.mp (List.all_eq_true.mp stop _ row)
    rw [eq]
    exact visible (fun _ p => p) row edge ih

def missing : Graph → Facts → Nat
  | [], _ => 0
  | r :: rs, now => (if now r.1 then 0 else 1) + missing rs now

theorem decreases (rows : Graph) (le : Within a b) :
    missing rows b ≤ missing rows a ∧ (missing rows b = missing rows a → stable rows a b = true) := by
  induction rows with
  | nil => exact ⟨Nat.le_refl _, fun _ => rfl⟩
  | cons r rs ih =>
    have ⟨bound, eq⟩ := ih
    simp only [missing, stable, List.all_cons, Bool.and_eq_true, beq_iff_eq]
    cases ha : a r.1 <;> cases hb : b r.1
    · exact ⟨by omega, fun h => ⟨rfl, eq (by omega)⟩⟩
    · simp only [Bool.false_eq_true, ↓reduceIte]
      exact ⟨by omega, fun _ => by omega⟩
    · simp [le _ ha] at hb
    · exact ⟨by omega, fun h => ⟨rfl, eq (by omega)⟩⟩

def iterate (view : View) (g : Graph) : Nat → Facts → Option Facts
  | 0, _ => none
  | n+1, now =>
    let next := sweep view g now
    if stable g now next then some now else iterate view g n next

private theorem enough (n : Nat) (count : missing g now < n)
    (sound : Sound g seed now) (origin : Within seed now) (view : View) :
    ∃ result, iterate view g n now = some result ∧ (∀ i, result i = true ↔ Needs g seed i) := by
  induction n generalizing now with
  | zero => omega
  | succ n ih =>
    rw [iterate]
    split
    · exact ⟨now, rfl, fixed sound origin (by assumption)⟩
    · rename_i change
      have more : Within now (sweep view g now) := increase g
      obtain ⟨bound, eq⟩ := decreases g more
      exact ih (now := sweep view g now) (by have := mt eq change; omega)
        (soundRows g (List.Subset.refl _) sound sound) (fun i h => more i (origin i h))

def close (view : View) (g : Graph) (seed : Facts) :=
  iterate view g (missing g seed + 1) seed

theorem reachable (view : View) (g : Graph) (seed : Facts) :
    ∃ result, close view g seed = some result ∧ (∀ i, result i = true ↔ Needs g seed i) :=
  enough _ (Nat.lt_succ_self _) (fun _ h => .direct h) (fun _ h => h) view

theorem same (a b : View) (seed : Facts) (lhs rhs : Graph)
    (rows : ∀ row, row ∈ lhs ↔ row ∈ rhs) :
    close a lhs seed = close b rhs seed := by
  have move : ∀ {g h : Graph}, (∀ row, row ∈ g → row ∈ h) →
      ∀ {i}, Needs g seed i → Needs h seed i := by
    intro g h incl i path
    induction path with
    | direct d => exact .direct d
    | inherits row edge _ ih => exact .inherits (incl _ row) edge ih
  obtain ⟨l, hl, pl⟩ := reachable a lhs seed
  obtain ⟨r, hr, pr⟩ := reachable b rhs seed
  rw [hl, hr]
  congr 1
  suffices l.get = r.get from congrArg Facts.mk this
  funext i
  apply Bool.eq_iff_iff.mpr
  rw [pl i, pr i]
  exact ⟨move (fun row => (rows row).mp), move (fun row => (rows row).mpr)⟩

end Kio.Backend.Propagation

import Std

/- The enrichment key indexes nominal facts by the consuming module
   and visible head. Model paths as byte lists with their lexicographic
   order. The second component's least value is the empty head. -/
namespace Kio.Enrichment

abbrev Path := List Nat
abbrev Head := List Path

def selected (owner row : Path) : Bool :=
  decide (owner ≤ row ∧ row < owner ++ [0])

theorem interval (owner row : Path) :
    selected owner row = (row == owner) := by
  rw [Bool.eq_iff_iff, selected, decide_eq_true_eq, beq_iff_eq]
  induction owner generalizing row with
  | nil =>
    cases row with
    | nil => exact iff_of_true ⟨by decide, by decide⟩ rfl
    | cons b ys => simp [List.cons_lt_cons_iff, List.not_lt_nil]
  | cons a xs ih =>
    cases row with
    | nil => simp
    | cons b ys =>
      simp only [List.cons_append, List.cons_le_cons_iff, List.cons_lt_cons_iff, List.cons.injEq]
      by_cases h : a = b
      · subst b
        simpa using ih ys
      · have hh : b ≠ a := Ne.symm h
        simp only [h, hh, false_and, or_false]
        exact iff_of_false (fun pair => Nat.lt_asymm pair.1 pair.2) id


/-- Retain the complete visible head. The values include the provider's
    identity, which may differ even when the visible head is unchanged. -/
abbrev Table (α : Type) := List ((Path × Head) × α)

structure Facts (P F M : Type) where
  purity : List (Path × P)
  fields : Table F
  members : Table M
  deriving DecidableEq, Repr

variable {P F M : Type}

/-- Projection for the serialized key. The purity map has at most one
    value per module, itself a map of all qualified and bare names. -/
def scope (path : Path) (all : Facts P F M) : Option P × Table F × Table M :=
  (all.purity.lookup path, all.fields.filter fun r => selected path r.1.1,
    all.members.filter fun r => selected path r.1.1)

/-- The optimizer reads members by visible head. Recovery additionally
    joins each field to its member, by the full scoped name. -/
def reads (path : Path) (all : Facts P F M) :
    Option P × List (Head × F × M) × List (Head × M) :=
  (all.purity.lookup path,
   all.fields.filterMap fun (key, field) =>
      if key.1 == path then
        (all.members.lookup key).map fun member => (key.2, field, member)
      else none,
   all.members.filterMap fun (key, member) =>
      if key.1 == path then some (key.2, member) else none)

theorem joined (path : Path) (head : Head) (members : Table M) :
    (members.filter fun r => selected path r.1.1).lookup (path, head) =
      members.lookup (path, head) := by
  induction members with
  | nil => rfl
  | cons row tail ih =>
    rcases row with ⟨⟨owner, key⟩, value⟩
    by_cases eq : owner = path
    · subst owner
      simp only [List.filter_cons, interval path path, beq_self_eq_true,
          ite_true, List.lookup, ih]
    · have diff : (path, head) ≠ (owner, key) := fun h => eq (congrArg Prod.fst h.symm)
      simp only [List.filter_cons, interval path owner, beq_eq_false_iff_ne.mpr eq,
        Bool.false_eq_true, ite_false, List.lookup, beq_eq_false_iff_ne.mpr diff, ih]

def decode (key : Option P × Table F × Table M) :
    Option P × List (Head × F × M) × List (Head × M) :=
  (key.1, key.2.1.filterMap fun (name, field) =>
     (key.2.2.lookup name).map fun member => (name.2, field, member),
   key.2.2.map fun (name, member) => (name.2, member))

theorem complete (path : Path) (all : Facts P F M) :
    decode (scope path all) = reads path all := by
  rcases all with ⟨purity, fields, members⟩
  simp only [decode, scope, reads, Prod.mk.injEq, true_and]
  constructor
  · induction fields with
    | nil => rfl
    | cons row tail ih =>
      rcases row with ⟨⟨owner, key⟩, value⟩
      by_cases eq : owner = path
      · subst owner
        simp only [List.filter_cons, interval path path, beq_self_eq_true, ite_true,
          List.filterMap_cons, joined, ih]
      · simp only [List.filter_cons, interval path owner, beq_eq_false_iff_ne.mpr eq,
          Bool.false_eq_true, ite_false, List.filterMap_cons, ih]
  · induction members with
    | nil => rfl
    | cons row tail ih =>
      rcases row with ⟨⟨owner, key⟩, value⟩
      by_cases eq : owner = path <;> simp [interval, eq] at ih ⊢ <;> exact ih

/-- Both passes use the same typed input. The result can include failure,
    for instance when a field and its member disagree on the provider. -/
theorem reuse {Input Recovered Output : Type} (path : Path)
    {x y : Input} {a b : Facts P F M}
    (recover : Input → Option P → List (Head × F × M) → Recovered)
    (optimize : Recovered → Option P → List (Head × M) → Output)
    (same : (x, scope path a) = (y, scope path b)) :
    optimize (recover x (reads path a).1 (reads path a).2.1)
      (reads path a).1 (reads path a).2.2 =
    optimize (recover y (reads path b).1 (reads path b).2.1)
      (reads path b).1 (reads path b).2.2 := by
  obtain ⟨rfl, eq⟩ := Prod.mk.inj same
  rw [← complete, ← complete, eq]

end Kio.Enrichment

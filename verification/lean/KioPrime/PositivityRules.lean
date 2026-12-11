import KioPrime.VarianceTable
import KioPrime.PositiveFamilies

namespace Kio.Prime.Positivity

/-- Table indices refer to resolved local declaration parameters. A known
    imported slot uses the provider's computed value. A host or abstract
    constructor supplies no variance information. -/
inductive Slot where
  | localSlot (index : Nat)
  | imported (value : Variance)
  | unknown

def lookup (t : Table) : Slot → Variance
  | .localSlot i => t[i]?.getD .inv
  | .imported v => v
  | .unknown => .inv

private theorem lookup_mono (h : Below a b) (slot : Slot) :
    Included (lookup a slot) (lookup b slot) := by
  cases slot with
  | unknown | imported => apply included_refl
  | localSlot i =>
    induction h generalizing i with
    | nil => apply included_refl
    | cons head _ ih =>
      cases i with
      | zero => exact head
      | succ j => exact ih j

/-- Curried application contributes its resolved head once and one edge for
    each argument. An applied higher-kinded parameter is itself invariant
    when computing that parameter's variance. -/
inductive Position where
  | arrow | components | underBinder | abstractHead
  | argument (slot : Slot)

def positions (t : Table) : Slots Position
  | .arrow => (.neg, .pos)
  | .components => (.pos, .pos)
  | .underBinder => (.pos, .unused)
  | .abstractHead => (.inv, .unused)
  | .argument s => (.pos, lookup t s)

theorem unknown_slot (t : Table) (outer : Variance) (i : Nat) :
    check (positions t) outer (.node (.argument .unknown) (.fixed 0) (.member i)) = true ↔
      outer = .unused := by
  cases outer <;> simp [check, positions, lookup, compose, positive]

private theorem positions_mono (h : Below a b) (p : Position) :
    Included (positions a p).1 (positions b p).1 ∧ Included (positions a p).2 (positions b p).2 := by
  cases p with
  | argument s => exact ⟨included_refl _, lookup_mono h s⟩
  | _ => exact ⟨included_refl _, included_refl _⟩

abbrev Shape := Payload Nat Position

/-- Each input row marks occurrences of one formal parameter in its own
    declaration's payload. Local slots in that row can refer to any row. -/
def equations (rows : List Shape) (i : Nat) (t : Table) : Variance :=
  (rows[i]?.map (infer (positions t))).getD .unused

private theorem equations_mono (rows : List Shape) (i : Nat) (a b : Table) (h : Below a b) :
    Included (equations rows i a) (equations rows i b) := by
  unfold equations
  cases rows[i]? with
  | none => apply included_refl
  | some e => exact infer_mono (positions_mono h) e

def inferTable (rows : List Shape) : Table :=
  solve (equations rows) (List.range rows.length) (List.replicate rows.length .unused)

theorem inferTable_length (rows : List Shape) : (inferTable rows).length = rows.length := by
  have h := (solve_extends (equations rows) (List.range rows.length)
    (List.replicate rows.length .unused)).same_length
  exact h.symm.trans (List.length_replicate ..)

theorem inferTable_stable (rows : List Shape) (i : Nat) (index : i < rows.length) :
    addSigns i (equations rows i (inferTable rows)) (inferTable rows) = inferTable rows :=
  solve_stable _ _ _ i (List.mem_range.mpr index)

theorem inferTable_least (rows : List Shape) (bound : Table) (size : bound.length = rows.length)
    (closed : ∀ i, i < rows.length → addSigns i (equations rows i bound) bound = bound) :
    Below (inferTable rows) bound := by
  apply solve_least_above _ (equations_mono rows) _ _ (fun i hi => closed i (List.mem_range.mp hi))
  rw [← size]
  exact unused_below bound

/-- The same theorem checks one singleton or every named member of a mutual
    component. Start at positive on each payload independently. -/
theorem group_accepts_iff (t : Table) (payload : M → Shape) :
    (∀ i, check (positions t) .pos (payload i) = true) ↔
    ∀ i j, ¬ Occurs (positions t) j (payload i) .neg := by
  constructor
  · intro ok i j h
    exact (check_iff _ _).mp (ok i) ⟨j, h⟩
  · intro noNeg i
    exact (check_iff _ _).mpr fun ⟨j, h⟩ => noNeg i j h

end Kio.Prime.Positivity

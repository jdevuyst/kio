import KioSurface.StructuralRecursion

namespace Kio.Fold

open StructuralRecursion

inductive Items (A : Type) where
  | values (xs : List A)
  | count (n : Nat)

def inputs : Items A → List (Option A)
  | .values xs => xs.map some
  | .count n => List.replicate n none

def next : Items A → Option (Option A × Items A)
  | .values [] | .count 0 => none
  | .values (x :: xs) => some (some x, .values xs)
  | .count (n+1) => some (none, .count n)

theorem cursor (items : Items A) :
    match next items with
    | none => inputs items = []
    | some (x, rest) => inputs items = x :: inputs rest := by
  cases items with
  | values xs => cases xs <;> rfl
  | count n => cases n <;> simp [next, inputs, List.replicate_succ]

/-- Each return from the callback resumes the same cursor. A signalled
    fault carries an internal value and does not skip subsequent items. -/
structure Reply (S A : Type) where
  result : S
  calls : List (S × Option A)
  first : Option Fault

def resume (step : S → Option A → Run S) (seen : Option Fault) (acc : S) (items : Items A) :
    Option (Reply S A) :=
  match _h : next items with
  | none => some ⟨acc, [], seen⟩
  | some (arg, rest) => do
    let reply ← step acc arg
    let later ← resume step (seen.or reply.first) reply.value rest
    return {later with calls := (acc, arg) :: later.calls}
termination_by (inputs items).length
decreasing_by
  have c := cursor items
  rw [_h] at c
  simp [show inputs items = arg :: inputs rest from c]

def observe (seen : Option Fault) (r : Observed S) : Observed S :=
  ⟨r.value, seen.or r.first⟩

def erase (reply : Reply S A) : Observed S := ⟨reply.result, reply.first⟩

/-- Agreement includes divergence of a called handler, the first error
    from an outer operation, and the final internal accumulator. -/
theorem agrees (step : S → Option A → Run S) (seen : Option Fault) (acc : S) (items : Items A) :
    (resume step seen acc items).map erase =
      (foldInputs step acc (inputs items)).map (observe seen) := by
  rw [resume]
  have c := cursor items
  cases h : next items with
  | none =>
    rw [h] at c
    simp [show inputs items = [] from c, foldInputs, erase, ret, observe]
  | some pair =>
    obtain ⟨x, rest⟩ := pair
    rw [h] at c
    rw [show inputs items = x :: inputs rest from c, foldInputs]
    cases t : step acc x with
    | none => simp [t, StructuralRecursion.bind]
    | some r =>
      have ih := agrees step (seen.or r.first) r.value rest
      cases later : resume step (seen.or r.first) r.value rest <;>
        cases tail : foldInputs step r.value (inputs rest) <;>
        simp [t, StructuralRecursion.bind, later, tail] at ih ⊢
      rename_i actual desired
      cases seen <;> simpa [observe, erase, Option.or] using ih
termination_by (inputs items).length
decreasing_by
  have size := cursor items
  rw [h] at size
  simp [show inputs items = x :: inputs rest from size]

theorem order (step : S → Option A → Run S) (seen : Option Fault) (acc : S) (items : Items A)
    (done : resume step seen acc items = some reply) :
    reply.calls.map Prod.snd = inputs items := by
  rw [resume] at done
  have c := cursor items
  cases h : next items with
  | none =>
    rw [h] at c done
    simp at done
    rw [← done, show inputs items = [] from c]
    rfl
  | some pair =>
    obtain ⟨x, rest⟩ := pair
    rw [h] at c done
    simp [Option.bind_eq_some_iff] at done
    obtain ⟨r, _, t, ok, rfl⟩ := done
    simp [order _ _ _ _ ok, show inputs items = x :: inputs rest from c]
termination_by (inputs items).length
decreasing_by
  have size := cursor items
  rw [h] at size
  simp [show inputs items = x :: inputs rest from size]

theorem total {P : S → Prop} (step : S → Option A → Run S)
    (good : ∀ s x, P s → Computes P (step s x)) (seen : Option Fault)
    (acc : S) (start : P acc) (items : Items A) :
    ∃ r, resume step seen acc items = some r ∧ P r.result ∧
      r.calls.length = (inputs items).length := by
  obtain ⟨out, ok, post⟩ := computesFold (Q := fun _ => True)
    (xs := inputs items) (fun s x h _ => good s x h) start (by simp)
  have h := agrees step seen acc items
  rw [ok, Option.map_some] at h
  obtain ⟨r, done, e⟩ := Option.map_eq_some_iff.mp h
  have eq : r.result = out.value := congrArg Observed.value e
  exact ⟨r, done, eq.symm ▸ post,
    by rw [← order _ _ _ _ done, List.length_map]⟩

end Kio.Fold

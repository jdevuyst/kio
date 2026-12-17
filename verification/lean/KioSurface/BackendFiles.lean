namespace Kio.Backend.Files

abbrev Bytes := List Nat

/-- One length token denotes the fixed eight-byte field. Each tag or
    element of a name or payload denotes one byte. -/
def field (x tail : Bytes) := x.length :: (x ++ tail)

theorem cut {x y xs ys : Bytes} (eq : field x xs = field y ys) :
    x = y ∧ xs = ys := by
  obtain ⟨len, rest⟩ := List.cons.inj eq
  have front := congrArg (List.take x.length) rest
  rw [List.take_left, len, List.take_left] at front
  subst y
  exact ⟨rfl, List.append_cancel_left rest⟩

inductive Tree where
  | endDir
  | file (name contents : Bytes) (rest : Tree)
  | dir (name : Bytes) (inside rest : Tree)

/-- D, E, F are consecutive ASCII bytes. A final E closes the root. -/
def wire : Tree → Bytes → Bytes
  | .endDir, tail => 69 :: tail
  | .file n x more, tail => 70 :: field n (field x (wire more tail))
  | .dir n child more, tail => 68 :: field n (wire child (wire more tail))

theorem splitTree (a b : Tree) (xs ys : Bytes)
    (same : wire a xs = wire b ys) : a = b ∧ xs = ys := by
  induction a generalizing b xs ys with
  | endDir => cases b <;> simp_all [wire]
  | file n x more ih =>
    cases b with
    | endDir | dir => simp [wire] at same
    | file m y rest =>
      obtain ⟨rfl, next⟩ := cut (List.cons.inj same).2
      obtain ⟨rfl, last⟩ := cut next
      obtain ⟨rfl, rfl⟩ := ih rest xs ys last
      exact ⟨rfl, rfl⟩
  | dir n child more inner outer =>
    cases b with
    | endDir | file => simp [wire] at same
    | dir m sub rest =>
      obtain ⟨rfl, next⟩ := cut (List.cons.inj same).2
      obtain ⟨rfl, last⟩ := inner sub _ _ next
      obtain ⟨rfl, rfl⟩ := outer rest xs ys last
      exact ⟨rfl, rfl⟩

/-- A key identifies a filesystem entry in one admitted target. -/
abbrev Writes := List (Nat × Bytes)

def writeAll (entries : Writes) (key : Nat) : Option Bytes :=
  entries.foldl (fun old file => if file.1 = key then some file.2 else old) none

theorem written (xs : Writes) (unique : (xs.map Prod.fst).Nodup) :
    writeAll xs key = some bytes ↔ (key, bytes) ∈ xs := by
  induction xs with
  | nil => simp [writeAll]
  | cons p xs ih =>
    obtain ⟨k, v⟩ := p
    simp only [List.map_cons, List.nodup_cons] at unique
    have old := ih unique.2
    by_cases eq : k = key
    · subst k
      have missing : (key, bytes) ∉ xs := fun mem =>
        unique.1 (List.mem_map_of_mem (f := Prod.fst) mem)
      have keep : ∀ ys : Writes, key ∉ ys.map Prod.fst →
          ys.foldl (fun old file => if file.1 = key then some file.2 else old) (some v) =
            some v := by
        intro ys
        induction ys with
        | nil => simp
        | cons h ys step =>
          simp only [List.map_cons, List.mem_cons, not_or]
          intro absent
          simpa [Ne.symm absent.1] using step absent.2
      simp [writeAll, keep xs unique.1, missing, eq_comm (a := v)]
    · unfold writeAll at *
      simp [eq, Ne.symm eq, old]

theorem schedule (a b : Writes) (unique : (a.map Prod.fst).Nodup) (order : a.Perm b) :
    writeAll a = writeAll b := by
  have other := (order.map Prod.fst).nodup_iff.mp unique
  funext k
  apply Option.ext
  intro v
  change writeAll a k = some v ↔ writeAll b k = some v
  rw [written a unique, written b other]
  exact order.mem_iff

end Kio.Backend.Files

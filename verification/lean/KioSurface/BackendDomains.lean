import KioSurface.BackendPackets

namespace Kio.Backend.Typed.Packets

open Erasure

/-- A value stage exposes its first parameters separately. Its final
    parameter receives all remaining slots. An implicit unit consumes
    no public argument. -/
def groups : Nat → List α → List (List α)
  | 0, _ | _, [] => []
  | 1, x :: xs => [x :: xs]
  | n + 2, x :: xs => [x] :: groups (n+1) xs

theorem nativeArgs (n : Nat) (xs : List (Raw V)) :
    ∀ args, adapt n xs = some args → n ≤ xs.length →
      (groups n xs).map packet = args := by
  induction n generalizing xs with
  | zero => cases xs <;> simp [adapt, groups] <;> grind
  | succ k ih =>
    cases k with
    | zero => cases xs <;> simp [adapt, groups] <;> grind
    | succ k =>
      cases xs with
      | nil => simp [adapt]
      | cons x xs =>
        intro args h bound
        simp only [adapt, Option.map_eq_some_iff] at h
        obtain ⟨tail, ht, rfl⟩ := h
        simp [groups, packet, ih xs tail ht (by simp at bound; omega)]

theorem partition (n : Nat) (xs : List α) (ok : xs ≠ [] → 0 < n) :
    (groups n xs).flatten = xs ∧ ∀ g ∈ groups n xs, g ≠ [] := by
  induction n generalizing xs with
  | zero =>
    have : xs = [] := by cases xs <;> simp_all
    simp [this, groups]
  | succ k ih =>
    cases xs with
    | nil => simp [groups]
    | cons x xs =>
      cases k with
      | zero => simp [groups]
      | succ k =>
        obtain ⟨ordered, covered⟩ := ih xs (by omega)
        simp [groups, ordered]
        exact covered

inductive Stage (V : Type) where
  | erased
  | value (arity : Nat) (slots : List (Raw V))

def domains : Stage V → List (List (Raw V))
  | .erased => []
  | .value n xs => groups n xs

/-- The private ABI can require a unit even for an empty native call. -/
inductive Agrees : Stage V → List (Raw V) → Prop where
  | erased : Agrees .erased []
  | implicit : Agrees (.value 1 []) []
  | supplied : n ≤ xs.length → adapt n xs = some args → Agrees (.value n xs) args

def slots : Stage V → List (Raw V)
  | .erased => []
  | .value _ xs => xs

theorem covered {s : Stage V} {args : List (Raw V)} (h : Agrees s args) :
    (domains s).flatten = slots s ∧ (domains s).map packet = args := by
  cases h with
  | erased | implicit => exact ⟨rfl, rfl⟩
  | @supplied n xs _ bound compatible =>
    refine ⟨(partition n xs ?_).1, nativeArgs n xs _ compatible bound⟩
    intro h
    cases n with
    | zero => cases xs <;> simp_all [adapt]
    | succ => omega

inductive Layout : List (Stage V) → List (List (Raw V)) → Prop where
  | nil : Layout [] []
  | cons : Agrees s a → Layout ss more → Layout (s :: ss) (a :: more)

/-- Combining interleaved type and value stages loses no slot and checks
    exactly one domain per public argument, in native order. -/
theorem complete {stages : List (Stage V)} {args} (hs : Layout stages args) :
    (stages.flatMap domains).flatten = stages.flatMap slots ∧
    (stages.flatMap domains).map packet = args.flatten := by
  induction hs with
  | nil => exact ⟨rfl, rfl⟩
  | cons h _ ih =>
    obtain ⟨hx, hy⟩ := covered h
    simp [hx, hy, ih.1, ih.2, List.map_append]

end Kio.Backend.Typed.Packets

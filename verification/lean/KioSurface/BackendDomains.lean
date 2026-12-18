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

/-- Names are identities for the source strings. The two lists are the
    decoded module path and tagged owner array, before JSON escaping. -/
inductive Owner where
  | host (name : Nat)
  | exported (name : Nat)
  | ctor (nominal member : Nat)
  | projector (nominal member : Nat)
  deriving DecidableEq

abbrev Site := List Nat × Owner

def siteKey (s : Site) : List Nat × List Nat :=
  (s.1, match s.2 with
  | .host n => [0,n]
  | .exported n => [1,n]
  | .ctor t m => [2,t,m]
  | .projector t m => [3,t,m])

theorem identity (x y : Site) : siteKey x = siteKey y ↔ x = y := by
  rcases x with ⟨p,a⟩
  rcases y with ⟨q,b⟩
  cases a <;> cases b <;> simp [siteKey]

abbrev Entry (V : Type) := Site × Option (List (Stage V) × Nat)
abbrev Plan (V : Type) := List (List (Raw V)) × Nat

def install (seen : (List Nat × List Nat) → Option (Plan V)) (row : Entry V) :=
  match row.2 with
  | none => seen
  | some (stages, result) => fun k =>
    if k = siteKey row.1 then some (stages.flatMap domains, result) else seen k

def readSite (rows : List (Entry V)) (s : Site) :=
  (rows.foldl install (fun _ => none)) (siteKey s)

private theorem unaffected (rows : List (Entry V)) (s : Site)
    (absent : s ∉ rows.map Prod.fst) (seen) :
    (rows.foldl install seen) (siteKey s) = seen (siteKey s) := by
  induction rows generalizing seen with
  | nil => rfl
  | cons row rows ih =>
    simp only [List.map_cons, List.mem_cons, not_or] at absent
    rw [List.foldl_cons, ih absent.2]
    have different := mt (identity s row.1).mp absent.1
    cases e : row.2 <;> simp [install, e, different]

/-- Even if another owner uses the same spelling, the lookup at a
    crossing finds exactly this site's domains and result index. -/
theorem lookupSite (rows : List (Entry V)) (s : Site)
    (unique : (rows.map Prod.fst).Nodup)
    (member : (s,action) ∈ rows) :
    readSite rows s = action.map (fun a => (a.1.flatMap domains, a.2)) := by
  suffices general : ∀ seen : (List Nat × List Nat) → Option (Plan V),
      seen (siteKey s) = none →
      (rows.foldl install seen) (siteKey s) = action.map (fun a => (a.1.flatMap domains, a.2)) from
    general _ rfl
  induction rows with
  | nil => contradiction
  | cons row rows ih =>
    intro seen empty
    simp only [List.map_cons, List.nodup_cons] at unique
    rw [List.foldl_cons]
    rcases List.mem_cons.mp member with eq | rest
    · subst row
      rw [unaffected rows s unique.1]
      cases action <;> simp [install, empty]
    · apply ih unique.2 rest
      have ne : s ≠ row.1 := by
        intro eq
        apply unique.1
        exact List.mem_map.mpr ⟨_, rest, eq⟩
      have different := mt (identity s row.1).mp ne
      cases e : row.2 <;> simp [install, e, empty, different]

theorem checkedSite {result : Nat} (rows : List (Entry V)) (s : Site)
    (unique : (rows.map Prod.fst).Nodup)
    (live : (s, some (stages, result)) ∈ rows) (layout : Layout stages args) :
    ∃ groups, readSite rows s = some (groups, result) ∧
      groups.flatten = stages.flatMap slots ∧ groups.map packet = args.flatten := by
  exact ⟨_, lookupSite rows s unique live, complete layout⟩

end Kio.Backend.Typed.Packets

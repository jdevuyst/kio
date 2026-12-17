import KioSurface.Selecting
import KioSurface.GoalOccurs

namespace Kio.Surface.Ordinary.Selecting.Zonk

open Kio.Prime

/-- A snapshot of the effective bindings. Ambient rigids are atoms,
    distinct from the indices bound within a scheme. -/
abbrev Snapshot := Nat → Option View

def refs : View → List Nat
  | .goal i => [i]
  | .pair _ a b => refs a ++ refs b
  | .all _ b => refs b
  | _ => []

def children (s : Snapshot) : GoalOccurs.Graph :=
  fun i => match s i with
  | none => []
  | some v => refs v

def rebuild (env : Nat → View) : View → View
  | .goal i => env i
  | .pair op a b => .pair op (rebuild env a) (rebuild env b)
  | .all k b => .all k (rebuild env b)
  | t => t

def slot (s : Snapshot) : Nat → Nat → View
  | 0, i => .goal i
  | d+1, i => match s i with
    | none => .goal i
    | some v => rebuild (slot s d) v

theorem pointwise (v : View) (a b : Nat → View) (eq : ∀ i ∈ refs v, a i = b i) :
    rebuild a v = rebuild b v := by
  induction v <;> simp_all [refs, rebuild]

variable {s : Snapshot} {rank : Nat → Nat}

theorem stable (good : GoalOccurs.Ranked (children s) rank)
    (n m i : Nat) (lo : rank i < n) (hi : rank i < m) :
    slot s n i = slot s m i := by
  induction n generalizing m i with
  | zero => omega
  | succ n ih =>
    cases m with
    | zero => omega
    | succ m =>
      cases bound : s i with
      | none => simp [slot, bound]
      | some v =>
        simp only [slot, bound]
        apply pointwise
        intro j mem
        have := good i j (by simpa [children, bound] using mem)
        apply ih <;> omega

def expand (s : Snapshot) (rank : Nat → Nat) (i : Nat) := slot s (rank i + 1) i

theorem unfoldSlot (good : GoalOccurs.Ranked (children s) rank) (i : Nat) :
    expand s rank i = ((s i).map (rebuild (expand s rank))).getD (.goal i) := by
  unfold expand
  cases bound : s i with
  | none => simp [slot, bound]
  | some v =>
    simp only [slot, bound, Option.map_some, Option.getD_some]
    apply pointwise
    intro j mem
    have := good i j (by simpa [children, bound] using mem)
    exact stable good _ _ _ this (Nat.lt_add_one _)

theorem rebuildFree (v : View) (env : Nat → View)
    (h : ∀ i ∈ refs v, env i = .goal i) : rebuild env v = v := by
  induction v <;> simp_all [refs, rebuild]

/-- Every remaining occurrence has no binding. Thus fetching a
    fully traversed result again cannot expose a new head. -/
theorem openOnly (good : GoalOccurs.Ranked (children s) rank)
    (i d : Nat) (height : rank i < d) :
    ∀ j ∈ refs (slot s d i), s j = none := by
  induction d generalizing i with
  | zero => omega
  | succ n ih =>
    cases bound : s i with
    | none => simp [slot,bound,refs]
    | some v =>
      have lift (w : View) (lt : ∀ k ∈ refs w, rank k < n) :
          ∀ j ∈ refs (rebuild (slot s n) w), s j = none := by
        induction w with
        | goal k => exact ih k (lt _ (by simp [refs]))
        | pair op a b ha hb =>
          simp only [refs, List.forall_mem_append] at lt
          simp only [rebuild, refs, List.forall_mem_append]
          exact ⟨ha lt.1, hb lt.2⟩
        | all _ w h => exact h lt
        | _ => simp [refs,rebuild]
      simp only [slot, bound]
      apply lift
      intro k hk
      have := good i k (by simpa [children,bound] using hk)
      omega

theorem idempotent (good : GoalOccurs.Ranked (children s) rank) (v : View) :
    rebuild (expand s rank) (rebuild (expand s rank) v) =
      rebuild (expand s rank) v := by
  induction v with
  | goal i =>
    apply rebuildFree
    intro k hk
    rw [unfoldSlot good k, openOnly good i _ (Nat.lt_add_one _) k hk]
    rfl
  | _ => simp_all [rebuild]

def Satisfies (s : Snapshot) (g h : Nat → Ty) : Prop :=
  ∀ i v, s i = some v → g i = fill g h v

theorem compose (v : View) (g h : Nat → Ty) (env : Nat → View) :
    fill g h (rebuild env v) = fill (fun j => fill g h (env j)) h v := by
  induction v <;> simp_all [fill, rebuild]

theorem extendsFree (good : GoalOccurs.Ranked (children s) rank) (g h : Nat → Ty) :
    Satisfies s (fun j => fill g h (expand s rank j)) h := by
  intro i v bound
  conv => lhs; whnf; rw [unfoldSlot good i, bound]
  exact compose v g h _

theorem preserves (ok : Satisfies s g h) (d i : Nat) : fill g h (slot s d i) = g i := by
  induction d generalizing i with
  | zero => rfl
  | succ d ih =>
    cases bound : s i with
    | none => simp [slot, bound, fill]
    | some v =>
      simp only [slot, bound, compose]
      rw [funext ih, ← ok i v bound]

/-- Exactly the completions satisfying the stored equations remain.
    Additional kind or scope restrictions are separate judgments. -/
theorem results (good : GoalOccurs.Ranked (children s) rank) (v : View) (h : Nat → Ty) (t : Ty) :
    (∃ g, fill g h (rebuild (expand s rank) v) = t) ↔
      ∃ g, Satisfies s g h ∧ fill g h v = t := by
  constructor
  · rintro ⟨g, eq⟩
    rw [compose] at eq
    exact ⟨_, extendsFree good g h, eq⟩
  · rintro ⟨g, ok, rfl⟩
    refine ⟨g, ?_⟩
    rw [compose, show (fun j => fill g h (expand s rank j)) = g from
        funext (fun j => preserves ok _ j)]

theorem universal (good : GoalOccurs.Ranked (children s) rank) (v : View) (t : Ty) :
    knownForall (rebuild (expand s rank) v) = some t ↔
      ∃ k b, t = .all k b ∧ ∀ g h, Satisfies s g h → fill g h v = t := by
  rw [Selecting.exact]
  constructor
  · rintro ⟨k, b, rfl, all⟩
    refine ⟨k,b,rfl,?_⟩
    intro g h ok
    obtain ⟨g', eq⟩ := (results good v h _).mpr ⟨g, ok, rfl⟩
    exact eq.symm.trans (all g' h)
  · rintro ⟨k, b, rfl, all⟩
    refine ⟨k,b,rfl,?_⟩
    intro g h
    obtain ⟨g', ok, eq⟩ := (results good v h _).mp ⟨g, rfl⟩
    exact eq.symm.trans (all g' h ok)

end Kio.Surface.Ordinary.Selecting.Zonk

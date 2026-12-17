import KioSurface.Zonk
import KioSurface.GoalUnion

namespace Kio.Surface.Ordinary.Selecting.GoalCommits

open Kio.Prime GoalOccurs Zonk

structure Store where
  table : Snapshot
  rank : Nat → Nat
  ok : Ranked (children table) rank

abbrev Eqn := Nat × View

def rhs (s : Store) (v : View) := rebuild (expand s.table s.rank) v

def write (s : Store) (e : Eqn) : Snapshot :=
  fun i => if i = e.1 then some (rhs s e.2) else s.table i

theorem edge (s : Store) (e : Eqn) :
    children (write s e) = assign (children s.table) e.1 (refs (rhs s e.2)) := by
  funext i
  by_cases eq : i = e.1 <;> simp [write, children, assign, eq]

/-- After the current bindings have been followed, the occurs test
    admits exactly the assignments that leave a usable next snapshot. -/
theorem usable (s : Store) (e : Eqn) (free : s.table e.1 = none)
    (depth : ∀ i ∈ refs (rhs s e.2), s.rank i ≤ d) :
    (refs (rhs s e.2)).any (search (children s.table) e.1 d []) = false ↔
      ∃ rank, Ranked (children (write s e)) rank := by
  rw [edge]
  exact safe s.ok (by simp [children, free]) depth

theorem current (s : Store) (v : View) (ok : Satisfies s.table g h) :
    fill g h (rhs s v) = fill g h v := by
  unfold rhs
  rw [compose, show (fun j => fill g h (expand s.table s.rank j)) = g from
    funext (fun j => preserves ok _ j)]

theorem solution (s : Store) (e : Eqn) (free : s.table e.1 = none) :
    Satisfies (write s e) g h ↔ Satisfies s.table g h ∧ g e.1 = fill g h e.2 := by
  constructor
  · intro later
    have before : Satisfies s.table g h := by
      intro i v hv
      have ne : i ≠ e.1 := by intro eq; rw [eq, free] at hv; contradiction
      exact later i v (by simp [write, ne, hv])
    exact ⟨before, (later _ _ (show write s e e.1 = some (rhs s e.2) by simp [write])).trans
      (current s _ before)⟩
  · rintro ⟨ok, eq⟩ i v hv
    by_cases same : i = e.1
    · subst i
      simp [write] at hv
      subst v
      exact eq.trans (current s _ ok).symm
    · exact ok i v (by simpa [write, same] using hv)

/-- The equation list records what a branch committed. A rejected
    speculative branch contributes no equation. -/
inductive Commits : Store → List Eqn → Store → Prop where
  | done : Commits s [] s
  | step : s.table e.1 = none → next.table = write s e →
      Commits next es out → Commits s (e :: es) out

theorem all (plan : Commits s es out) :
    Satisfies out.table g h ↔ Satisfies s.table g h ∧ ∀ e ∈ es, g e.1 = fill g h e.2 := by
  induction plan with
  | done => simp
  | step free update _ ih =>
    rw [ih, update, solution _ _ free]
    simp [and_assoc]

def observe (s : Store) (v : View) := knownForall (rhs s v)

theorem witness (plan : Commits s es out) (v : View) (t : Ty) :
    observe out v = some t ↔ ∃ k b, t = .all k b ∧
      ∀ g h, Satisfies s.table g h → (∀ e ∈ es, g e.1 = fill g h e.2) → fill g h v = t := by
  rw [observe, rhs, universal out.ok]
  simp only [all plan, and_imp]

theorem kept (plan : Commits s es out) (known : observe s v = some t) :
    observe out v = some t := by
  obtain ⟨k,b,shape,answer⟩ := (universal s.ok _ _).mp known
  exact (witness plan _ _).mpr ⟨k,b,shape, fun g h ok _ => answer g h ok⟩

theorem equivalent (a : Commits s es left) (b : Commits s fs right)
    (same : ∀ e, e ∈ es ↔ e ∈ fs) (v : View) :
    observe left v = observe right v := by
  apply Option.ext
  intro t
  simp only [witness a, witness b, same]

theorem progress (s : Store) (e : Eqn) (free : s.table e.1 = none)
    (depth : ∀ i ∈ refs (rhs s e.2), s.rank i ≤ d)
    (check : (refs (rhs s e.2)).any (search (children s.table) e.1 d []) = false) :
    ∃ out, Commits s [e] out := by
  obtain ⟨r, good⟩ := (usable s e free depth).mp check
  exact ⟨⟨write s e, r, good⟩, Commits.step (next := ⟨write s e, r, good⟩) free rfl .done⟩

def undo (s : Store) (changes : Nat → List View) : Snapshot :=
  fun i => GoalUnion.rollback
    ((changes i).foldl GoalUnion.write ⟨s.table i, none⟩)

theorem restored (s : Store) (changes : Nat → List View) :
    undo s changes = s.table := by
  funext i
  exact GoalUnion.transaction _ _

theorem retry (s again : Store) (changes : Nat → List View)
    (rollback : again.table = undo s changes) (v : View) :
    observe again v = observe s v := by
  rw [restored] at rollback
  apply Option.ext
  intro t
  rw [observe, observe, rhs, rhs, universal again.ok, universal s.ok, rollback]

end Kio.Surface.Ordinary.Selecting.GoalCommits

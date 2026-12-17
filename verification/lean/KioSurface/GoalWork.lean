import KioSurface.GoalCommits

namespace Kio.Surface.Ordinary.Selecting.GoalWork

open Kio.Prime Zonk GoalCommits

abbrev Constraint := View × View
abbrev Queue := List Constraint

def holds (g h : Nat → Ty) (e : Constraint) := fill g h e.1 = fill g h e.2
def solves (s : Store) (pending : Queue) (g h : Nat → Ty) :=
  Satisfies s.table g h ∧ ∀ e ∈ pending, holds g h e

theorem head :
    solves s (e :: es) g h ↔ holds g h e ∧ solves s es g h := by
  simp [solves, and_left_comm]

def parts (x y a b : View) (rest : Queue) : Queue := (x,a) :: (y,b) :: rest

/-- Record only accepted structural steps, with local binders numbered
    in a common scope. Operational failures such as a forbidden escape
    of a rigid are outside structural equality. -/
inductive Steps : Store → Queue → Store → Queue → Prop where
  | done : Steps s es s es
  | exchange : es.Perm fs → Steps s fs t rest → Steps s es t rest
  | flip : Steps s ((x,y) :: es) t rest → Steps s ((y,x) :: es) t rest
  | same : Steps s es t rest → Steps s ((x,x) :: es) t rest
  | follow : Steps s ((rhs s x,rhs s y) :: es) t rest → Steps s ((x,y) :: es) t rest
  | bind : s.table i = none → next.table = write s (i,x) → Steps next es t rest →
      Steps s ((.goal i,x) :: es) t rest
  | pair : Steps s (parts x y a b es) t rest →
      Steps s ((.pair op x y,.pair op a b) :: es) t rest
  | scheme : Steps s ((x,y) :: es) t rest → Steps s ((.all k x,.all k y) :: es) t rest

theorem exactSolutions (run : Steps s es t rest) :
    solves t rest g h ↔ solves s es g h := by
  induction run with
  | done => rfl
  | exchange perm _ ih => rw [ih]; simp only [solves, perm.mem_iff]
  | flip _ ih => rw [ih]; simp [head, holds, eq_comm]
  | same _ ih => rw [ih, head]; simp [holds]
  | @follow s x y _ _ _ _ ih =>
    rw [ih]
    simp only [head, holds]
    exact ⟨fun ⟨eq,ok⟩ => ⟨by rw [← current s x ok.1, ← current s y ok.1]; exact eq, ok⟩,
      fun ⟨eq,ok⟩ => ⟨by rw [current s x ok.1, current s y ok.1]; exact eq, ok⟩⟩
  | @bind s i x next _ _ _ free update _ ih =>
    rw [ih, head]
    simp only [solves, update, solution s (i,x) free, holds, fill]
    rw [and_assoc, and_left_comm]
  | pair _ ih => rw [ih]; simp [parts, head, holds, fill, and_assoc]
  | scheme _ ih => rw [ih]; simp [head, holds, fill]

/-- The sequence of writes can differ, including their number and direction.
    Only the constraints at the start of each successful run matter. -/
theorem sameAnswer (first : Steps s es t []) (second : Steps s fs u [])
    (same : ∀ g h, solves s es g h ↔ solves s fs g h) (v : View) :
    observe t v = observe u v := by
  have model (g h) : Satisfies t.table g h ↔ Satisfies u.table g h := by
    have a := (exactSolutions (g:=g) (h:=h) first).trans
      ((same g h).trans (exactSolutions second).symm)
    simpa [solves] using a
  apply Option.ext
  intro a
  rw [observe, observe, rhs, rhs, universal t.ok, universal u.ok]
  simp only [model]

def orient (reverse : Constraint → Bool) (e : Constraint) :=
  if reverse e then e.swap else e

theorem reorder (order : (es.map (orient reverse)).Perm fs) (s : Store) (g h) :
    solves s es g h ↔ solves s fs g h := by
  have flip (e : Constraint) : holds g h (orient reverse e) ↔ holds g h e := by
    unfold orient
    split <;> simp [holds, eq_comm]
  simp only [solves, ← order.mem_iff, List.forall_mem_map, flip]

theorem independent (first : Steps s es t []) (second : Steps s fs u [])
    (order : (es.map (orient reverse)).Perm fs) (v : View) :
    observe t v = observe u v :=
  sameAnswer first second (reorder order s) v

def size : Ty → Nat
  | .binary _ a b => size a + size b + 1
  | .all _ b => size b + 1
  | _ => 1

theorem nested (v : View) (mem : i ∈ refs v) (g h) :
    v = .goal i ∨ size (g i) < size (fill g h v) := by
  induction v with
  | goal j =>
    simp [refs] at mem
    exact .inl (by rw [mem])
  | all k body ih =>
    right
    simp only [fill, size]
    rcases ih mem with same | lt
    · rw [same, fill]; omega
    · omega
  | pair op x y il ir =>
    right
    simp only [fill, size]
    rcases List.mem_append.mp mem with left | right
    · rcases il left with same | lt
      · rw [same, fill]; omega
      · omega
    · rcases ir right with same | lt
      · rw [same, fill]; omega
      · omega
  | _ => simp [refs] at mem

def outer : Ty → Ty
  | .binary f _ _ => .binary f .unit .unit
  | .all k _ => .all k .unit
  | t => t

def rigid : View → Option Ty
  | .goal _ | .infer _ => none
  | t => some (outer (fill one one t))

theorem fixed (v : View) (known : rigid v = some t) (g h) :
    outer (fill g h v) = t := by
  cases v <;> first | contradiction | exact Option.some.inj known

inductive Conflict : Constraint → Prop where
  | cycle : i ∈ refs v → v ≠ .goal i → Conflict (.goal i,v)
  | clash : rigid x = some a → rigid y = some b → a ≠ b → Conflict (x,y)

theorem rejected (partialRun : Steps s es t (c :: rest)) (bad : Conflict c) :
    ¬ solves s es g h := by
  intro ok
  have eq := (head.mp ((exactSolutions partialRun).mpr ok)).1
  cases bad with
  | @cycle v i mem proper =>
    have lt := (nested v mem g h).resolve_left proper
    change g i = fill g h v at eq
    rw [eq] at lt
    exact Nat.lt_irrefl _ lt
  | clash l r ne =>
    apply ne
    rw [← fixed _ l g h, ← fixed _ r g h]
    exact congrArg outer eq

theorem exclusive (partialRun : Steps s es t (c :: rest)) (bad : Conflict c)
    (order : (es.map (orient reverse)).Perm fs) : ¬ Steps s fs u [] := by
  intro ok
  have last : solves u [] (fun j => fill one one (expand u.table u.rank j)) one :=
    ⟨extendsFree u.ok one one, by simp⟩
  exact rejected partialRun bad ((reorder order s _ _).mpr ((exactSolutions ok).mp last))

end Kio.Surface.Ordinary.Selecting.GoalWork

import KioSurface.Equiv

namespace Kio.Equiv.Discharge

/- Evaluation can fail at a particular arm. Only after every value is ready
   can comparing representatives fail, with the entire claim as its site. -/
inductive Fault (E : Type) where
  | arm (index : Nat) (error : E)
  | comparison (error : E)

variable {E V : Type}

def evaluate : Nat → List (Except E V) → Except (Fault E) (List (Arm V))
  | _, [] => .ok []
  | i, .error e :: _ => .error (.arm i e)
  | i, .ok v :: xs => (evaluate (i + 1) xs).map (⟨i, v⟩ :: ·)

def run (compare : V → V → Except E Bool) (xs : List (Except E V)) :
    Except (Fault E) (List (Group V)) :=
  match evaluate 0 xs with
  | .error e => .error e
  | .ok values => match group compare values [] with
    | .error e => .error (.comparison e)
    | .ok gs => .ok gs

theorem armAt (i : Nat) (ready : List V) (bad : E) (rest : List (Except E V)) :
    evaluate i (ready.map Except.ok ++ .error bad :: rest) =
      .error (.arm (i + ready.length) bad) := by
  induction ready generalizing i with
  | nil => rfl
  | cons v vs ih =>
    simp only [List.map_cons, List.cons_append, evaluate, ih, Except.map, List.length_cons]
    rw [show i + 1 + vs.length = i + (vs.length + 1) by omega]

theorem fault_first (compare : V → V → Except E Bool) (ready : List V)
    (bad : E) (rest : List (Except E V)) :
    run compare (ready.map Except.ok ++ .error bad :: rest) =
      .error (.arm ready.length bad) := by
  simp [run, armAt]

def numbered : Nat → List V → List (Arm V)
  | _, [] => []
  | i, v :: vs => ⟨i, v⟩ :: numbered (i + 1) vs

theorem ready (i : Nat) (vs : List V) :
    evaluate (E := E) i (vs.map Except.ok) = .ok (numbered i vs) := by
  induction vs generalizing i with
  | nil => rfl
  | cons v vs ih => simp [evaluate, ih, Except.map, numbered]

theorem resume (compare : V → V → Except E Bool) (prefixArms suffixArms : List (Arm V))
    (initial prior : List (Group V))
    (done : group compare prefixArms initial = .ok prior) :
    group compare (prefixArms ++ suffixArms) initial = group compare suffixArms prior := by
  induction prefixArms generalizing initial with
  | nil =>
    simp [group] at done
    subst initial
    rfl
  | cons a as ih =>
    simp only [List.cons_append, group] at done ⊢
    split at done
    · contradiction
    · rename_i next _
      exact ih next done

theorem comparison (compare : V → V → Except E Bool) (vs : List V)
    (left : List (Arm V)) (a : Arm V) (right : List (Arm V))
    (splitArms : numbered 0 vs = left ++ a :: right)
    (before : List (Group V)) (hit : Group V) (after : List (Group V))
    (done : group compare left [] = .ok (before ++ hit :: after))
    (skips : ∀ g ∈ before, compare g.first.value a.value = .ok false)
    (fault : compare hit.first.value a.value = .error e) :
    run compare (vs.map Except.ok) = .error (.comparison e) := by
  simp only [run, ready, splitArms, resume compare left _ _ _ done,
    first_error compare a right before hit after skips fault]

theorem success (compare : V → V → Except E Bool) (vs : List V) (gs : List (Group V)) :
    run compare (vs.map Except.ok) = .ok gs ↔ group compare (numbered 0 vs) [] = .ok gs := by
  simp only [run, ready]
  cases group compare (numbered 0 vs) [] <;> simp

end Kio.Equiv.Discharge

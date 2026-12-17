import KioSurface.BackendStages

namespace Kio.Backend.Optimization

variable {σ E A B C X : Type}

/- A syntactically pure operand must run successfully without changing
   the heap, observing mutable state or emitting a trace. -/
structure Operand (σ E A : Type) where
  run : Run σ E A
  pure : Bool
  sound : pure = true → ∃ x, run = ret x

abbrev Items (σ E A : Type) := List (Operand σ E A)

def skip (items : Items σ E A) (kept : Run σ E B) : Run σ E B :=
  (items.filter fun x => !x.pure).foldr (fun x acc => seqRun x.run fun _ => acc) kept

theorem drop (xs : Items σ E A) (kept : Run σ E B) :
    skip xs kept = seqRun (operands (xs.map Operand.run)) (fun _ => kept) := by
  induction xs with
  | nil => exact (Stages.left [] _).symm
  | cons x xs ih =>
    rw [List.map_cons, operands, Stages.bind_assoc]
    simp only [Stages.bind_assoc, Stages.left, ← ih]
    by_cases ok : x.pure = true
    · obtain ⟨v, hv⟩ := x.sound ok
      simp [skip, ok, hv, Stages.left]
    · simp [skip, ok]

theorem quiet (xs : Items σ E A) (ok : xs.all Operand.pure = true) :
    ∃ vs, operands (xs.map Operand.run) = ret vs := by
  induction xs with
  | nil => exact ⟨[], rfl⟩
  | cons x xs ih =>
    simp only [List.all_cons, Bool.and_eq_true] at ok
    obtain ⟨v, hv⟩ := x.sound ok.1
    obtain ⟨vs, hvs⟩ := ih ok.2
    exact ⟨v :: vs, by simp only [List.map_cons, operands, hv, hvs, Stages.left]⟩

theorem merge (xs ys : List (Run σ E A)) (k : List A → Run σ E B) :
    seqRun (operands (xs ++ ys)) k =
      seqRun (operands xs) (fun a => seqRun (operands ys) fun b => k (a ++ b)) := by
  induction xs generalizing k with
  | nil => simp [operands, Stages.left]
  | cons x xs ih =>
    simp only [List.cons_append, operands, Stages.bind_assoc, Stages.left]
    congr 1
    funext v
    rw [ih]

/-- The original tuple evaluates its chosen element before the suffix.
    The rewrite moves it after all retained effects. -/
def project (before : Items σ E A) (chosen : Operand σ E A) (after : Items σ E A) :=
  seqRun (operands (before.map Operand.run)) fun _ =>
    seqRun chosen.run fun value => seqRun (operands (after.map Operand.run)) fun _ => ret value

def canPick (chosen : Operand σ E A) (after : Items σ E A) :=
  chosen.pure || after.all Operand.pure

theorem pick (before : Items σ E A) (chosen : Operand σ E A) (after : Items σ E A)
    (ok : canPick chosen after = true) :
    skip (before ++ after) chosen.run = project before chosen after := by
  rw [drop, List.map_append, merge, project]
  congr 1
  funext _
  rcases Bool.or_eq_true_iff.mp ok with h | h
  · obtain ⟨v, hv⟩ := chosen.sound h
    rw [hv, Stages.left]
  · obtain ⟨vs, hvs⟩ := quiet after h
    rw [hvs, Stages.left]
    simp only [Stages.left, Stages.right]

theorem width (xs : List (Run σ E A))
    (f g : List A → Run σ E B) (same : ∀ vs, vs.length = xs.length → f vs = g vs) :
    seqRun (operands xs) f = seqRun (operands xs) g := by
  induction xs generalizing f g with
  | nil => simp only [operands, Stages.left, same [] rfl]
  | cons x xs ih =>
    simp only [operands, Stages.bind_assoc, Stages.left]
    congr 1
    funext v
    apply ih
    intro vs h
    exact same _ (by simp [h])

theorem field (before : Items σ E A) (chosen : Operand σ E A) (after : Items σ E A)
    (ok : canPick chosen after = true) :
    seqRun (operands ((before ++ chosen :: after).map Operand.run))
        (fun vs => ret vs[before.length]?) =
      seqRun (skip (before ++ after) chosen.run) (fun v => ret (some v)) := by
  rw [pick _ _ _ ok, List.map_append, merge, project, Stages.bind_assoc]
  apply width
  intro vs len
  rw [List.length_map] at len
  simp only [List.map_cons, operands, Stages.bind_assoc, Stages.left]
  congr 1
  funext x
  congr 1
  funext ys
  rw [← len, List.getElem?_append_right (by omega), Nat.sub_self]
  rfl

theorem suffix (before after : Items σ E A) :
    seqRun (operands ((before ++ after).map Operand.run)) (fun vs => ret (vs.drop before.length)) =
      skip before (operands (after.map Operand.run)) := by
  rw [drop, List.map_append, merge]
  apply width
  intro vs len
  rw [List.length_map] at len
  simp only [← len, List.drop_left, Stages.right]

theorem discard (arg : Operand σ E A) (body : Run σ E B) (ok : arg.pure = true) :
    seqRun arg.run (fun _ => body) = body := by
  obtain ⟨x, hx⟩ := arg.sound ok
  rw [hx, Stages.left]

theorem impossible (arg : Run σ E A) (body : A → Run σ E B) (other : A → Run σ E C)
    (no_value : ∀ s x, (arg s).answer ≠ .ok x) (s : σ) :
    ∃ t h e, seqRun arg body s = ⟨t, h, .error e⟩ ∧ seqRun arg other s = ⟨t, h, .error e⟩ := by
  unfold seqRun
  cases eq : arg s with
  | mk t h answer =>
    cases answer with
    | ok x => exact False.elim (no_value s x (by rw [eq]))
    | error e => exact ⟨t, h, e, rfl, rfl⟩

/-- A single unconditional use can cross a prefix of computations only
    when that prefix or the binding is inert. -/
theorem move (arg : Operand σ E A) (prior : Operand σ E B) (k : A → B → Run σ E C)
    (ok : arg.pure = true ∨ prior.pure = true) :
    seqRun arg.run (fun x => seqRun prior.run (k x)) =
    seqRun prior.run (fun y => seqRun arg.run (fun x => k x y)) := by
  rcases ok with h | h
  · obtain ⟨x, hx⟩ := arg.sound h
    simp only [hx, Stages.left]
  · obtain ⟨y, hy⟩ := prior.sound h
    simp only [hy, Stages.left]

theorem immediate (body : A → Run σ E B) (arg : Run σ E A) (invalid : Run σ E B) :
    application (ret (fun xs : List A => match xs with
      | [x] => body x
      | _ => invalid)) [arg] = seqRun arg body := by
  simp only [application, operands, Stages.left, Stages.bind_assoc]

theorem nullary (body : Run σ E B) (arg : Option (Run σ E Unit)) :
    application (ret (fun _ : List Unit => body)) arg.toList =
    match arg with
    | none => body
    | some x => seqRun x fun _ => body := by
  cases arg <;> simp only [Option.toList, application, operands, Stages.left, Stages.bind_assoc]

theorem inverse (wrap : A → B) (get : B → A) (law : ∀ x, get (wrap x) = x)
    (v : Run σ E A) :
    seqRun (seqRun v (fun x => ret (wrap x))) (fun y => ret (get y)) = v := by
  simp only [Stages.bind_assoc, Stages.left, law, Stages.right]

theorem branch (b : Bool) (l r : Run σ E A) :
    seqRun (ret b) (fun x => if x then l else r) = if b then l else r := Stages.left _ _

/-- View a product along its right spine. At the last slot the entire
    remaining product is the value. -/
def fieldAt (xs : List A) (i n : Nat) :=
  if i + 1 = n then xs.drop i else (xs.drop i).take 1

theorem compose (xs : List A) (i j b : Nat) :
    fieldAt (fieldAt xs i (i+1)) j b = fieldAt xs (i+j) (i+b) := by
  simp [fieldAt, List.drop_drop, Nat.add_assoc]

theorem reconstruct (xs : List A) :
    (List.finRange xs.length).map (fun i => xs[i]) = xs := by
  apply List.ext_getElem
  · simp
  · intro i _ _
    simp

/-- Each pass can reject the input and still be followed by another.
    Child cleanup runs only after a sweep with some change. -/
abbrev Pass (X : Type) := X → X × Bool

def sweep (ps : List (Pass X)) (x : X) :=
  ps.foldl (fun p f => let z := f p.1; (z.1, p.2 || z.2)) (x, false)

def optimize (ps : List (Pass X)) (children : X → X) : Nat → X → X
  | 0, x => x
  | n+1, x =>
    let (y, changed) := sweep ps x
    if changed then optimize ps children n (children y) else y

theorem bounded (observe : X → A) (ps : List (Pass X)) (children : X → X)
    (sound : ∀ p ∈ ps, ∀ x, observe (p x).1 = observe x)
    (descend : ∀ x, observe (children x) = observe x) (n : Nat) (x : X) :
    observe (optimize ps children n x) = observe x := by
  have round (x : X) : observe (sweep ps x).1 = observe x := by
    unfold sweep
    generalize false = changed
    induction ps generalizing x changed with
    | nil => rfl
    | cons p ps ih =>
      simp only [List.foldl_cons]
      rw [ih (fun q h => sound q (List.mem_cons_of_mem _ h)), sound p List.mem_cons_self]
  induction n generalizing x with
  | zero => rfl
  | succ n ih =>
    simp only [optimize]
    split
    · rw [ih, descend, round]
    · exact round x

/-- One computed slot remains eager. The enclosing continuation can use
    the other values in any order, including under a lambda or a branch. -/
theorem retain (before after : Items σ E A) (middle : Run σ E A)
    (k : List A → Run σ E B) (left : before.all Operand.pure = true)
    (right : after.all Operand.pure = true) :
    ∃ a b, operands (before.map Operand.run) = ret a ∧
      operands (after.map Operand.run) = ret b ∧
      seqRun (operands (before.map Operand.run ++ middle :: after.map Operand.run)) k =
        seqRun middle (fun x => k (a ++ x :: b)) := by
  obtain ⟨a, ha⟩ := quiet before left
  obtain ⟨b, hb⟩ := quiet after right
  exact ⟨a, b, ha, hb, by rw [merge, ha, Stages.left, operands, hb]
                          simp only [Stages.bind_assoc, Stages.left]⟩

theorem select (items : List A) (which : List (Fin items.length)) :
    operands (which.map (fun i => ret (σ := σ) (E := E) items[i])) =
      ret (which.map (fun i => items[i])) := by
  induction which with
  | nil => rfl
  | cons i rest ih => simp only [List.map_cons, operands, ih, Stages.left]

theorem bindOnce (x : Run σ E (List A)) :
    seqRun x (fun items => operands ((List.finRange items.length).map
      (fun i => ret items[i]))) = x := by
  simp only [select, reconstruct, Stages.right]

theorem thunks (cond : Run σ E Bool) (l r : Unit → Run σ E A) :
    seqRun cond (fun b => seqRun (ret l) (fun yes => seqRun (ret r)
      (fun no => (if b then yes else no) ()))) =
    seqRun cond (fun b => if b then l () else r ()) := by
  congr 1
  funext b
  cases b <;> simp [Stages.left]

end Kio.Backend.Optimization

import KioSurface.BackendStages

namespace Kio.Backend.Fusion

abbrev Env (V : Type) := Nat → V

variable {σ E V I J A : Type} {P : I → Type} {Q : J → Type}

def put (e : Env V) (i : Nat) (x : V) : Env V := fun j => if i = j then x else e j

/-- A block's footprint bounds every observation of its lexical
    environment. The heap and trace pass through the computation. -/
structure Block (σ E V A : Type) where
  free : Nat → Prop
  run : Env V → Run σ E A
  uses : ∀ (x y : Env V), (∀ i, free i → x i = y i) → run x = run y

def leaf (reads : List Nat) (body : List V → Run σ E A) : Block σ E V A where
  free i := i ∈ reads
  run e := body (reads.map e)
  uses _ _ h := congrArg body (List.map_congr_left h)

structure Arm (σ E V X A : Type) where
  param : Nat
  pack : X → V
  body : Block σ E V A

abbrev Arms (σ E V : Type) {I : Type} (P : I → Type) (A : Type) := (i : I) → Arm σ E V (P i) A

def choose (arms : Arms σ E V P A) (e : Env V) (v : Sigma P) : Run σ E A :=
  let arm := arms v.1
  arm.body.run (put e arm.param (arm.pack v.2))

def dispatch (scrutinee : Block σ E V (Sigma P)) (arms : Arms σ E V P A) :
    Block σ E V A where
  free j := scrutinee.free j ∨ ∃ i, (arms i).body.free j ∧ (arms i).param ≠ j
  run e := seqRun (scrutinee.run e) (choose arms e)
  uses x y agree := by
    rw [scrutinee.uses x y (fun i h => agree i (.inl h))]
    congr 1
    funext v
    apply (arms v.1).body.uses
    intro j free
    unfold put
    split
    · rfl
    · next diff => exact agree j (.inr ⟨v.1, free, diff⟩)

def safe (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A) :=
  ∀ i j, ¬ (outer j).body.free (inner i).param

def distribute (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A) :
    Arms σ E V P A :=
  fun i => ⟨(inner i).param, (inner i).pack, dispatch (inner i).body outer⟩

theorem no_capture (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A)
    (ok : safe inner outer) (e : Env V) (v : Sigma P) :
    choose outer (put e (inner v.1).param ((inner v.1).pack v.2)) = choose outer e := by
  funext u
  apply (outer u.1).body.uses
  intro j read
  simp only [put]
  have diff : (inner v.1).param ≠ j := fun eq => ok v.1 u.1 (eq.symm ▸ read)
  simp [diff]

theorem preserves (scrutinee : Block σ E V (Sigma P))
    (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A) (ok : safe inner outer) :
    (dispatch scrutinee (distribute inner outer)).run =
      (dispatch (dispatch scrutinee inner) outer).run := by
  funext e
  simp only [dispatch, Stages.bind_assoc]
  congr 1
  funext v
  exact congrArg (seqRun (choose inner e v)) (no_capture inner outer ok e v)

theorem footprint [Nonempty I] (scrutinee : Block σ E V (Sigma P))
    (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A) (ok : safe inner outer) (j : Nat) :
    (dispatch scrutinee (distribute inner outer)).free j ↔
      (dispatch (dispatch scrutinee inner) outer).free j := by
  simp only [dispatch, distribute]
  constructor
  · rintro (h | ⟨i, body | h, diff⟩)
    · exact .inl (.inl h)
    · exact .inl (.inr ⟨i, body, diff⟩)
    · exact .inr h
  · rintro ((h | ⟨i, body, diff⟩) | ⟨k, body, diff⟩)
    · exact .inl h
    · exact .inr ⟨i, .inl body, diff⟩
    · obtain ⟨i⟩ := ‹Nonempty I›
      exact .inr ⟨i, .inr ⟨k, body, diff⟩, fun eq => ok i k (eq.symm ▸ body)⟩

def rewrite (scrutinee : Block σ E V (Sigma P))
    (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A)
    (size budget : Nat) [Decidable (safe inner outer)] : Block σ E V A × Bool :=
  if size ≤ budget ∧ safe inner outer then
    (dispatch scrutinee (distribute inner outer), true)
  else (dispatch (dispatch scrutinee inner) outer, false)

theorem guarded (scrutinee : Block σ E V (Sigma P))
    (inner : Arms σ E V P (Sigma Q)) (outer : Arms σ E V Q A)
    (size budget : Nat) [Decidable (safe inner outer)] :
    let original := dispatch (dispatch scrutinee inner) outer
    let out := rewrite scrutinee inner outer size budget
    out.1.run = original.run ∧ (out.2 = false → out.1 = original) ∧
      (out.2 = true ↔ size ≤ budget ∧ safe inner outer) := by
  unfold rewrite
  split
  · next ok => exact ⟨preserves _ _ _ ok.2, by simp, by simp [ok]⟩
  · next bad => simp [bad]

def map (f : X → A) (b : Block σ E V X) : Block σ E V A where
  free := b.free
  run e := seqRun (b.run e) (fun x => ret (f x))
  uses x y h := by rw [b.uses x y h]

def bind (arg : Block σ E V X) (arm : Arm σ E V X A) : Block σ E V A where
  free i := arg.free i ∨ (arm.body.free i ∧ arm.param ≠ i)
  run e := seqRun (arg.run e) fun v => arm.body.run (put e arm.param (arm.pack v))
  uses x y h := by
    rw [arg.uses x y (fun i hi => h i (.inl hi))]
    congr 1
    funext v
    apply arm.body.uses
    intro i read
    unfold put
    split
    · rfl
    · next diff => exact h i (.inr ⟨read, diff⟩)

theorem inject (arms : Arms σ E V P A) (i : I) (arg : Block σ E V (P i)) :
    (dispatch (map (Sigma.mk i) arg) arms).run = (bind arg (arms i)).run := by
  funext e
  simp only [dispatch, map, bind, Stages.bind_assoc]
  congr 1

end Kio.Backend.Fusion

import KioSurface.BackendDispatch

namespace Kio.Backend.Prefix
variable {V σ E R : Type}

/-- The last arm is a continuation. It can receive an arbitrarily deep
    uninspected sum, including an opaque value at the very last position. -/
def inspect (c : Encoding V) : Nat → Nat → V → Nat × V × List V
  | 0, i, x => (i, x, [])
  | n+1, i, x =>
    match c.view x with
    | .inl a => (i, a, [x])
    | .inr b =>
      let p := inspect c n (i+1) b
      (p.1, p.2.1, x :: p.2.2)

theorem execution (c : Encoding V) (n start : Nat) (x : V) :
    let p := inspect c n start x
    (p.1, p.2.1) = walk c n start x := by
  induction n generalizing start x with
  | zero => rfl
  | succ n ih =>
    cases h : c.view x <;> simp only [inspect, walk, h]
    apply ih

theorem reads (c : Encoding V) (limit rest i start : Nat) (v : V) (ok : i ≤ limit + rest) :
    let p := inspect c limit start (encode c (limit + rest) i v)
    p.1 = start + min i limit ∧
    p.2.1 = (if i < limit then v else encode c rest (i - limit) v) ∧
    p.2.2.length = min (i+1) limit := by
  induction limit generalizing i start with
  | zero => simp [inspect]
  | succ n ih =>
    rw [Nat.succ_add] at ok ⊢
    cases i with
    | zero => simp [encode, inspect, c.onLeft]
    | succ i =>
      have h := ih i (start+1) (by omega)
      dsimp only at h
      simp only [encode, inspect, c.onRight, h.1, h.2.1, h.2.2, List.length_cons,
        Nat.succ_lt_succ_iff, Nat.succ_sub_succ_eq_sub]
      exact ⟨by omega, trivial, by omega⟩

theorem selected (c : Encoding V) (early : List (Arm σ E V R)) (last : Arm σ E V R)
    (rest i : Nat) (v : V) (ok : i ≤ early.length + rest) :
    switchBody c last early (encode c (early.length + rest) i v) =
      some (if h : i < early.length then early[i] v
        else last (encode c rest (i - early.length) v)) := by
  have h := reads c early.length rest i 0 v ok
  dsimp only at h
  simp only [switchBody, ← execution, h.1, h.2.1, Nat.zero_add]
  by_cases k : i < early.length
  · simp [k, Nat.min_eq_left (Nat.le_of_lt k), List.getElem?_append_left k]
  · simp [k, Nat.min_eq_right (Nat.le_of_not_gt k)]

/-- Each chunk represents one generated dispatch. A stop can be followed
    by further chunks. Its remaining continuation can observe the entire
    tail, run effects or fail. -/
def chunk (c : Encoding V) (early : List (Arm σ E V R)) (last : Arm σ E V R)
    (bad : Run σ E R) : Arm σ E V R :=
  fun x => (switchBody c last early x).getD bad

theorem append (c : Encoding V) (l r : List (Arm σ E V R)) (last : Arm σ E V R) :
    original c last (l ++ r) = original c (original c last r) l := by
  induction l with
  | nil => funext x; rfl
  | cons f l ih =>
    funext v
    simp only [List.cons_append, original, ih]

theorem chunks (c : Encoding V) (groups : List (List (Arm σ E V R))) (last : Arm σ E V R)
    (bad : Run σ E R) :
    groups.foldr (fun fs cont => chunk c fs cont bad) last = original c last groups.flatten := by
  induction groups with
  | nil => funext x; rfl
  | cons fs groups ih =>
    rw [List.foldr_cons, ih, List.flatten_cons, append]
    funext x
    simp only [chunk, switch_original, Option.getD_some]

/-- A later dispatch may build its first handler by running code in the
    environment of the whole tagged tail. The final pair can compute both
    handlers, in order. Folding the groups leaves that work inside the
    selected continuation. -/
structure Group (σ E V R : Type) where
  start : V → Factory σ E (Arm σ E V R)
  ready : List (Arm σ E V R)

def compiled (c : Encoding V) (bad : Run σ E R) (last : Arm σ E V R) :
    List (Group σ E V R) → Arm σ E V R
  | [], x => last x
  | g :: gs, x => fused c (ret x) (g.start x) g.ready (compiled c bad last gs) bad

def calls (c : Encoding V) (last : Arm σ E V R) :
    List (Group σ E V R) → Arm σ E V R
  | [], x => last x
  | g :: gs, x => strictEither (ret (c.view x)) (g.start x)
      (.ready (original c (calls c last gs) g.ready))

theorem factories (c : Encoding V) (bad : Run σ E R) (last : Arm σ E V R)
    (groups : List (Group σ E V R)) : compiled c bad last groups = calls c last groups := by
  induction groups with
  | nil => funext x; rfl
  | cons g gs ih =>
    funext x
    simp only [compiled, calls, fused_call, ih]
    funext s
    simp [seqRun, ret]

theorem complete (c : Encoding V) (input : Run σ E V) (bad : Run σ E R)
    (l r : V → Factory σ E (Arm σ E V R)) (groups : List (Group σ E V R)) :
    seqRun input (compiled c bad (fun x => dispatch (ret (c.view x)) (l x) (r x)) groups) =
      seqRun input (calls c (fun x => strictEither (ret (c.view x)) (l x) (r x)) groups) := by
  simp only [factories, either_order]

end Kio.Backend.Prefix

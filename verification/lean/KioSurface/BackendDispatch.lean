import KioSurface.Backend

namespace Kio.Backend

variable {V σ E R : Type}

/- The emitted loop counts right steps as it goes. Its bound is the
   number of remaining tag reads, never the number of remaining arms. -/
def walk (c : Encoding V) : Nat → Nat → V → Nat × V
  | 0, i, v => (i, v)
  | n+1, i, v =>
    match c.view v with
    | .inl x => (i, x)
    | .inr y => walk c n (i+1) y

theorem walk_decode (c : Encoding V) (n i : Nat) (v : V) :
    walk c n i v = (i + (decode (peel c n v)).1, (decode (peel c n v)).2) := by
  induction n generalizing i v with
  | zero => rfl
  | succ n ih =>
    cases hv : c.view v with
    | inl x => simp [walk, peel, hv, decode]
    | inr y =>
      simp only [walk, peel, hv, decode, ih]
      rw [Nat.add_assoc, Nat.add_comm 1]

/- Immediate handlers in the suffix are values. The final one may itself
   run a nested match that retains its entire argument. -/
abbrev Arm (σ E V R : Type) := V → Run σ E R

def original (c : Encoding V) (last : Arm σ E V R) : List (Arm σ E V R) → Arm σ E V R
  | [], v => last v
  | f :: fs, v =>
    strictEither (ret (c.view v)) (.ready f) (.ready (original c last fs))

theorem cases_original (c : Encoding V) (last : Arm σ E V R) (fs : List (Arm σ E V R)) (v : V) :
    nested (fs ++ [last]) (peel c fs.length v) = some (original c last fs v) := by
  induction fs generalizing v with
  | nil => rfl
  | cons f fs ih =>
    cases hv : c.view v <;>
      simp only [List.length_cons, List.cons_append, peel, hv, nested, ih, original] <;> rfl

def switchBody (c : Encoding V) (last : Arm σ E V R) (fs : List (Arm σ E V R))
    (v : V) : Option (Run σ E R) :=
  let p := walk c fs.length 0 v
  (fs ++ [last])[p.1]?.map fun f => f p.2

theorem switch_original (c : Encoding V) (last : Arm σ E V R) (fs : List (Arm σ E V R)) (v : V) :
    switchBody c last fs v = some (original c last fs v) := by
  rw [← cases_original, ← chain]
  simp [switchBody, walk_decode, indexed]

/- An arbitrary fallback makes a missing branch observable. The first
   producer can be effectful. Flattening requires the inner ones to be
   immediate and independent of the eliminated tail binder. -/
def fused (c : Encoding V) (input : Run σ E V)
    (first : Factory σ E (Arm σ E V R)) (fs : List (Arm σ E V R))
    (last : Arm σ E V R) (bad : Run σ E R) :=
  seqRun input fun v => prepare first fun f =>
    (switchBody c last (f :: fs) v).getD bad

theorem fused_call (c : Encoding V) (input : Run σ E V)
    (first : Factory σ E (Arm σ E V R)) (fs : List (Arm σ E V R))
    (last : Arm σ E V R) (bad : Run σ E R) :
    fused c input first fs last bad =
    (seqRun input fun v =>
      strictEither (ret (c.view v)) first (.ready (original c last fs))) := by
  unfold fused
  congr 1
  funext v
  simp only [prepare_correct, switch_original, Option.getD_some, original]
  funext h
  simp only [strictEither, seqRun, ret, produce]
  cases (produce first h) with
  | mk t s a => cases a <;> simp

/- When the next two handlers are computed, the recovered match stops.
   Its final arm receives the still-tagged pair. Neither factory may run
   on an earlier arm, even if its result would be discarded. -/
def resumePair (c : Encoding V) (l r : Factory σ E (Arm σ E V R)) : Arm σ E V R :=
  fun tail => dispatch (ret (c.view tail)) l r

theorem stopped_chain (c : Encoding V) (l r : Factory σ E (Arm σ E V R))
    (early : List (Arm σ E V R)) (x : V) (i : Nat) (h : i ≤ early.length + 1) :
    switchBody c (resumePair c l r) early (encode c (early.length + 1) i x) =
      some (if hi : i < early.length then early[i] x else
        strictEither (ret (if i = early.length then Sum.inl x else Sum.inr x)) l r) := by
  rw [switch_original]
  induction early generalizing i with
  | nil =>
    cases i with
    | zero => simp [original, resumePair, encode, c.onLeft, either_order]
    | succ i => simp [original, resumePair, encode, c.onRight, either_order]
  | cons f rest ih =>
    cases i with
    | zero =>
      simp only [List.length_cons, encode, c.onLeft, original, Nat.zero_lt_succ, dite_true,
        List.getElem_cons_zero]
      rfl
    | succ i =>
      have step := Option.some.inj (ih i (by simpa using h))
      simp only [List.length_cons, encode, original, c.onRight, Nat.succ_lt_succ_iff,
        List.getElem_cons_succ, Nat.succ.injEq]
      exact congrArg some step

end Kio.Backend

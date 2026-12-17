import KioSurface.Backend

namespace Kio.Backend

variable {σ E V H : Type}

/- A boundary can transform both the argument and result. The base action
   includes the check of active observations on normal return. -/
abbrev Action (σ E V : Type) := V → Run σ E V

structure Boundary (σ E V : Type) where
  enter : Action σ E V
  exit : Action σ E V

def wrapped (body : Action σ E V) : List (Boundary σ E V) → Action σ E V
  | [], v => body v
  | b :: bs, v => seqRun (b.enter v) fun x => seqRun (wrapped body bs x) b.exit

def returns : List (Action σ E V) → Run σ E V → Run σ E V
  | [], out => out
  | f :: fs, out => returns fs (seqRun out f)

def descend (body : Action σ E V) :
    List (Boundary σ E V) → List (Action σ E V) → Action σ E V
  | [], pending, v => returns pending (body v)
  | b :: bs, pending, v =>
    seqRun (b.enter v) fun x => descend body bs (b.exit :: pending) x

private theorem returns_after (pending : List (Action σ E V))
    (entry : Run σ E V) (next : Action σ E V) :
    returns pending (seqRun entry next) =
      seqRun entry (fun x => returns pending (next x)) := by
  induction pending generalizing next with
  | nil => rfl
  | cons f fs ih =>
    have assoc : seqRun (seqRun entry next) f =
        seqRun entry (fun x => seqRun (next x) f) := by
      funext s
      simp only [seqRun]
      cases entry s with
      | mk t h a =>
        cases a with
        | error => rfl
        | ok v =>
          cases result : next v h with
          | mk u j b => cases b <;> simp [result, List.append_assoc]
    simp only [returns, assoc, ih]

theorem boundary_order (body : Action σ E V) (bs : List (Boundary σ E V))
    (pending : List (Action σ E V)) (v : V) :
    descend body bs pending v = returns pending (wrapped body bs v) := by
  induction bs generalizing pending v with
  | nil => rfl
  | cons b bs ih =>
    simp only [descend, ih, wrapped, returns, returns_after]

theorem forwarded_call (hosts : List H) (guest : H) (fn : Closure H V (Run σ E V))
    (bs : List (Boundary σ E V)) (v : V) :
    descend (invoke guest (forward hosts fn)) bs [] v = wrapped (fn.body fn.saved) bs v := by
  rw [boundary_order, show invoke guest (forward hosts fn) = fn.body fn.saved from
    funext (retained hosts guest fn)]
  rfl

/- Grouping the reads for one instance into a single frame may reorder
   independent checks. A read has to agree even when it came from an
   earlier visit to the same instance in a noncontiguous chain. -/
def collectReads (owner : Nat) : List (Nat × Frame) → Frame
  | [] => []
  | (key, frame) :: rest =>
    if owner = key then frame ++ collectReads owner rest else collectReads owner rest

theorem grouped_reads (h : Heap) (owner : Nat) (layers : List (Nat × Frame)) (outer : Stack) :
    agrees h (collectReads owner layers :: outer) = true ↔
      agrees h outer = true ∧
      ∀ key frame, (key, frame) ∈ layers → owner = key → agrees h [frame] = true := by
  induction layers with
  | nil => simp [collectReads, agrees]
  | cons layer rest ih =>
    obtain ⟨key, frame⟩ := layer
    by_cases eq : owner = key
    · subst key
      simp [agrees, collectReads] at ih ⊢
      grind
    · simp [collectReads, eq, ih]
      grind

end Kio.Backend

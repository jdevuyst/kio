import KioPrime.Primitives
import KioPrime.RecursiveCandidates
import KioPrime.Nominal

namespace Kio.Prime.Normalization
open Expr Candidate

/-- Each hidden binder adds a type stage to the handler. The same result
    candidate is used for every possible choice of witness. -/
def handler : Nat → (List Family → Candidate) → Candidate → Candidate
  | 0, p, r => arrow (p []) r
  | n+1, p, r => forallC fun x => handler n (fun xs => p (x :: xs)) r

def hidden (n : Nat) (p : List Family → Candidate) :=
  forallC fun r : Candidate => arrow (handler n p r) r

theorem handler_contra {p q : List Family → Candidate}
    (h : ∀ xs, Incl (p xs) (q xs)) (n : Nat) (r : Candidate) :
    Incl (handler n q r) (handler n p r) := by
  induction n generalizing p q with
  | zero => exact arrow_mono (h []) (fun _ => id)
  | succ _ ih =>
    exact arrow_mono (fun _ => id) (meet_mono fun x => ih (fun xs => h (x :: xs)))

theorem hidden_mono {p q : List Family → Candidate} (h : ∀ xs, Incl (p xs) (q xs)) :
    Incl (hidden n p) (hidden n q) :=
  arrow_mono (fun _ => id)
    (meet_mono fun r => arrow_mono (handler_contra h n r) (fun _ => id))

def stages : Nat → Expr → Expr
  | 0, f => f
  | n+1, f => stages n (force f)

theorem stages_sub (n : Nat) (f : Expr) (σ : Nat → Expr) :
    (stages n f).sub σ = stages n (f.sub σ) := by
  induction n generalizing f with
  | zero => rfl
  | succ _ ih => exact ih _

def delays : Nat → Expr → Expr
  | 0, e => e
  | n+1, e => delay (delays n e)

private theorem stages_lift (n : Nat) (h : Contracts f g) :
    Contracts (stages n f) (stages n g) := by
  induction n generalizing f g with
  | zero => exact h
  | succ _ ih => exact ih h.apply

theorem discharge (n : Nat) (b v : Expr) :
    Contracts (app (stages n (delays n (lam b))) v) (b.openAt v) := by
  induction n with
  | zero => exact Contracts.first .beta
  | succ n ih =>
    exact (stages_lift n (Primitive.discard _ _)).apply.follow ih

theorem handle {p : List Family → Candidate} (ws : List Family)
    (hf : (handler ws.length p r).mem f) :
    (arrow (p ws) r).mem (stages ws.length f) := by
  induction ws generalizing p f with
  | nil => exact hf
  | cons w _ ih =>
    exact ih (p := fun xs => p (w :: xs)) (Candidate.force hf w)

def wrap (n : Nat) (v : Expr) :=
  delay (lam (app (stages n (var 0)) (v.rename Nat.succ)))

theorem wrap_mem {p : List Family → Candidate} (ws : List Family) (hv : (p ws).mem v) :
    (hidden ws.length p).mem (wrap ws.length v) := by
  apply introDelay top
  intro r
  apply introArrow
  intro f hf
  simpa [openAt, sub, stages_sub, sub_rename, cons] using (handle ws hf).2 _ hv

theorem erase_stages (us : List Ty) (f : Term) :
    erase (Nominal.applyTypes f us) = stages us.length (erase f) := by
  induction us generalizing f with
  | nil => rfl
  | cons u us ih => exact ih (.tapp f u)

/-- The continuation encoding on the proof side is exactly
    the image of the typed projector contractum, including all witnesses. -/
theorem erase_expose (p : Nominal.Payload) (us : List Ty) (v : Term) :
    erase (Nominal.expose p us v) = wrap us.length (erase v) := by
  have shift (e : Expr) : e.sub (fun i => var (i+1)) = e.rename Nat.succ := by
    rw [← sub_id e, rename_sub, sub_id]
    rfl
  simp only [Nominal.expose, erase, erase_stages, List.length_map, erase_sub,
    erase_lift, shift, wrap]

end Kio.Prime.Normalization

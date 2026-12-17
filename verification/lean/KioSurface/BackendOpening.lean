import KioPrime.Opening
import KioSurface.BackendClosures

namespace Kio.Backend.Opening

open Kio.Prime Machine Closures

theorem before (steps : Execution.Steps Host.Local s t) (run : Runs (lower t) z) :
    Runs (lower s) z := by
  induction steps with
  | done => exact run
  | next step _ ih =>
    cases step with
    | step ctx red => exact .step (move ctx red) (ih run)

theorem after (steps : Execution.Steps Host.Local s t) (run : Runs (lower s) z) :
    Runs (lower t) z := by
  induction steps with
  | done => exact run
  | next step _ ih =>
    cases step with
    | step ctx red =>
      have eq := move ctx red
      apply ih
      cases run <;> simp_all

/-- A specialized projection can remove the two administrative binders.
    Keep the type stages of the continuation itself, even under erasure. -/
def stages : Nat → Code → Code
  | 0, f => f
  | n+1, f => stages n (.force f)

def direct (n : Nat) (h x : Code) := Code.app (stages n h) x

theorem applied (us : List Ty) (h : Term) :
    lower (Nominal.applyTypes h us) = stages us.length (lower h) := by
  induction us generalizing h with
  | nil => rfl
  | cons t _ ih => exact ih (.tapp h t)

theorem fused (p : Nominal.Payload) (a : Ty) (us : List Ty) (v : Term) (ready : Host.Value h) :
    Runs (lower (Nominal.invoke p us v a h)) z ↔
      Runs (direct us.length (lower h) (lower v)) z := by
  have seq := Nominal.opensExactly (c := id) (p := p) (a := a) (v := v) (us := us) .hole ready
  have same : direct us.length (lower h) (lower v) = lower (Nominal.delivered us v h) := by
    rw [direct, Nominal.delivered, lower, applied]
  rw [same]
  exact ⟨after seq, before seq⟩

theorem stage (us : List Ty) (handler : Host.Reference h) :
    Host.Reference (Nominal.applyTypes h us) := by
  induction us generalizing h with
  | nil => exact handler
  | cons _ _ ih => exact ih (.specialize handler)

theorem count (us : List Ty) (base : lower h = ref i n) :
    lower (Nominal.applyTypes h us) = ref i (n + us.length) := by
  induction us generalizing h n with
  | nil => exact base
  | cons u us ih =>
    have one : lower (.tapp h u) = ref i (n+1) := by rw [lower, base, ref]
    simpa only [Nominal.applyTypes, List.foldl_cons, List.length_cons, Nat.add_assoc,
      Nat.add_comm 1] using ih one

/-- Once the witness list and payload are supplied, the only observable
    request before resumption targets the handler at its final type stage. -/
theorem opened (ctx : Host.Context c) (handler : Host.Reference h)
    (base : lower h = ref i n) (payload : Host.Value v) (p : Nominal.Payload)
    (us : List Ty) (a : Ty) :
    ∃ k, Runs (lower (c (Nominal.invoke p us v a h)))
      (.ask (ref i (n + us.length)) (lower v) k) ∧ ∀ r, k (lower r) = lower (c r) := by
  obtain ⟨k,step,plug⟩ := request ctx (stage us handler) payload
  rw [count us base] at step
  exact ⟨k, before (Nominal.opensExactly ctx (.supplied handler)) (.ask step), plug⟩

/-- A closure machine may represent the same payload by a saved value.
    Recover the slot and the stage count separately from the argument. -/
theorem identify (eq : ref i n = ref j m) : i = j ∧ n = m := by
  induction n generalizing m with
  | zero => cases m <;> simp_all [ref]
  | succ n ih =>
    cases m with
    | zero => cases eq
    | succ m => simpa using ih (m := m) (Code.force.inj eq)

theorem captured (ctx : Host.Context c) (handler : Host.Reference h)
    (base : lower h = ref i n) (payload : Host.Value v)
    (loaded : readback w = lower (c (Nominal.invoke p us v a h))) :
    ∃ x restart, Deliver w (.request i (n + us.length) x restart) ∧
      quoteV x = lower v ∧
      ∀ reply r, quoteV reply = lower r → readback (restart reply) = lower (c r) := by
  obtain ⟨k,run,plug⟩ := opened ctx handler base payload p us a
  rw [← loaded] at run
  obtain ⟨action,delivered,reflects⟩ := simulate run
  cases action with
  | request j m x restart =>
    generalize refEq : ref i (n + us.length) = target at reflects
    generalize argEq : lower v = arg at reflects
    cases reflects with
    | ask back =>
      obtain ⟨rfl,rfl⟩ := identify refEq
      exact ⟨x, restart, delivered, rfl, fun reply r ok => by rw [back, ok, plug]⟩
  | _ => cases reflects

theorem prepared (ctx : Host.Context c) (handler : Host.Reference h)
    (base : lower h = ref i n) (payload : Host.Value v)
    (source : t.substituteValues imports = c (Nominal.invoke p us v a h))
    (env : Nat → Value) (loaded : ∀ j, quoteV (env j) = lower (imports j)) :
    ∃ x restart, Deliver (prepare env (lower t)) (.request i (n + us.length) x restart) ∧
      quoteV x = lower v ∧
      ∀ reply r, quoteV reply = lower r → readback (restart reply) = lower (c r) := by
  apply captured ctx handler base payload (a := a) (p := p)
  rw [lexical, ← source, substitution]
  simp only [loaded]

end Kio.Backend.Opening

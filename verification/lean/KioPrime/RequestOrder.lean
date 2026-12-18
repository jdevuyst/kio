import KioPrime.Resumption

namespace Kio.Prime.Host

-- Identify one strict evaluation position independently of the history.
-- For a request we need the continuation too, since the same external
-- function may occur in more than one place.
private inductive Next where
  | value
  | blocked
  | step (result : Term)
  | ask (f x : Term) (resume : Term → Term)

private def focus (wrap : Term → Term) (inner rest : Next) : Next :=
  match inner with
  | .value => rest
  | .blocked => .blocked
  | .step u => .step (wrap u)
  | .ask f x c => .ask f x (fun r => wrap (c r))

private def supplied : Term → Bool
  | .var _ => true
  | .tapp f _ => supplied f
  | _ => false

private def applyValue (f x : Term) : Next :=
  match f with
  | .lam _ body => .step (body.substituteValue x)
  | _ => if supplied f then .ask f x (fun r => r) else .blocked

private def applyType (f : Term) (a : Ty) : Next :=
  match f with
  | .tlam _ body => .step (body.substituteType 0 a)
  | _ => if supplied f then .value else .blocked

private def inspect : Term → Next
  | .var _ | .unit | .lam .. | .tlam .. => .value
  | .pair l r =>
    focus (fun t => .pair t r) (inspect l) (focus (.pair l) (inspect r) .value)
  | .app f x =>
    focus (fun t => .app t x) (inspect f) (focus (.app f) (inspect x)
      (applyValue f x))
  | .tapp f a =>
    focus (fun t => .tapp t a) (inspect f)
      (applyType f a)
  | .letE e b => focus (fun t => .letE t b) (inspect e) (.step (b.substituteValue e))

private theorem reference (h : Reference f) :
    supplied f = true ∧ inspect f = .value := by
  induction h with
  | item => exact ⟨rfl, rfl⟩
  | specialize ref ih =>
    refine ⟨ih.1, ?_⟩
    rw [inspect, ih.2, focus]
    cases ref <;> simp only [applyType, ih.1, ↓reduceIte]

private theorem finished (h : Value v) : inspect v = .value := by
  induction h with
  | supplied ref => exact (reference ref).2
  | pair _ _ left right => rw [inspect, left, focus, right, focus]
  | _ => rfl

private theorem localStep (h : Local e u) : inspect e = .step u := by
  cases h with
  | step hc red =>
    induction hc with
    | hole =>
      cases red with
      | beta val | bind val => simp only [inspect, finished val, focus] <;> rfl
      | typeBeta => rfl
    | pairRight val _ ih | argument val _ ih => rw [inspect, finished val, focus, ih, focus]
    | _ => rename_i ih; rw [inspect, ih, focus]

private theorem request (hc : Context c) (ref : Reference f) (arg : Value x) :
    inspect (c (.app f x)) = .ask f x c := by
  induction hc with
  | hole =>
    obtain ⟨sup, val⟩ := reference ref
    rw [inspect, val, focus, finished arg, focus]
    cases ref <;> simp only [applyValue, sup, ↓reduceIte]
  | pairRight val _ ih | argument val _ ih => rw [inspect, finished val, focus, ih, focus]
  | _ => rename_i ih; rw [inspect, ih, focus]

private theorem expose (h : History e rs calls v) :
    match inspect e with
    | .value => calls = [] ∧ v = some e
    | .blocked => False
    | .step u => History u rs calls v
    | .ask f x c =>
      match rs with
      | [] => calls = [(f,x)] ∧ v = none
      | r :: tail => ∃ rest, calls = (f,x) :: rest ∧ History (c r) tail rest v := by
  cases h with
  | done h => rw [finished h]; exact ⟨rfl, rfl⟩
  | wait hc ref arg => rw [request hc ref arg]; exact ⟨rfl, rfl⟩
  | localStep step rest => rw [localStep step]; exact rest
  | answer hc ref arg _ rest => rw [request hc ref arg]; exact ⟨_, rfl, rest⟩

/-- Fix the replies, including where the host stops answering. There is
    only one possible call sequence and one return or suspension. -/
theorem History.determined (first : History e rs calls v) (other : History e rs calls' v') :
    calls = calls' ∧ v = v' := by
  induction first generalizing calls' v' with
  | done h =>
    have same := expose other
    rw [finished h] at same
    exact ⟨same.1.symm, same.2.symm⟩
  | wait hc ref arg =>
    have same := expose other
    rw [request hc ref arg] at same
    exact ⟨same.1.symm, same.2.symm⟩
  | localStep step _ ih =>
    have same := expose other
    rw [Host.localStep step] at same
    exact ih same
  | answer hc ref arg _ _ ih =>
    have same := expose other
    rw [request hc ref arg] at same
    obtain ⟨_, rfl, rest⟩ := same
    obtain ⟨rfl, rfl⟩ := ih rest
    exact ⟨rfl, rfl⟩

/-- The request for reply j cannot depend on that reply or a later one. -/
theorem History.prefix (first : History e rs calls v) (other : History e rs' calls' v')
    (a : j < calls.length) (b : j < calls'.length) (same : rs.take j = rs'.take j) :
    calls.take (j+1) = calls'.take (j+1) := by
  have left := first.withhold a
  rw [same] at left
  exact (left.determined (other.withhold b)).1

/-- Recover a typed execution from a raw history by checking only
    answered requests. A pending call has no reply to check. -/
theorem History.checked (h : History e rs calls v) (typed : HasType k [] ctx e t)
    (ok : Responses k ctx (calls.take rs.length) rs) :
    ∃ u, Execution.Steps (Exchange k ctx) e u ∧
      Endpoint k ctx t u ∧ History u [] (calls.drop rs.length) v := by
  induction h with
  | done val => exact ⟨_, .done, .done val typed, .done val⟩
  | wait hc ref arg =>
    obtain ⟨_, target, plug⟩ := hc.extract typed
    cases target with
    | app fn input =>
      exact ⟨_, .done, .wait hc ref arg fn input (fun r _ => plug r), .wait hc ref arg⟩
  | localStep step _ ih =>
    have first := Exchange.internal (k := k) (imports := ctx) step
    obtain ⟨u, steps, stop, last⟩ := ih (maintained (.next first .done) typed) ok
    exact ⟨u, .next first steps, stop, last⟩
  | @answer c f x r rs calls v hc ref arg val _ ih =>
    obtain ⟨types, req, resp⟩ := ok
    cases types with
    | nil => simp at resp
    | cons b bs =>
      simp only [List.length_cons, List.take_succ_cons, List.map_cons, List.cons.injEq] at req resp
      have app := infer_sound _ req.1
      cases app with
      | app fn input =>
        have first := Exchange.answer hc ref arg fn val (infer_sound _ resp.1)
        obtain ⟨u, steps, stop, last⟩ := ih (maintained (.next first .done) typed)
          ⟨bs, req.2, resp.2⟩
        exact ⟨u, .next first steps, stop, last⟩

end Kio.Prime.Host

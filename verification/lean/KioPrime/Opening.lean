import KioPrime.Resumption

namespace Kio.Prime.Nominal

open Host

/-- The continuation slot can carry any term. Payload references never
    select it, even underneath interleaved value and type binders. -/
private theorem restore (v : Term) (i : Nat) (a : Ty) (s r : Nat → Term)
    (h : ∀ n, ∃ j, s n = .var j ∧ r j = .var n) :
    ((((v.liftType i).substituteValues s).substituteType i a).substituteValues r) = v := by
  induction v generalizing i a s r with
  | var n =>
    obtain ⟨j, left, right⟩ := h n
    simp only [Term.liftType, Term.substituteValues, Term.substituteType, left, right]
  | unit => rfl
  | pair _ _ il ir | app _ _ il ir =>
    simp only [Term.liftType, Term.substituteValues, Term.substituteType, il i a s r h, ir i a s r h]
  | tapp _ _ ih =>
    simp only [Term.liftType, Term.substituteValues, Term.substituteType, subst_lift, ih i a s r h]
  | tlam _ _ ih =>
    simp only [Term.liftType, Term.substituteValues, Term.substituteType]
    congr 1
    apply ih
    intro n
    obtain ⟨j, left, right⟩ := h n
    exact ⟨j, by rw [left]; rfl, by rw [right]; rfl⟩
  | lam _ _ ih | letE _ _ _ ih =>
    simp only [Term.liftType, Term.substituteValues, Term.substituteType, subst_lift]
    congr 1
    all_goals try (rename_i rhs; exact rhs i a s r h)
    apply ih
    intro n
    cases n with
    | zero => exact ⟨0, rfl, rfl⟩
    | succ n =>
      obtain ⟨j, left, right⟩ := h n
      refine ⟨j+1, ?_, ?_⟩
      · change (s n).renameValue Nat.succ = _
        rw [left]
        rfl
      · change (r j).renameValue Nat.succ = _
        rw [right]
        rfl

private theorem openSpine (f h : Term) (a : Ty) (us : List Ty) :
    ((applyTypes f (us.map (liftAt 0))).substituteType 0 a).substituteValue h =
      applyTypes ((f.substituteType 0 a).substituteValue h) us := by
  induction us generalizing f with
  | nil => rfl
  | cons u us ih =>
    rw [List.map_cons]
    change ((applyTypes (.tapp f (liftAt 0 u)) _).substituteType 0 a).substituteValue h =
      applyTypes (.tapp _ u) us
    rw [ih]
    simp only [Term.substituteType, Term.substituteValue, Term.substituteValues, subst_lift]

def invoke (p : Payload) (us : List Ty) (v : Term) (a : Ty) (h : Term) :=
  Term.app (.tapp (expose p us v) a) h

def delivered (us : List Ty) (v h : Term) := Term.app (applyTypes h us) v

/-- The evaluator sees the last applied type first. Only the final
    hidden arguments belong to the continuation. -/
def recover (spine : List Ty) (arity : Nat) :=
  (spine.reverse.take arity).reverse

theorem witnesses (publicArgs hidden : List Ty) :
    recover (publicArgs ++ hidden) hidden.length = hidden := by
  simp [recover]

/-- Take the public prefix of a checked, explicit constructor call.
    The declaration determines the exact suffix needed by projection. -/
theorem constructorSuffix {spine : List Ty}
    (mk : HasType atoms ks ctx (applyTypes f (spine.take n)) ((Payload.bind k t).scheme result))
    (checked : infer atoms ks ctx (.app (applyTypes f spine) v) = some result) :
    spine.length = n + (Payload.bind k t).count ∧
    recover spine (Payload.bind k t).count = spine.drop n ∧
    ∃ p, Opens atoms ks (.bind k t) (spine.drop n) p ∧ infer atoms ks ctx v = some p := by
  have all : applyTypes (applyTypes f (spine.take n)) (spine.drop n) = applyTypes f spine := by
    rw [applyTypes, applyTypes, ← List.foldl_append, List.take_append_drop]
    rfl
  rw [← all] at checked
  obtain ⟨p,used,val⟩ := (construction mk).mp checked
  have len := used.length
  have full := witnesses (spine.take n) (spine.drop n)
  rw [List.take_append_drop, len] at full
  rw [List.length_drop, Payload.count] at len
  exact ⟨by rw [Payload.count]; omega, full, p, used, val⟩

/-- Follow stored type applications from the outside. The head carries
    the resolved member and the outermost argument was supplied last. -/
def peel : Term → Term × List Ty
  | .tapp f u => let (head, args) := peel f; (head, u :: args)
  | e => (e, [])

theorem peelApplied (f : Term) (us : List Ty) :
    peel (applyTypes f us) = ((peel f).1, us.reverse ++ (peel f).2) := by
  induction us generalizing f with
  | nil => simp [applyTypes]
  | cons u us ih =>
    change peel (applyTypes (.tapp f u) us) = _
    rw [ih]
    simp [peel, List.reverse_cons, List.append_assoc]

theorem reassemble (g : Term) :
    applyTypes (peel g).1 (peel g).2.reverse = g := by
  induction g with
  | tapp f u ih =>
    simp only [peel, List.reverse_cons, applyTypes, List.foldl_append, List.foldl_cons,
      List.foldl_nil]
    exact congrArg (Term.tapp · u) ih
  | _ => rfl

/-- Only a completely instantiated member can be called. At that
    point the stored applications contain every requested witness. -/
def collect (g : Term) (arity hidden : Nat) : Option (List Ty) :=
  let args := (peel g).2
  if args.length = arity then some (args.take hidden).reverse else none

/-- A partial call can be saved and resumed, but cannot yet produce a
    packet. The test includes any arguments stored before the last call. -/
theorem collectAt (f : Term) (us : List Ty) (arity hidden : Nat) :
    collect (applyTypes f us) arity hidden = none ↔
      (peel f).2.length + us.length ≠ arity := by
  simp only [collect, peelApplied, List.length_append, List.length_reverse]
  rw [Nat.add_comm]
  split <;> simp_all

theorem collected {g : Term}
    (mk : HasType atoms ks ctx (applyTypes (peel g).1 ((peel g).2.reverse.take n))
      ((Payload.bind k t).scheme result))
    (checked : infer atoms ks ctx (.app g v) = some result) :
    ∃ us p, collect g (n + (Payload.bind k t).count) (Payload.bind k t).count = some us ∧
      us = (peel g).2.reverse.drop n ∧ Opens atoms ks (.bind k t) us p ∧
      infer atoms ks ctx v = some p := by
  have call : infer atoms ks ctx (.app (applyTypes (peel g).1 (peel g).2.reverse) v) =
      some result := by rw [reassemble]; exact checked
  obtain ⟨len, recovered, p, used, val⟩ := constructorSuffix mk call
  refine ⟨_, p, ?_, rfl, used, val⟩
  rw [List.length_reverse] at len
  rw [collect, ite_eq_left len]
  simp only [recover, List.reverse_reverse] at recovered
  exact congrArg some recovered

theorem focus (hc : Context c) (inner : Context d) : Context (fun x => c (d x)) := by
  induction hc with
  | hole => exact inner
  | pairLeft _ ih => exact .pairLeft ih
  | pairRight left _ ih => exact .pairRight left ih
  | callee _ ih => exact .callee ih
  | argument fn _ ih => exact .argument fn ih
  | specialize _ ih => exact .specialize ih
  | rhs _ ih => exact .rhs ih

theorem opensExactly (hc : Context c) (ready : Value h) :
    Execution.Steps Local (c (invoke p us v a h)) (c (delivered us v h)) := by
  unfold invoke expose
  refine .next (.step (c := fun t => c (.app t h)) (focus hc (.callee .hole)) .typeBeta) ?_
  simp only [Term.substituteType]
  refine .next (.step hc (.beta ready)) ?_
  have payload : Term.substituteValue
      (((v.liftType 0).substituteValues (fun i => .var (i+1))).substituteType 0 a) h = v :=
    restore v 0 a _ _ (fun n => ⟨n+1,rfl,rfl⟩)
  have atHead := openSpine (.var 0) h a us
  unfold Term.substituteValue at *
  simp only [Term.substituteValues, payload, atHead]
  exact .done

def pending (f x : Term) (a : Ty) (h : Term) :=
  Term.app (.tapp (.app f x) a) h

theorem receive (hc : Context c) (ready : Value h) (ref : Reference f) (arg : Value x)
    (typed : HasType k [] imports (c (pending f x a h)) result)
    (fn : HasType k [] imports f (.binary .arrow domain (answer p)))
    (witnesses : Opens k [] p us typ)
    (payload : HasType k [] imports v typ)
    (context : WellKindedContext k [] imports) :
    Execution.Steps (Exchange k imports) (c (pending f x a h)) (c (delivered us v h)) ∧
    HasType k [] imports (c (delivered us v h)) result ∧
    ∃ g, Execution.Steps Local (c (delivered us v h)) g ∧ Endpoint k imports result g := by
  have replyContext : Context (fun t => c (.app (.tapp t a) h)) :=
    focus hc (.callee (.specialize .hole))
  have valid := fn.result_kind context
  have steps : Execution.Steps (Exchange k imports) (c (pending f x a h)) (c (delivered us v h)) := by
    cases valid with
    | binary _ answerKind shape =>
      cases shape
      refine .next (hiddenReply (c := fun t => c (.app (.tapp t a) h))
        replyContext ref arg fn witnesses answerKind payload) ?_
      exact asExchanges (opensExactly hc ready)
  have after := maintained steps typed
  exact ⟨steps, after, segment after⟩
where
  asExchanges {e z : Term} (xs : Execution.Steps Local e z) :
      Execution.Steps (Exchange k imports) e z := by
    induction xs with
    | done => exact .done
    | next step _ ih => exact .next (.internal step) ih

end Kio.Prime.Nominal

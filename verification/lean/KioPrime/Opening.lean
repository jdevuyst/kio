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

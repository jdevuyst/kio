import KioPrime.Growth
import KioPrime.Nominal

namespace Kio.Prime.Host

open Normalization Normalization.Declarations Normalization.Modules

/-- Link with the original typed definitions. Entering a new definition
    shifts the old slots, without evaluating the new body at link time. -/
def install (env : Nat → Term) (d : Entry) : Nat → Term
  | 0 => d.body.substituteValues env
  | i+1 => env i

def realize (ds : List Entry) := ds.foldl install Term.var

def Provides (k : AtomKinds) (external current : List Ty) (env : Nat → Term) :=
  ∀ i t, current[i]? = some t → HasType k [] external (env i) t

theorem installAll (ok : accepts k ts ds = true) (p : Provides k external ts env) :
    Provides k external (extend ts ds) (ds.foldl install env) := by
  induction ds generalizing env ts with
  | nil => exact p
  | cons d ds ih =>
    simp only [accepts, Bool.and_eq_true, decide_eq_true_eq] at ok
    apply ih ok.2
    intro i t atSlot
    cases i with
    | zero =>
      simp at atSlot
      subst t
      exact (infer_sound _ ok.1.2).substituteValues env p
    | succ i => exact p i t (by simpa using atSlot)

def linked (ys : Layout) (us : List UnitPlan) (needs : Layout) (e : Term) :=
  (e.renameValue (locate needs (available ys us))).substituteValues (realize (assemble ys us))

theorem loaded (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (checked : infer k [] (types needs) e = some t) :
    HasType k [] (types ys) (linked ys us needs e) t := by
  have ⟨ok, shape⟩ := assembled plan
  have bindings := installAll ok (env := Term.var) (external := types ys)
    (fun _ _ h => HasType.var h)
  rw [shape] at bindings
  exact ((infer_sound _ checked).renameValue _ (covered scope)).substituteValues _ bindings

inductive Local : Term → Term → Prop where
  | step : Context c → Redex a b → Local (c a) (c b)

theorem under (hc : Context c) (red : Redex a b) : CompatibleStep (c a) (c b) := by
  induction hc with
  | hole => exact red.compatible
  | pairLeft _ ih => exact .pairLeft ih
  | pairRight _ _ ih => exact .pairRight ih
  | callee _ ih => exact .appCallee ih
  | argument _ _ ih => exact .appArgument ih
  | specialize _ ih => exact .tappCallee ih
  | rhs _ ih => exact .letRhs ih

/-- The host may choose any well-typed reply for the actual invocation.
    The result slot is obtained from the function, never from the reply. -/
inductive Exchange (k : AtomKinds) (imports : List Ty) : Term → Term → Prop where
  | internal : Local a b → Exchange k imports a b
  | answer : Context c → Reference f → Value x →
      HasType k [] imports f (.binary .arrow a b) →
      Value r → HasType k [] imports r b → Exchange k imports (c (.app f x)) (c r)

variable {imports : List Ty}

theorem maintained (steps : Execution.Steps (Exchange k imports) e f)
    (typed : HasType k [] imports e t) : HasType k [] imports f t := by
  induction steps with
  | done => exact typed
  | next step _ ih =>
    apply ih
    cases step with
    | internal h => cases h with | step hc red => exact (under hc red).preserves typed
    | answer hc _ _ fn _ value => exact resume hc typed fn value

inductive Endpoint (k : AtomKinds) (ctx : List Ty) (t : Ty) : Term → Prop where
  | done : Value v → HasType k [] ctx v t → Endpoint k ctx t v
  | wait : Context c → Reference f → Value x →
      HasType k [] ctx f (.binary .arrow a b) → HasType k [] ctx x a →
      (∀ r, Value r → HasType k [] ctx r b → HasType k [] ctx (c r) t) →
      Endpoint k ctx t (c (.app f x))

theorem segment (typed : HasType k [] imports e t) :
    ∃ f, Execution.Steps Local e f ∧ Endpoint k imports t f := by
  induction strongNormalization typed with
  | intro e _ ih =>
    rcases safety typed with value | ⟨c,q,hc,rfl,⟨r,red,after⟩ | ⟨call, b, site, plug⟩⟩
    · exact ⟨_, .done, .done value typed⟩
    · obtain ⟨f, steps, stop⟩ := ih _ (under hc red) after
      exact ⟨_, .next (.step hc red) steps, stop⟩
    · cases call with
      | invoke ref arg =>
        cases site with
        | app fn operand =>
          exact ⟨_, .done, .wait hc ref arg fn operand (fun _ _ => plug _)⟩

theorem client (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (checked : infer k [] (types needs) e = some t)
    (steps : Execution.Steps (Exchange k (types ys)) (linked ys us needs e) f) :
    HasType k [] (types ys) f t ∧
    Acc (fun u v => CompatibleStep v u) f ∧
    ∃ g, Execution.Steps Local f g ∧ Endpoint k (types ys) t g := by
  have typed := maintained steps (loaded plan scope checked)
  exact ⟨typed, strongNormalization typed, segment typed⟩

theorem hiddenReply (hc : Context c) (ref : Reference f) (arg : Value x)
    (fn : HasType k [] imports f (.binary .arrow a (Nominal.answer p)))
    (witnesses : Nominal.Opens k [] p us typ)
    (valid : HasKind k [] (Nominal.answer p) .star)
    (payload : HasType k [] imports v typ) :
    Exchange k imports (c (.app f x)) (c (Nominal.expose p us v)) :=
  .answer hc ref arg fn .tlam (Nominal.exposeTyped witnesses valid payload)

end Kio.Prime.Host

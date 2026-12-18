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

theorem installAll {external : List Ty} (ok : accepts k ts ds = true)
    (p : Provides k external ts env) :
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

private theorem installation (ds : List Entry) (env : Nat → Term) (ops : Nat → Expr) :
    (fun i => (erase (ds.foldl install env i)).sub ops) =
      link (fun i => (erase (env i)).sub ops) ds := by
  induction ds generalizing env with
  | nil => rfl
  | cons d ds ih =>
    rw [List.foldl_cons, ih]
    have head : (fun i => (erase (install env d i)).sub ops) =
        Expr.cons ((erase d.body).sub (fun i => (erase (env i)).sub ops))
          (fun i => (erase (env i)).sub ops) := by
      funext i
      cases i with
      | zero => simp only [install, erase_sub, Expr.sub_comp]; rfl
      | succ i => rfl
    rw [head]
    rfl

/-- Linking typed definitions before erasure selects the same body as
    linking their erasures, for any assignment to the external slots. -/
theorem eraseLinked (ys : Layout) (us : List UnitPlan) (needs : Layout) (e : Term)
    (ops : Nat → Expr) :
    (erase (linked ys us needs e)).sub ops =
      (erase (e.renameValue (locate needs (available ys us)))).sub
        (link ops (assemble ys us)) := by
  rw [linked, erase_sub, Expr.sub_comp, realize, installation]
  rfl

theorem freshClient (p : Port) (value : Expr) (ops : Nat → Expr)
    (freshKey : p.1 ∉ ys.map Prod.fst) (ok : Admitted k ys us)
    (scope : needs ⊆ available ys us) (typed : infer k [] (types needs) e = some t) :
    (erase (linked ys us needs e)).sub ops =
      (erase (linked (p :: ys) us needs e)).sub (Expr.cons value ops) := by
  rw [eraseLinked, eraseLinked]
  exact (extension ys ops p value freshKey ok scope typed).2

theorem loaded (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (checked : infer k [] (types needs) e = some t) :
    HasType k [] (types ys) (linked ys us needs e) t := by
  have ⟨ok, shape⟩ := assembled plan
  have bindings := installAll ok (env := Term.var) (external := types ys)
    (fun _ _ h => HasType.var h)
  rw [shape] at bindings
  exact ((infer_sound _ checked).renameValue _ (covered scope)).substituteValues _ bindings

/-- After linking, every executable reference outside a term binder
    selects an external slot. Type binders introduce no term slots. -/
def localOnly : Nat → Term → Bool
  | n, .var i => i < n
  | _, .unit => true
  | n, .pair x y | n, .app x y => localOnly n x && localOnly n y
  | n, .lam _ body => localOnly (n+1) body
  | n, .letE x body => localOnly n x && localOnly (n+1) body
  | n, .tlam _ body | n, .tapp body _ => localOnly n body

theorem trim (h : HasType k ks ctx e t) (only : localOnly n e = true) :
    HasType k ks (ctx.take n) e t := by
  induction h generalizing n with
  | var lookup =>
    simp only [localOnly, decide_eq_true_eq] at only
    exact .var (by rw [List.getElem?_take_of_lt only]; exact lookup)
  | unit => exact .unit
  | pair _ _ l r =>
    simp only [localOnly, Bool.and_eq_true] at only
    exact .pair (l only.1) (r only.2)
  | lam kind _ body => exact .lam kind (body (n := n+1) only)
  | tlam _ body =>
    apply HasType.tlam
    rw [List.map_take]
    exact body only
  | app _ _ f x =>
    simp only [localOnly, Bool.and_eq_true] at only
    exact .app (f only.1) (x only.2)
  | letE _ _ rhs body =>
    simp only [localOnly, Bool.and_eq_true] at only
    exact .letE (rhs only.1) (body (n := n+1) only.2)
  | tapp _ kind replaced f => exact .tapp (f only) kind replaced

/-- An instance may import host functions even though the requested
    expression and its reachable definitions use none of them. -/
theorem localResult (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (checked : infer k [] (types needs) e = some t)
    (only : localOnly 0 (linked ys us needs e) = true) :
    ∃ v, Execution.Steps Execution.CBV (linked ys us needs e) v ∧
      PureValue v ∧ HasType k [] [] v t := by
  have closed : HasType k [] [] (linked ys us needs e) t := by
    simpa using trim (loaded plan scope checked) only
  exact Execution.returnsValue (strongNormalization closed) closed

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

/-- Label each source call with the original callee and argument. A local
    step consumes neither an answer nor a place in the log. -/
inductive History : Term → List Term → List (Term × Term) → Option Term → Prop where
  | done : Value v → History v [] [] (some v)
  | wait : Context c → Reference f → Value x →
      History (c (.app f x)) [] [(f, x)] none
  | localStep : Local e u → History u answers calls v → History e answers calls v
  | answer : Context c → Reference f → Value x → Value r →
      History (c r) answers calls v →
      History (c (.app f x)) (r :: answers) ((f, x) :: calls) v

/-- If the next reply is withheld, the corresponding request is the
    last observation, even if more calls would follow after resumption. -/
theorem History.withhold (h : History e answers calls v) (before : j < calls.length) :
    History e (answers.take j) (calls.take (j+1)) none := by
  induction h generalizing j with
  | done => simp at before
  | wait hc hf hx =>
    cases j with
    | zero => exact .wait hc hf hx
    | succ j => simp at before
  | localStep move _ ih => exact .localStep move (ih before)
  | answer hc hf hx hr _ ih =>
    cases j with
    | zero => exact .wait hc hf hx
    | succ j => exact .answer hc hf hx hr (ih (Nat.lt_of_succ_lt_succ before))

/-- The two computations must both succeed at every position. Agreement
    of two failed inferences would not establish a reply type. -/
def Responses (k : AtomKinds) (ctx : List Ty) (calls : List (Term × Term))
    (answers : List Term) :=
  ∃ ts : List Ty,
    calls.map (fun (f, x) => infer k [] ctx (.app f x)) = ts.map some ∧
    answers.map (infer k [] ctx) = ts.map some

theorem Responses.pair {i : Nat} (checked : Responses k ctx calls answers)
    (present : answers[i]? = some r) :
    ∃ f x b, calls[i]? = some (f, x) ∧
      HasType k [] ctx (.app f x) b ∧ HasType k [] ctx r b := by
  obtain ⟨ts, req, resp⟩ := checked
  have p := congrArg (fun a => a[i]?) req
  have q := congrArg (fun a => a[i]?) resp
  simp only [List.getElem?_map, present, Option.map_some] at p q
  cases ht : ts[i]? with
  | none => simp [ht] at q
  | some b =>
    cases hc : calls[i]? with
    | none => simp [hc, ht] at p
    | some call =>
      obtain ⟨f, x⟩ := call
      simp [ht, hc] at p q
      exact ⟨_, _, b, rfl, infer_sound _ p, infer_sound _ q⟩

theorem Responses.count (checked : Responses k ctx calls answers) :
    calls.length = answers.length := by
  obtain ⟨_, req, resp⟩ := checked
  simpa using congrArg List.length (req.trans resp.symm)

/-- Accumulate the calls of a finite exchange in their original order.
    Obtain each call's result type from the suspended application. -/
theorem record (steps : Execution.Steps (Exchange k ctx) e u)
    (typed : HasType k [] ctx e t) (h : History u rs tail v) :
    ∃ answers calls, Responses k ctx calls answers ∧
      History e (answers ++ rs) (calls ++ tail) v := by
  induction steps with
  | done => exact ⟨[], [], ⟨[], rfl, rfl⟩, h⟩
  | next action _ ih =>
    obtain ⟨rs, calls, ok, rest⟩ := ih (maintained (.next action .done) typed) h
    cases action with
    | internal move => exact ⟨rs, calls, ok, .localStep move rest⟩
    | @answer c f x _ b r hc hf hx fn hr reply =>
      obtain ⟨_, site, _⟩ := hc.extract typed
      cases site with
      | app actual arg =>
        have same := (infer_complete fn).symm.trans (infer_complete actual)
        cases same
        refine ⟨r :: rs, (f, x) :: calls, ?_, .answer hc hf hx hr rest⟩
        obtain ⟨ts, req, resp⟩ := ok
        exact ⟨b :: ts, by simp only [List.map_cons, infer_complete (.app fn arg), req],
          by simp only [List.map_cons, infer_complete reply, resp]⟩

theorem History.prepend (steps : Execution.Steps Local e u)
    (h : History u rs calls v) : History e rs calls v := by
  induction steps with
  | done => exact h
  | next move _ ih => exact .localStep move (ih h)

/-- After any finite number of replies, local evaluation reaches a
    return or another request without assuming another reply. -/
theorem boundary (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (checked : infer k [] (types needs) e = some t)
    (steps : Execution.Steps (Exchange k (types ys)) (linked ys us needs e) f) :
    ∃ g next v answers calls, Execution.Steps Local f g ∧
      Endpoint k (types ys) t g ∧ History g [] next v ∧
      Responses k (types ys) calls answers ∧
      (match v with
       | some result => next = [] ∧ HasType k [] (types ys) result t
       | none => ∃ fn arg b, next = [(fn, arg)] ∧ HasType k [] (types ys) (.app fn arg) b) ∧
      History (linked ys us needs e) answers (calls ++ next) v := by
  obtain ⟨g, localSteps, stop⟩ := (client plan scope checked steps).2.2
  have typed := loaded plan scope checked
  refine ⟨g, ?_⟩
  cases stop with
  | done hv ht =>
    have last := History.done hv
    obtain ⟨rs, calls, ok, h⟩ := record steps typed (History.prepend localSteps last)
    exact ⟨_, _, rs, calls, localSteps, .done hv ht, last, ok, ⟨rfl, ht⟩, by simpa using h⟩
  | wait hc hf hx fn arg resumeWith =>
    have last := History.wait hc hf hx
    obtain ⟨rs, calls, ok, h⟩ := record steps typed (History.prepend localSteps last)
    exact ⟨_, _, rs, calls, localSteps, .wait hc hf hx fn arg resumeWith, last, ok,
      ⟨_, _, _, rfl, .app fn arg⟩, by simpa using h⟩

end Kio.Prime.Host

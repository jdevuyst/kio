import KioPrime.Host

namespace Kio.Prime.Nominal

private abbrev arrow := Ty.binary .arrow

/-- The declaration after its public type arguments have been supplied.
    The hidden binders are in declaration order, outermost first. -/
inductive Payload where
  | body (ty : Ty)
  | bind (k : Kind) (rest : Payload)

/-- For the constructor, the result is the public nominal. For a handler
    it is the fresh answer type. Neither can capture a hidden binder. -/
def Payload.scheme : Payload → Ty → Ty
  | .body p, result => arrow p result
  | .bind k rest, result => .all k (rest.scheme (liftAt 0 result))

def Payload.sub (i : Nat) (u : Ty) : Payload → Payload
  | .body p => .body (substAt i u p)
  | .bind k t => .bind k (t.sub (i+1) (liftAt 0 u))

def Payload.lift (i : Nat) : Payload → Payload
  | .body p => .body (liftAt i p)
  | .bind k t => .bind k (t.lift (i+1))

theorem Payload.subScheme (p : Payload) (result : Ty) (i : Nat) (u : Ty) :
    substAt i u (p.scheme result) = (p.sub i u).scheme (substAt i u result) := by
  induction p generalizing result i u with
  | body => rfl
  | bind _ _ ih =>
    simp only [scheme, sub, substAt, ih, lift_subst_before _ i 0 u (Nat.zero_le _)]

private theorem Payload.liftSub (p : Payload) (i : Nat) (u : Ty) :
    (p.sub i u).lift i = (p.lift (i+1)).sub i (liftAt i u) := by
  induction p generalizing i u with
  | body t => simp only [sub, lift, lift_subst t i i u (Nat.le_refl _)]
  | bind _ _ ih =>
    simp only [sub, lift, ih, lift_commute u 0 i (Nat.zero_le _)]

/-- The same witnesses instantiate the constructor and the handler. -/
inductive Opens (atoms : AtomKinds) (ks : List Kind) : Payload → List Ty → Ty → Prop where
  | done : Opens atoms ks (.body p) [] p
  | supply : HasKind atoms ks u k → Opens atoms ks (t.sub 0 u) us p →
      Opens atoms ks (.bind k t) (u :: us) p

def applyTypes (f : Term) (us : List Ty) : Term := us.foldl Term.tapp f

theorem Opens.specialize (h : Opens atoms ks t us p)
    (typed : HasType atoms ks ctx f (t.scheme result)) :
    HasType atoms ks ctx (applyTypes f us) (arrow p result) := by
  induction h generalizing f with
  | done => exact typed
  | supply kind _ ih =>
    have next := HasType.tapp typed kind (subst_sound 0 _ _)
    rw [Payload.subScheme, subst_lift] at next
    exact ih next

theorem Opens.underAnswer (h : Opens atoms ks t us p) :
    Opens atoms (.star :: ks) (t.lift 0) (us.map (liftAt 0)) (liftAt 0 p) := by
  induction h with
  | done => exact .done
  | supply kind _ ih =>
    rw [Payload.liftSub] at ih
    exact .supply (weaken_kind [] _ .star _ kind) ih

def handler (t : Payload) := (t.lift 0).scheme (.bound 0)
def answer (t : Payload) := Ty.all .star (arrow (handler t) (.bound 0))

/-- Under the fresh answer binder and the handler slot, shift the payload's
    free references once in each namespace before giving it to the handler. -/
def expose (t : Payload) (us : List Ty) (v : Term) : Term :=
  .tlam .star (.lam (handler t)
    (.app (applyTypes (.var 0) (us.map (liftAt 0)))
      ((v.liftType 0).substituteValues (fun i => .var (i+1)))))

theorem exposeTyped (witnesses : Opens atoms ks t us p)
    (valid : HasKind atoms ks (answer t) .star)
    (payload : HasType atoms ks ctx v p) :
    HasType atoms ks ctx (expose t us v) (answer t) := by
  cases valid with
  | all body =>
    cases body with
    | binary h _ shape =>
      cases shape
      refine .tlam (.lam h (.app (a := liftAt 0 p) ?_ ?_))
      · exact witnesses.underAnswer.specialize (result := .bound 0) (.var rfl)
      · exact (payload.weakenType [] ks .star rfl).substituteValues _ (fun _ _ lookup => .var lookup)

/-- Preservation for ι-NewtypeExists. The public arguments are fixed on
    both primitives. The payload typing is recovered from the redex. -/
theorem projectPreserves (context : WellKindedContext atoms ks ctx)
    (witnesses : Opens atoms ks (.bind k t) us p)
    (mk : HasType atoms ks ctx introTerm ((Payload.bind k t).scheme n))
    (get : HasType atoms ks ctx project (arrow n (answer (.bind k t))))
    (typed : HasType atoms ks ctx
      (.app project (.app (applyTypes introTerm us) v)) result) :
    HasType atoms ks ctx (expose (.bind k t) us v) result := by
  have valid := typed.result_kind context
  cases typed with
  | app f x =>
    have same := (infer_complete get).symm.trans (infer_complete f)
    cases same
    cases x with
    | app constructor payload =>
      have unique := (infer_complete (witnesses.specialize mk)).symm.trans (infer_complete constructor)
      cases unique
      exact exposeTyped witnesses valid payload

/-- With no hidden binders, the projector gives the payload back directly. -/
theorem directPreserves
    (mk : HasType atoms ks ctx introTerm (arrow p n))
    (get : HasType atoms ks ctx project (arrow n p))
    (typed : HasType atoms ks ctx (.app project (.app introTerm v)) result) :
    HasType atoms ks ctx v result := by
  cases typed with
  | app f x =>
    have same := (infer_complete get).symm.trans (infer_complete f)
    cases same
    cases x with
    | app constructor payload =>
      have unique := (infer_complete mk).symm.trans (infer_complete constructor)
      cases unique
      exact payload

end Kio.Prime.Nominal

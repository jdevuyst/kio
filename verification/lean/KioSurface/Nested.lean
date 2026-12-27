import KioSurface.ReturnedStage

namespace Kio.Surface.Ordinary.Nested

open Kio.Prime Kio.Surface.Equations

/-- A resolved path or a written value application that synthesizes independently.
    Only the latter admits an implicit successor on the source itself. -/
inductive Source where
  | path (index : Nat)
  | call (callee argument : Term)

def Source.term : Source → Term
  | .path i => .var i
  | .call f x => .app f x

def Source.check (atoms : AtomKinds) (ks : List Kind) (source : Source)
    (seen : Ty) (target : Option Ty) : Option Term := do
  match source with
  | .path _ =>
    guard (accepts target seen)
    return source.term
  | .call .. => return (← finishReturned atoms ks source.term seen target).1

/-- Is the outer parameter slot already known to require a whole scheme?
    Linking an open slot would let later monotype evidence specialize the source. -/
def link : Option Ty → Bool
  | some (.all ..) => true
  | _ => false

structure Pending where
  source : Source
  seen : Ty
  linked : Bool

def enter (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (source : Source) (prior : Option Ty) : Option Pending := do
  return ⟨source, ← infer atoms ks ctx source.term, link prior⟩

def sibling (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (v : Term) (prior : Option Ty) : Option Ty := do
  let u ← infer atoms ks ctx v
  guard (accepts prior u)
  return u

/-- Enter each source in written order. The sibling fills or confirms
    the outer slot, and the nested call retains the decision at entry. -/
def visit (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (side : Side) (source : Source) (v : Term) (outer : Option Ty) : Option (Pending × Ty) := do
  match side with
  | .left =>
    let work ← enter atoms ks ctx source outer
    return (work, ← sibling atoms ks ctx v outer)
  | .right =>
    let target ← sibling atoms ks ctx v outer
    return (← enter atoms ks ctx source (some target), target)

/-- Check the retained source, elaborate its enclosing call, then discharge
    the outstanding target on the completed call. -/
def resume (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (f : Term) (inner : Option Ty) (work : Pending) (target : Ty) : Option Term := do
  let early := if work.linked then some target else none
  let operand ← work.source.check atoms ks work.seen (inner.or early)
  let (q, t) ← (elaborate atoms ks ctx early (.call f inner (.body (.explicit operand)))).toOption
  return (← finishReturned atoms ks q t (some target)).1

def packet (side : Side) (nested v : Term) : Term :=
  match side with
  | .left => .pair nested v
  | .right => .pair v nested

def run (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (side : Side)
    (s f : Term) (source : Source) (v : Term) (outer inner : Option Ty) : Option (Term × Ty) := do
  let (work, target) ← visit atoms ks ctx side source v outer
  let q ← resume atoms ks ctx f inner work target
  (elaborate atoms ks ctx none (.call s outer (.body (.explicit (packet side q v))))).toOption

def identity : Ty := .all .star (.binary .arrow (.bound 0) (.bound 0))
def products (r : Ty) : Ty :=
  .all .star (.binary .arrow (.binary .product (.bound 0) (.bound 0)) r)

/-- A structural derivation at a monotype supplies all the matching nodes.
    No successful run of the executable matcher is assumed. -/
private theorem equations (repl : Replaces 0 arg raw m) (monoM : mono m = true) :
    ∃ eqs, returnedEquations raw m = some eqs := by
  induction raw generalizing m with
  | unit | bottom | atom => exact ⟨_, rfl⟩
  | bound i => cases i <;> exact ⟨_, rfl⟩
  | all => cases repl; contradiction
  | binary op l r ihl ihr =>
    cases repl with
    | binary dl dr =>
      simp [mono] at monoM
      obtain ⟨a, ha⟩ := ihl dl monoM.1
      obtain ⟨b, hb⟩ := ihr dr monoM.2
      exact ⟨a ++ b, by simp [returnedEquations, ha, hb]⟩

/-- Independent substitution and uniqueness imply successful specialization,
    including the position of the bracket and its argument. -/
theorem specialize (kind : HasKind atoms ks arg k) (monoM : mono m = true)
    (repl : Replaces 0 arg raw m) (unique : ∀ a, Replaces 0 a raw m → a = arg) (q : Term) :
    finishReturned atoms ks q (.all k raw) (some m) = some (.tapp q arg, m) := by
  obtain ⟨eqs, ok⟩ := equations repl monoM
  have solve : selectType eqs = some (some arg) := by
    apply (selects_iff _ _).mpr
    refine .fixed ((returnedEquations_exact ok arg).mpr (subst_complete repl)) ?_
    intro a fit
    have same := (returnedEquations_exact ok a).mp fit
    exact unique a (same ▸ subst_sound 0 a raw)
  have different : Ty.all k raw ≠ m := by
    rintro rfl
    contradiction
  simp [finishReturned, different, monoM, ok, solve, kind_complete kind]

private theorem visits (poly : HasType atoms ks ctx source.term p)
    (peer : HasType atoms ks ctx v m) (monoM : mono m = true)
    (written : outer = none ∨ outer = some m) (side : Side) :
    visit atoms ks ctx side source v outer = some (⟨source, p, false⟩, m) := by
  have late : link (some m) = false := by cases m <;> first | rfl | contradiction
  rcases written with rfl | rfl <;> cases side <;>
    simp [visit, enter, sibling, infer_complete poly, infer_complete peer, accepts, late, guard]
  all_goals rfl

/-- The ordinary solver proves the origin of every selected type. Keeping
    this step here lets the call proofs supply only the structural premises. -/
theorem fromSelection (head : CallFrame atoms ks ctx f fr)
    (seed : Selects (seedConstraints fr written expected) prior)
    (operand : Elaborates atoms ks ctx (prior.map (fun a => substAt 0 a fr.domain)) arg q u)
    (picked : Picks fr.domainShape u prior t) (proper : HasKind atoms ks t .star)
    (form : ArgumentShape t) :
    Elaborates atoms ks ctx expected (.call f written arg) (.app (.tapp f t) q)
      (substAt 0 t fr.result) :=
  .call head seed operand picked proper ⟨form, selection_origin head seed picked⟩

private theorem innerCall (head : HasType atoms ks ctx f identity)
    (poly : HasType atoms ks ctx e (.all k b)) (proper : HasKind atoms ks (.all k b) .star)
    (allowed : AdmissibleSchemes (.all k b)) :
    Elaborates atoms ks ctx none (.call f none (.body (.explicit e)))
      (.app (.tapp f (.all k b)) e) (.all k b) := by
  refine fromSelection (fr := ⟨.bound 0, .bound 0, .slot 0, .slot 0⟩) (prior := none)
    (.selected head rfl rfl) (.free ?_) (.body (.explicit poly rfl))
    (.operand (.fixed ?_ ?_)) proper allowed
  · simp [seedConstraints, fits]
  · simp [fits, Shape.value]
  · simp [fits, Shape.value]

private theorem packet_typed (nested : HasType atoms ks ctx q m)
    (peer : HasType atoms ks ctx v m) (side : Side) :
    HasType atoms ks ctx (packet side q v) (.binary .product m m) := by
  cases side
  · exact .pair nested peer
  · exact .pair peer nested

private theorem outerCall (head : HasType atoms ks ctx s (products r))
    (form : shape r = some rs)
    (arg : HasType atoms ks ctx t (.binary .product m m))
    (proper : HasKind atoms ks m .star) (monoM : mono m = true)
    (written : outer = none ∨ outer = some m) :
    Elaborates atoms ks ctx none (.call s outer (.body (.explicit t)))
      (.app (.tapp s m) t) (substAt 0 m r) := by
  refine fromSelection (fr := ⟨.binary .product (.bound 0) (.bound 0), r,
    .product (.slot 0) (.slot 0), rs⟩) (prior := outer)
    (.selected head rfl form) ?_ (.body (.explicit arg ?_)) ?_ proper ?_
  · rcases written with rfl | rfl
    · exact .free (by simp [seedConstraints, fits])
    · exact .fixed (by simp [seedConstraints, fits, Shape.value])
        (by simp [seedConstraints, fits, Shape.value])
  · rcases written with rfl | rfl <;> simp [accepts, substAt]
  · rcases written with rfl | rfl
    · exact .operand (.fixed (by simp [fits, Shape.value]) (by simp [fits, Shape.value]))
    · exact .prior
  · cases m <;> first | exact monoM | contradiction

/-- For either source order and either outer spelling, the checker uses the
    entire independently synthesized scheme for the inner type argument.
    The monotype forced by the sibling specializes the completed inner call. -/
theorem placement (side : Side) (outerHead : HasType atoms ks ctx s (products r))
    (resultForm : shape r = some rs) (innerHead : HasType atoms ks ctx f identity)
    (poly : HasType atoms ks ctx source.term (.all k b))
    (proper : HasKind atoms ks (.all k b) .star) (allowed : AdmissibleSchemes (.all k b))
    (peer : HasType atoms ks ctx v m) (monoM : mono m = true)
    (properM : HasKind atoms ks m .star) (kind : HasKind atoms ks arg k)
    (repl : Replaces 0 arg b m) (unique : ∀ a, Replaces 0 a b m → a = arg)
    (written : outer = none ∨ outer = some m) :
    let nested := Term.tapp (.app (.tapp f (.all k b)) source.term) arg
    let output := Term.app (.tapp s m) (packet side nested v)
    run atoms ks ctx side s f source v outer none = some (output, substAt 0 m r) ∧
    HasType atoms ks ctx output (substAt 0 m r) := by
  have first := innerCall innerHead poly proper allowed
  have last := specialize kind monoM repl unique (.app (.tapp f (.all k b)) source.term)
  have ok := (finishReturned_preserves first.prime.1 last).1
  have final := outerCall outerHead resultForm (packet_typed ok peer side) properM monoM written
  have keep : source.check atoms ks (.all k b) none = some source.term := by
    cases source <;> rfl
  refine ⟨?_, final.prime.1⟩
  simp [run, visits poly peer monoM written, resume, keep, elab_complete first,
    Except.toOption, last, elab_complete final]

/-- Pinning the inner argument to the monotype changes the stage. The source
    must itself be a written value call to accept the implicit bracket. -/
theorem written_inner (side : Side) (outerHead : HasType atoms ks ctx s (products r))
    (resultForm : shape r = some rs) (innerHead : HasType atoms ks ctx f identity)
    (poly : HasType atoms ks ctx (.app g x) (.all k b))
    (peer : HasType atoms ks ctx v m) (monoM : mono m = true)
    (properM : HasKind atoms ks m .star) (kind : HasKind atoms ks arg k)
    (repl : Replaces 0 arg b m) (unique : ∀ a, Replaces 0 a b m → a = arg)
    (written : outer = none ∨ outer = some m) :
    let nested := Term.app (.tapp f m) (.tapp (.app g x) arg)
    let output := Term.app (.tapp s m) (packet side nested v)
    run atoms ks ctx side s f (.call g x) v outer (some m) = some (output, substAt 0 m r) ∧
    HasType atoms ks ctx output (substAt 0 m r) := by
  have atSource := specialize kind monoM repl unique (.app g x)
  have argType := (finishReturned_preserves poly atSource).1
  have first : Elaborates atoms ks ctx none
      (.call f (some m) (.body (.explicit (.tapp (.app g x) arg))))
      (.app (.tapp f m) (.tapp (.app g x) arg)) m := by
    refine fromSelection (fr := ⟨.bound 0, .bound 0, .slot 0, .slot 0⟩) (prior := some m)
      (.selected innerHead rfl rfl)
      (.fixed (by simp [seedConstraints, fits, Shape.value]) (by simp [seedConstraints, fits, Shape.value]))
      (.body (.explicit argType (by simp [accepts, substAt]))) .prior properM ?_
    cases m <;> first | exact monoM | contradiction
  have final := outerCall outerHead resultForm (packet_typed first.prime.1 peer side) properM monoM written
  refine ⟨?_, final.prime.1⟩
  have keep : finishReturned atoms ks (.app (.tapp f m) (.tapp (.app g x) arg)) m (some m) =
      some (.app (.tapp f m) (.tapp (.app g x) arg), m) := by simp [finishReturned]
  simp [run, visits (source := .call g x) poly peer monoM written, resume, Source.check,
    Source.term, atSource, elab_complete first, Except.toOption, keep, elab_complete final]

/-- An explicitly monomorphic inner type argument cannot consume a bare
    polymorphic path. Only a written value application provides that stage. -/
theorem bare_rejected (side : Side) (s f : Term)
    (poly : HasType atoms ks ctx (.var i) (.all k b))
    (peer : HasType atoms ks ctx v m) (monoM : mono m = true)
    (written : outer = none ∨ outer = some m) :
    run atoms ks ctx side s f (.path i) v outer (some m) = none := by
  have neq : m ≠ .all k b := by
    rintro rfl
    contradiction
  simp [run, visits (source := .path i) poly peer monoM written, resume, Source.check,
    accepts, neq, guard, failure]

/-- A disagreement between the written outer type and the sibling fails
    regardless of order, before the retained call can produce a term. -/
theorem conflict (side : Side) (s f : Term) (source : Source)
    (peer : HasType atoms ks ctx v m) (different : t ≠ m) (inner : Option Ty) :
    run atoms ks ctx side s f source v (some t) inner = none := by
  cases side <;> simp [run, visit, sibling, accepts, infer_complete peer, different, guard, failure]

/-- A phantom binder cannot be defaulted at the retained site. -/
theorem phantom (side : Side) (s : Term) (innerHead : HasType atoms ks ctx f identity)
    (poly : HasType atoms ks ctx source.term (.all .star .unit))
    (peer : HasType atoms ks ctx v .unit)
    (written : outer = none ∨ outer = some .unit) :
    run atoms ks ctx side s f source v outer none = none := by
  have first := innerCall innerHead poly (.all .unit) (by simp [AdmissibleSchemes])
  have keep : source.check atoms ks (.all .star .unit) none = some source.term := by
    cases source <;> rfl
  have impossible : finishReturned atoms ks (.app (.tapp f (.all .star .unit)) source.term)
      (.all .star .unit) (some .unit) = none := by rfl
  simp [run, visits poly peer rfl written, resume, keep, elab_complete first,
    Except.toOption, impossible]

def pair (t : Ty) := Ty.binary .product t t
private def pairFrame : Frame :=
  ⟨pair (.bound 0), pair (.bound 0), .product (.slot 0) (.slot 0), .product (.slot 0) (.slot 0)⟩

/-- No outer bracket is supplied. Infer the initial slot from the result,
    then check the completed pair against that expectation. -/
def contextual (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (side : Side)
    (s f : Term) (source : Source) (v : Term) (expected : Ty) : Option (Term × Ty) := do
  let fr ← frame atoms ks ctx s
  let prior ← selectType (seedConstraints fr none (some expected))
  let (work, target) ← visit atoms ks ctx side source v prior
  let q ← resume atoms ks ctx f none work target
  (elaborate atoms ks ctx (some expected)
    (.call s none (.body (.explicit (packet side q v))))).toOption

private theorem pinned (m : Ty) :
    selectType (seedConstraints pairFrame none (some (pair m))) = some (some m) := by
  apply (selects_iff _ _).mpr
  exact .fixed (by simp [seedConstraints, pairFrame, pair, fits, Shape.value])
    (by simp [seedConstraints, pairFrame, pair, fits, Shape.value])

private theorem sameCheck (head : HasType atoms ks ctx s (products (pair (.bound 0))))
    (fromWritten : elaborate atoms ks ctx none (.call s (some m) t) = .ok (q,u)) :
    elaborate atoms ks ctx (some (pair m)) (.call s none t) = .ok (q,u) := by
  have hf : frame atoms ks ctx s = some pairFrame := frame_iff.mpr (.selected head rfl rfl)
  have chosen : selectType (seedConstraints pairFrame (some m) none) = some (some m) := by
    apply (selects_iff _ _).mpr
    exact .fixed (by simp [seedConstraints, fits, Shape.value])
      (by simp [seedConstraints, fits, Shape.value])
  cases (elab_iff _).mp fromWritten with
  | call fr seed arg picked kind evidence =>
    cases ((frame_iff.mpr fr).symm.trans hf)
    cases (((selects_iff _ _).mpr seed).symm.trans chosen)
    cases picked
    exact elab_complete (fromSelection (fr := pairFrame) (frame_iff.mp hf)
      ((selects_iff _ _).mp (pinned m)) arg .prior kind evidence.1)

/-- For the pair-producing function, giving the result type in the
    enclosing context preserves the inferred term of the initializer. -/
theorem enclosing_result (side : Side)
    (outerHead : HasType atoms ks ctx s (products (pair (.bound 0))))
    (innerHead : HasType atoms ks ctx f identity)
    (poly : HasType atoms ks ctx source.term (.all k b))
    (proper : HasKind atoms ks (.all k b) .star) (allowed : AdmissibleSchemes (.all k b))
    (peer : HasType atoms ks ctx v m) (monoM : mono m = true)
    (properM : HasKind atoms ks m .star) (kind : HasKind atoms ks arg k)
    (repl : Replaces 0 arg b m) (unique : ∀ a, Replaces 0 a b m → a = arg) :
    let nested := Term.tapp (.app (.tapp f (.all k b)) source.term) arg
    let output := Term.app (.tapp s m) (packet side nested v)
    run atoms ks ctx side s f source v none none = some (output, pair m) ∧
    contextual atoms ks ctx side s f source v (pair m) = some (output, pair m) := by
  have form : shape (pair (.bound 0)) = some (.product (.slot 0) (.slot 0)) := rfl
  have both (outer : Option Ty) :=
    placement (outer := outer) side outerHead form innerHead poly proper allowed
      peer monoM properM kind repl unique
  have hf : frame atoms ks ctx s = some pairFrame := frame_iff.mpr (.selected outerHead rfl rfl)
  refine ⟨(both none (.inl rfl)).1, ?_⟩
  have ok := (both (some m) (.inr rfl)).1
  simp [contextual, hf, pinned, Option.bind_eq_some_iff]
  simp [run, Option.bind_eq_some_iff] at ok
  rcases ok with ⟨w, t, visited, u, resumed, done⟩
  refine ⟨w, t, visited, u, resumed, ?_⟩
  cases output : elaborate atoms ks ctx none
      (.call s (some m) (.body (.explicit (packet side u v)))) with
  | error => simp [output, Except.toOption] at done
  | ok val =>
    obtain ⟨q, result⟩ := val
    rw [sameCheck outerHead output]
    rw [output] at done
    exact done

end Kio.Surface.Ordinary.Nested

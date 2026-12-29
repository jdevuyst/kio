import KioSurface.Equations

namespace Kio.Surface.Ordinary

open Kio.Prime Kio.Surface.Equations

/-- A one-binder product template, read from the resolved function type.
    Outer type variables move down one index when the binder is consumed. -/
def shape : Ty → Option Shape
  | .bound 0 => some (.slot 0)
  | .bound (i+1) => some (.closed (.bound i))
  | .unit => some (.closed .unit)
  | .bottom => some (.closed .bottom)
  | .atom a => some (.closed (.atom a))
  | .binary .product l r => do return .product (← shape l) (← shape r)
  | _ => none

theorem shape_subst (raw : Ty) (found : shape raw = some s) (arg : Ty) :
    s.value (fun _ => arg) = substAt 0 arg raw := by
  induction raw generalizing s with
  | unit | bottom | atom => cases found; rfl
  | bound i =>
    cases i with
    | zero => cases found; rfl
    | succ i => cases found; simp [Shape.value, substAt]
  | all => contradiction
  | binary op l r il ir =>
    cases op <;> try contradiction
    cases sl : shape l <;> simp [shape, sl] at found
    cases sr : shape r <;> simp [sr] at found
    subst s
    simp [Shape.value, substAt, il sl, ir sr]

def fits (eqs : List Ground) (t : Ty) : Prop :=
  ∀ eq ∈ eqs, eq.1.value (fun _ => t) = eq.2

def selectType (eqs : List Ground) : Option (Option Ty) := do
  let bs ← flatten eqs
  adopt (bs.map Prod.snd)

private theorem select_fits (eqs : List Ground) (t : Ty) :
    (∃ o, selectType eqs = some o ∧ ∀ a ∈ o, a = t) ↔ fits eqs t := by
  rw [fits, ← flatten_iff]
  cases h : flatten eqs with
  | none => simp [selectType, h]
  | some bs =>
    simp only [selectType, h, Option.some.injEq, exists_eq_left']
    change (∃ o, adopt (List.map Prod.snd bs) = some o ∧ ∀ a ∈ o, a = t) ↔ _
    rw [adopt_iff]
    simp [Agrees, eq_comm]
    exact ⟨fun h i u => h u i, fun h u i => h i u⟩

/-- A prefix can leave the binder unconstrained, or determine a unique type.
    Contradictory constraints admit neither derivation. -/
inductive Selects (eqs : List Ground) : Option Ty → Prop where
  | free : (∀ t, fits eqs t) → Selects eqs none
  | fixed : fits eqs t → (∀ u, fits eqs u → u = t) → Selects eqs (some t)

theorem selects_iff (eqs : List Ground) (o : Option Ty) :
    selectType eqs = some o ↔ Selects eqs o := by
  constructor
  · intro select
    cases o with
    | none => exact .free (fun t => (select_fits eqs t).mp ⟨_, select, by simp⟩)
    | some t =>
      refine .fixed ((select_fits eqs t).mp ⟨_, select, by simp⟩) ?_
      intro u fitsU
      obtain ⟨other, solved, agrees⟩ := (select_fits eqs u).mpr fitsU
      rw [select] at solved
      cases solved
      exact (agrees t (by simp)).symm
  · intro selected
    cases selected with
    | free every =>
      obtain ⟨o, so, atUnit⟩ := (select_fits eqs .unit).mpr (every _)
      cases o with
      | none => exact so
      | some t =>
        obtain ⟨o', so', atBottom⟩ := (select_fits eqs .bottom).mpr (every _)
        rw [so] at so'
        cases so'
        have u := atUnit t (by simp)
        have b := atBottom t (by simp)
        simp [u] at b
    | fixed fit unique =>
      obtain ⟨o, so, acceptsT⟩ := (select_fits eqs _).mpr fit
      cases o with
      | some u =>
        have same := acceptsT u (by simp)
        simpa [same] using so
      | none =>
        have all (t : Ty) := (select_fits eqs t).mp ⟨_, so, by simp⟩
        have u := unique .unit (all .unit)
        have b := unique .bottom (all .bottom)
        simp [← u] at b

def hasNonForallHead : Ty → Bool
  | .all _ _ => false
  | _ => true

/-- What the result shape and already available binder equations settle about
    a returned universal. This test does not schedule operand synthesis. -/
def resultHasNoReturnedForall (result : Shape) (prior : Option Ty) : Bool :=
  match prior, result with
  | some arg, _ => hasNonForallHead (result.value (fun _ => arg))
  | none, .slot _ => false
  | none, .closed ty => hasNonForallHead ty
  | none, .product _ _ => true

theorem resultHasNoReturnedForall_iff (result : Shape) (chosen : Selects eqs prior) :
    resultHasNoReturnedForall result prior = true ↔
      ∀ arg, fits eqs arg → hasNonForallHead (result.value (fun _ => arg)) = true := by
  cases chosen with
  | free every =>
    cases result with
    | slot i =>
      constructor
      · intro impossible
        simp [resultHasNoReturnedForall] at impossible
      · intro stable
        let identity : Ty := .all .star (.binary .arrow (.bound 0) (.bound 0))
        have impossible := stable identity (every identity)
        simp [Shape.value, identity, hasNonForallHead] at impossible
    | closed ty =>
      exact ⟨fun fixed _ _ => fixed, fun stable => stable .unit (every .unit)⟩
    | product left right =>
      simp [resultHasNoReturnedForall, Shape.value, hasNonForallHead]
  | fixed fit unique =>
    constructor
    · intro fixed arg valid
      rw [unique arg valid]
      exact fixed
    · intro stable
      exact stable _ fit

theorem resolvedResultHasNoReturnedForall_iff
    (covered : shape raw = some result) (chosen : Selects eqs prior) :
    resultHasNoReturnedForall result prior = true ↔
      ∀ arg, fits eqs arg → hasNonForallHead (substAt 0 arg raw) = true := by
  simpa only [shape_subst raw covered] using resultHasNoReturnedForall_iff result chosen

def mono : Ty → Bool
  | .all _ _ => false
  | .binary _ l r => mono l && mono r
  | _ => true

/-- The public stage is selected before choosing an ordinary implementation
    or a marked macro. One universal and one value packet are in scope. -/
def layer : Ty → Option (Ty × Ty)
  | .all .star (.binary .arrow d r) => some (d, r)
  | _ => none

private theorem layer_iff : layer s = some (d, r) ↔ s = .all .star (.binary .arrow d r) := by
  constructor
  · intro h
    unfold layer at h
    split at h <;> cases h
    rfl
  · rintro rfl; rfl

structure Frame where
  domain : Ty
  result : Ty
  domainShape : Shape
  resultShape : Shape

/-- A non-monotype may be taken whole from an already supplied universal.
    All binders in that resolved type must form admissible embedded schemes. -/
def supportedArgument (supplied : Option Ty) (t : Ty) : Bool :=
  match t with
  | .all _ _ => supplied == some t && admissibleSchemes t
  | _ => mono t

def ArgumentEvidence (supplied : Option Ty) (t : Ty) : Prop :=
  match t with
  | .all _ _ => supplied = some t ∧ AdmissibleSchemes t
  | _ => mono t = true

theorem supportedArgument_iff : supportedArgument supplied t = true ↔
    ArgumentEvidence supplied t := by
  cases t <;> simp [supportedArgument, ArgumentEvidence, admissibleSchemes_iff]

/-- Admitted ordinary arguments are monotypes or complete leading schemes.
    Selection itself establishes the source of the type. -/
def argumentShape : Ty → Bool
  | t@(.all _ _) => admissibleSchemes t
  | t => mono t

def ArgumentShape : Ty → Prop
  | t@(.all _ _) => AdmissibleSchemes t
  | t => mono t = true

theorem argumentShape_iff : argumentShape t = true ↔ ArgumentShape t := by
  cases t <;> simp [argumentShape, ArgumentShape, admissibleSchemes_iff]

/-- A slot receives a complete type at the same product path in a known type.
    Paths never go under a universal or consume its binder. -/
def Supplied (template actual t : Ty) : Prop :=
  ∃ p : List Side, typeAt template p = some (.bound 0) ∧ typeAt actual p = some t

def Frame.Origin (fr : Frame) (written expected prior : Option Ty) (operand t : Ty) : Prop :=
  written = some t ∨ (∃ a, expected = some a ∧ Supplied fr.result a t) ∨
    (prior = none ∧ Supplied fr.domain operand t)

/-- Public call stage: a single proper universal followed by one value
    arrow. The actual callee term supplies the scheme in the caller's scope. -/
def frame (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (callee : Term) : Option Frame := do
  let (d, r) ← layer (← infer atoms ks ctx callee)
  return ⟨d,r,← shape d,← shape r⟩

inductive CallFrame (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (callee : Term) :
    Frame → Prop where
  | selected : HasType atoms ks ctx callee (.all .star (.binary .arrow d r)) →
      shape d = some ds → shape r = some rs → CallFrame atoms ks ctx callee ⟨d,r,ds,rs⟩

theorem frame_iff : frame atoms ks ctx callee = some f ↔ CallFrame atoms ks ctx callee f := by
  constructor
  · intro ok
    cases it : infer atoms ks ctx callee <;> simp [frame,it] at ok
    rename_i scheme
    cases stage : layer scheme <;> simp [stage] at ok
    rename_i packet
    rcases packet with ⟨d,r⟩
    obtain rfl := layer_iff.mp stage
    cases sd : shape d <;> simp [sd] at ok
    cases sr : shape r <;> simp [sr] at ok
    subst f
    exact .selected (infer_sound _ it) sd sr
  · rintro ⟨typed, sd, sr⟩
    simp [frame, infer_complete typed, layer, sd, sr]

def seedConstraints (f : Frame) (written expected : Option Ty) : List Ground :=
  written.toList.map (fun t => (.slot 0, t)) ++
    expected.toList.map (fun t => (f.resultShape, t))

def inferArg (prior : Option Ty) (ds : Shape) (actual : Ty) : Option Ty :=
  match prior with
  | some t => some t
  | none => (selectType [(ds,actual)]).join

inductive Picks (domain : Shape) (actual : Ty) : Option Ty → Ty → Prop where
  | prior : Picks domain actual (some t) t
  | operand : Selects [(domain,actual)] (some t) → Picks domain actual none t

private theorem slot_or_constant (raw t : Ty) (found : shape raw = some s) :
    Supplied raw (s.value (fun _ => t)) t ∨
    ∀ x, s.value (fun _ => x) = s.value (fun _ => t) := by
  induction raw generalizing s with
  | unit | bottom | atom => cases found; right; intro; rfl
  | bound i =>
    cases i with
    | zero => cases found; exact .inl ⟨[], rfl, rfl⟩
    | succ i => cases found; right; intro; rfl
  | all => contradiction
  | binary op l r il ir =>
    cases op <;> try contradiction
    cases sl : shape l <;> simp [shape, sl] at found
    cases sr : shape r <;> simp [sr] at found
    subst s
    rcases il sl with ⟨p, a, b⟩ | cl
    · exact .inl ⟨.left :: p, a, b⟩
    rcases ir sr with ⟨p, a, b⟩ | cr
    · exact .inl ⟨.right :: p, a, b⟩
    right
    intro x
    simp only [Shape.value, cl x, cr x]

private theorem singleton_source (raw : Ty) (formed : shape raw = some s)
    (sat : fits [(s, a)] t) (unique : ∀ x, fits [(s, a)] x → x = t) :
    Supplied raw a t := by
  have sol : s.value (fun _ => t) = a := sat (s,a) (by simp)
  rcases slot_or_constant raw t formed with source | constant
  · exact sol ▸ source
  have allFit : ∀ x, fits [(s, a)] x := by
    intro x eq member
    obtain rfl := List.mem_singleton.mp member
    exact (constant x).trans sol
  have impossible := (unique .unit (allFit _)).trans (unique .bottom (allFit _)).symm
  contradiction

/-- Unique selection cannot invent a type. A written type, an expected
    result or an independently synthesized argument supplies the entire
    solution, even if the binder occurs more than once. -/
theorem selection_origin (hf : CallFrame atoms ks ctx f fr)
    (hs : Selects (seedConstraints fr written expected) prior)
    (hp : Picks fr.domainShape u prior t) : fr.Origin written expected prior u t := by
  cases hf with
  | selected _ sd sr =>
    cases hp with
    | prior =>
      cases hs with
      | fixed sat unique =>
        cases written with
        | some a =>
          have h : t = a := sat (.slot 0, a) (by simp [seedConstraints])
          exact .inl (congrArg some h.symm)
        | none =>
          cases expected with
          | some a => exact .inr (.inl ⟨a, rfl, singleton_source _ sr sat unique⟩)
          | none =>
            have empty : ∀ x, fits [] x := by simp [fits]
            have impossible := (unique .unit (empty _)).trans (unique .bottom (empty _)).symm
            contradiction
    | operand solve =>
      cases solve with
      | fixed sat unique => exact .inr (.inr ⟨rfl, singleton_source _ sd sat unique⟩)

theorem inferArg_iff : inferArg prior ds a = some t ↔ Picks ds a prior t := by
  cases prior with
  | some u =>
    constructor
    · intro ok; cases ok; exact .prior
    · intro choice; cases choice; rfl
  | none =>
    constructor
    · intro ok
      cases selected : selectType [(ds,a)] <;> simp [inferArg, selected] at ok
      cases ok
      exact .operand ((selects_iff ..).mp selected)
    · intro choice
      cases choice with
      | operand solved => simp [inferArg, (selects_iff ..).mpr solved]

/-- The selected type satisfies the call prefix, and the argument's type
    agrees with the declared domain. Agreement follows from checking an
    already-determined slot or from synthesis and a unique solution. -/
private theorem call_agrees
    (fd : shape d = some ds) (fr : shape r = some rs)
    (seed : Selects (seedConstraints ⟨d,r,ds,rs⟩ written expect) prior)
    (choice : Picks ds u prior t)
    (argOK : accepts (prior.map (fun v => substAt 0 v d)) u = true) :
    u = substAt 0 t d ∧ accepts expect (substAt 0 t r) = true := by
  have prefixFits : fits (seedConstraints ⟨d,r,ds,rs⟩ written expect) t := by
    cases choice with
    | prior => cases seed with | fixed fits _ => exact fits
    | operand => cases seed with | free all => exact all t
  constructor
  · cases choice with
    | prior => exact (by simpa [accepts] using argOK : substAt 0 t d = u).symm
    | operand fixed =>
      cases fixed with
      | fixed fits _ =>
        have same :=  fits (ds,u) (by simp)
        exact same.symm.trans (shape_subst d fd t)
  · cases expect with
    | none => simp [accepts]
    | some target =>
      have same :=  prefixFits (rs,target) (by simp [seedConstraints])
      simpa [accepts] using (same.symm.trans (shape_subst r fr t))

/-- A marked head has a resolved public declaration and an implementation.
    Only an ordinary callee is itself a first-class Kio′ term. -/
inductive CallbackHead where
  | function (callee : Term)
  | marked (scheme : Ty) (impl : Program)

private def callbackDomain := Ty.binary .arrow .unit (.bound 0)
private def callbackScheme := Ty.all .star (.binary .arrow callbackDomain (.bound 0))

def CallbackHead.scheme (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) :
    CallbackHead → Option Ty
  | .function f => infer atoms ks ctx f
  | .marked t _ => some t

def admits (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (head : CallbackHead) : Bool :=
  (head.scheme atoms ks ctx >>= layer) == some (callbackDomain, .bound 0)

inductive Admitted (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) : CallbackHead → Prop where
  | function : HasType atoms ks ctx f callbackScheme → Admitted atoms ks ctx (.function f)
  | marked : Admitted atoms ks ctx (.marked callbackScheme impl)

private theorem admits_iff : admits atoms ks ctx head = true ↔ Admitted atoms ks ctx head := by
  cases head with
  | function f =>
    constructor
    · intro ok
      cases typ : infer atoms ks ctx f <;> simp [admits, CallbackHead.scheme, typ] at ok
      exact .function (infer_sound _ (typ.trans (congrArg some (layer_iff.mp ok))))
    · rintro ⟨typed⟩
      simp [admits, CallbackHead.scheme, infer_complete typed, callbackScheme, layer]
  | marked scheme impl =>
    constructor
    · intro ok
      simp [admits, CallbackHead.scheme] at ok
      obtain rfl := layer_iff.mp ok
      exact .marked
    · rintro ⟨⟩
      simp [admits, CallbackHead.scheme, callbackScheme, layer]

inductive Action where
  | call (f : Term)
  | emit (recipe : Recipe)

def prepareCallback (head : CallbackHead) (header : Option Ty) : Except Failure (Action × Option Ty) := do
  match head with
  | .function f => .ok (.call f, header)
  | .marked _ impl =>
    let (x, expect) ← prepareMacro header impl
    .ok (.emit x.recipe, expect)

inductive Prepared : CallbackHead → Option Ty → Action → Option Ty → Prop where
  | function : Prepared (.function f) header (.call f) header
  | marked : Executes header impl x → Adopted (anchors header x.fills) expect →
      Prepared (.marked declared impl) header (.emit x.recipe) expect

def Action.finish (body : Term) (t : Ty) : Action → Option Term
  | .call f => some (.app (.tapp f t) (.lam .unit body))
  | .emit r => r.finish body t

inductive Finished (q : Term) (t : Ty) : Action → Term → Prop where
  | call : Finished q t (.call f) (.app (.tapp f t) (.lam .unit q))
  | emit : r.result t = t → Finished q t (.emit r) (r.materialize (.lam .unit q))

private theorem finish_iff : op.finish q t = some term ↔ Finished q t op term := by
  cases op with
  | call f =>
    constructor
    · intro ok; cases ok; exact .call
    · rintro ⟨⟩; rfl
  | emit r =>
    constructor
    · intro ok
      by_cases good : r.result t = t <;> simp [Action.finish, Recipe.finish, good] at ok
      subst term; exact .emit good
    · intro done; cases done with | emit h => simp [Action.finish, Recipe.finish, h]

/-- The callback form represents a written Unit thunk. Its body can contain
    any expression in this grammar. Its result has no written annotation. -/
inductive Expr where
  | body (input : Body)
  | typeLambda (k : Kind) (writtenResult : Option Ty) (body : Expr)
  | letE (written : Option Ty) (init rest : Expr)
  | call (callee : Term) (written : Option Ty) (argument : Expr)
  | callback (head : CallbackHead) (written : Option Ty) (body : Expr)

/-- For a callback whose body is a single modeled leaf, derive its independent
    result under the lexical Unit binder. Nested surface scheduling is separate. -/
def Expr.independentResult (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) : Expr → Option Ty
  | .body input => input.independentResult atoms ks ctx
  | _ => none

def callbackEvidence (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (written expected : Option Ty) (body : Expr) : List Ty :=
  if written.isNone && expected.isNone then (body.independentResult atoms ks ctx).toList else []

def annotationOK (atoms : AtomKinds) (ks : List Kind) (written : Option Ty) : Bool :=
  written.all (fun t => kindOf atoms ks t == some .star)

private def require (input : Option α) (reason : Failure := .typing) : Except Failure α :=
  match input with
  | some a => .ok a
  | none => .error reason

private theorem require_ok {reason : Failure} : require input reason = .ok a ↔ input = some a := by
  cases input <;> simp [require]

private theorem bind_ok (input : Except Failure α) (next : α → Except Failure β) :
    (input >>= next) = .ok b ↔ ∃ a, input = .ok a ∧ next a = .ok b := by
  cases input <;> simp [Bind.bind, Except.bind]

private theorem prepareCallback_iff : prepareCallback head header = .ok (op, goal) ↔
    Prepared head header op goal := by
  cases head with
  | function f =>
    constructor
    · intro ok; cases ok; exact .function
    · rintro ⟨⟩; rfl
  | marked ty impl =>
    constructor
    · intro ok
      cases stage : prepareMacro header impl with
      | error e => simp [prepareCallback, stage, Bind.bind, Except.bind] at ok
      | ok v =>
        obtain ⟨x, g⟩ := v
        obtain ⟨ev, ad⟩ := prepareMacro_iff.mp stage
        obtain ⟨rfl, rfl⟩ := (by simpa [prepareCallback, stage, Bind.bind, Except.bind] using ok :
          Action.emit x.recipe = op ∧ g = goal)
        exact .marked ev ad
    · intro prepared
      cases prepared with | marked ev ad =>
       simp [prepareCallback, prepareMacro_iff.mpr ⟨ev, ad⟩, Bind.bind, Except.bind]

private theorem anchorsAgree (a : Adopted xs goal) (ok : accepts goal t = true) :
    ∀ x ∈ xs, x = t := by
  intro x member
  have fixed := a.2 x member
  cases goal with
  | none => contradiction
  | some g => exact (Option.some.inj fixed).trans (by simpa [accepts] using ok)

private theorem Prepared.keeps (p : Prepared head header op goal) (ok : accepts goal t = true) :
    accepts header t = true := by
  cases p with
  | function => exact ok
  | marked _ adopted =>
    cases header with
    | none => rfl
    | some h => exact (by simpa [accepts] using anchorsAgree adopted ok h (by simp [anchors]))

private def headerValid (atoms : AtomKinds) (ks : List Kind) (h : Option Ty) : Bool :=
  h.all (fun t => kindOf atoms ks t == some .star && supportedArgument h t)

private theorem headerValid_iff : headerValid atoms ks h = true ↔
    ∀ t ∈ h, HasKind atoms ks t .star ∧ ArgumentEvidence h t := by
  cases h with
  | none => simp [headerValid]
  | some t =>
    simp [headerValid, supportedArgument_iff]
    intro _
    exact ⟨kind_sound _, kind_complete⟩

/-- Header validation precedes execution. The modeled callback instantiates
    a proper type binder with an already determined type. -/
def checkedHeader (atoms : AtomKinds) (ks : List Kind) (xs : List Ty) : Option (Option Ty) := do
  let h ← adopt xs
  if headerValid atoms ks h then some h else none

private theorem checkedHeader_iff : checkedHeader atoms ks xs = some h ↔
    Adopted xs h ∧ ∀ t ∈ h, HasKind atoms ks t .star ∧ ArgumentEvidence h t := by
  constructor
  · intro ok
    cases a : adopt xs <;> simp [checkedHeader, a] at ok
    rename_i candidate
    cases v : headerValid atoms ks candidate <;> simp [v] at ok
    subst h
    exact ⟨adopted_iff.mp a, headerValid_iff.mp v⟩
  · rintro ⟨a, k⟩
    simp [checkedHeader, adopted_iff.mpr a, headerValid_iff.mpr k]

/-- A written type-only group consumes exactly one matching quantifier.
    The body sees its remaining type under the newly opened binder. -/
def openExpected (k : Kind) : Option Ty → Option (Option Ty)
  | none => some none
  | some (.all j body) => if j = k then some (some body) else none
  | some _ => none

inductive Opens (k : Kind) : Option Ty → Option Ty → Prop where
  | synth : Opens k none none
  | check : Opens k (some (.all k b)) (some b)

private theorem opens_iff : openExpected k t = some b ↔ Opens k t b := by
  constructor
  · intro ok
    cases t with
    | none => simp [openExpected] at ok; subst b; exact .synth
    | some t =>
      cases t <;> try simp [openExpected] at ok
      rename_i j body
      obtain ⟨rfl, rfl⟩ := ok
      exact .check
  · rintro (_ | _) <;> simp [openExpected]

def elaborate (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (expected : Option Ty) : Expr → Except Failure (Term × Ty)
  | .body input => require (complete atoms ks ctx expected input)
  | .typeLambda k written body => do
    let inner ← require (openExpected k expected)
    if annotationOK atoms (k :: ks) written then
      let target ← require (adopt (written.toList ++ inner.toList))
      let (q,t) ← elaborate atoms (k :: ks) (ctx.map (liftAt 0)) target body
      if schemeOK k t then .ok (.tlam k q, .all k t) else .error .typing
    else .error .typing
  | .letE written init rest => do
    if annotationOK atoms ks written then
      let (rhs,t) ← elaborate atoms ks ctx written init
      let (tail,u) ← elaborate atoms ks (t :: ctx) expected rest
      .ok (.letE rhs tail, u)
    else .error .typing
  | .call f written arg => do
    let fr ← require (frame atoms ks ctx f)
    let known ← require (selectType (seedConstraints fr written expected))
    let (q,u) ← elaborate atoms ks ctx (known.map (fun t => substAt 0 t fr.domain)) arg
    let t ← require (inferArg known fr.domainShape u)
    let result := substAt 0 t fr.result
    if kindOf atoms ks t = some .star ∧ argumentShape t = true then
      .ok (.app (.tapp f t) q, result)
    else .error .typing
  | .callback head written body => do
    if admits atoms ks ctx head then
      let header ← require (checkedHeader atoms ks (callbackEvidence atoms ks ctx written expected body ++ (written.toList ++ expected.toList)))
      let (op, goal) ← prepareCallback head header
      let (q,t) ← elaborate atoms ks (.unit :: ctx) goal body
      if kindOf atoms ks t = some .star ∧ supportedArgument header t = true then
        let term ← require (op.finish q t) .invalidResult
        .ok (term, t)
      else .error .typing
    else .error .typing

/-- Without an independently available result, strict observation still fails
    before any of the implementation's preceding relations can be adopted. -/
theorem missing_header (cs : List Candidate) (yes no : Program) (body : Expr)
    (openBody : body.independentResult atoms ks ctx = none) :
    elaborate atoms ks ctx none (.callback
      (.marked callbackScheme (cs.foldr Program.relate (.inspect yes no))) none body) =
        .error .observation := by
  simp [elaborate, admits, CallbackHead.scheme, callbackScheme, layer, checkedHeader, headerValid, adopt, require,
    callbackEvidence, openBody, prepareCallback, prepareMacro, read_after_relations, Bind.bind, Except.bind]

/-- The expected type at each recursive premise states the direction of
    information flow. A call has at most one chosen argument derivation.
    Selects characterizes the evidence as a set of equations independently
    of the executable selector or its ordering. -/
inductive Elaborates (atoms : AtomKinds) :
    List Kind → List Ty → Option Ty → Expr → Term → Ty → Prop where
  | body : ElaboratesBody atoms ks ctx expected input q t →
      Elaborates atoms ks ctx expected (.body input) q t
  | typeLambda : Opens k expected inner →
      (∀ a ∈ written, HasKind atoms (k :: ks) a .star) →
      Adopted (written.toList ++ inner.toList) target →
      Elaborates atoms (k :: ks) (ctx.map (liftAt 0)) target body q t →
      (k ≠ .star → FunctionTail t) →
      Elaborates atoms ks ctx expected (.typeLambda k written body) (.tlam k q) (.all k t)
  | letE : (∀ t ∈ written, HasKind atoms ks t .star) →
      Elaborates atoms ks ctx written init rhs t →
      Elaborates atoms ks (t :: ctx) expected rest tail u →
      Elaborates atoms ks ctx expected (.letE written init rest) (.letE rhs tail) u
  | call : CallFrame atoms ks ctx f fr →
      Selects (seedConstraints fr written expected) prior →
      Elaborates atoms ks ctx (prior.map (fun t => substAt 0 t fr.domain)) arg q u →
      Picks fr.domainShape u prior t → HasKind atoms ks t .star →
      (ArgumentShape t ∧ fr.Origin written expected prior u t) →
      Elaborates atoms ks ctx expected (.call f written arg) (.app (.tapp f t) q)
        (substAt 0 t fr.result)

  | callback : Admitted atoms ks ctx head →
      (Adopted (callbackEvidence atoms ks ctx written expected body ++ (written.toList ++ expected.toList)) header ∧
       ∀ a ∈ header, HasKind atoms ks a .star ∧ ArgumentEvidence header a) →
      Prepared head header op goal → Elaborates atoms ks (.unit :: ctx) goal body q t →
      HasKind atoms ks t .star → ArgumentEvidence header t → Finished q t op term →
      Elaborates atoms ks ctx expected (.callback head written body) term t

private theorem annotation_iff : annotationOK atoms ks written = true ↔
    ∀ t ∈ written, HasKind atoms ks t .star := by
  cases written with
  | none => simp [annotationOK]
  | some t => simp [annotationOK]; exact ⟨kind_sound t, kind_complete⟩

theorem elab_sound (e : Expr)
    (ok : elaborate atoms ks ctx expected e = .ok (q, t)) :
    Elaborates atoms ks ctx expected e q t := by
  induction e generalizing ks ctx expected q t with
  | body b => exact .body ((complete_iff b).mp (require_ok.mp ok))
  | typeLambda k written body ih =>
    cases permitted : annotationOK atoms (k :: ks) written <;>
      simp [elaborate, permitted, bind_ok, require_ok] at ok
    obtain ⟨inner, hInner, target, hTarget, _, out, result, conclusion⟩ := ok
    cases checked : schemeOK k out <;> simp [checked] at conclusion
    obtain ⟨rfl, rfl⟩ := conclusion
    exact .typeLambda (opens_iff.mp hInner) (annotation_iff.mp permitted)
      (adopted_iff.mp hTarget) (ih result) (schemeOK_iff.mp checked)
  | letE written init rest ii ir =>
    cases permitted : annotationOK atoms ks written <;> simp [elaborate, permitted, bind_ok] at ok
    obtain ⟨rhs,u, hi, tail,hr, rfl⟩ := ok
    exact .letE (annotation_iff.mp permitted) (ii hi) (ir hr)
  | call f written arg ih =>
    simp [elaborate, bind_ok, require_ok] at ok
    obtain ⟨fr, hf, prior, hs, qx,u, hq, selected, ht, out⟩ := ok
    by_cases good : kindOf atoms ks selected = some .star ∧
        argumentShape selected = true
    · obtain ⟨rfl,rfl⟩ := (by simpa [good] using out :
        Term.app (.tapp f selected) qx = q ∧ substAt 0 selected fr.result = t)
      exact .call (frame_iff.mp hf) ((selects_iff ..).mp hs) (ih hq)
        (inferArg_iff.mp ht) (kind_sound _ good.1)
        ⟨argumentShape_iff.mp good.2,
          selection_origin (frame_iff.mp hf) ((selects_iff ..).mp hs) (inferArg_iff.mp ht)⟩
    · simp [good] at out
  | callback head written body ih =>
    cases possessed : admits atoms ks ctx head <;>
      simp [elaborate, possessed, bind_ok, require_ok] at ok
    obtain ⟨header, hh, op,goal, hp, input,v, hb, out⟩ := ok
    by_cases good : kindOf atoms ks v = some .star ∧ supportedArgument header v = true
    · simp [good, bind_ok, require_ok] at out
      obtain ⟨term, hf, rfl, rfl⟩ := out
      exact .callback (admits_iff.mp possessed) (checkedHeader_iff.mp hh) (prepareCallback_iff.mp hp)
        (ih hb) (kind_sound _ good.1) (supportedArgument_iff.mp good.2) (finish_iff.mp hf)
    · simp [good] at out

theorem elab_complete (h : Elaborates atoms ks ctx expected e q t) :
    elaborate atoms ks ctx expected e = .ok (q, t) := by
  induction h with
  | body b => exact require_ok.mpr ((complete_iff _).mpr b)
  | typeLambda opened kind adopted _ scheme body =>
    simp [elaborate, opens_iff.mpr opened, annotation_iff.mpr kind, adopted_iff.mpr adopted,
      body, schemeOK_iff.mpr scheme, require, Bind.bind, Except.bind]
  | letE kind _ _ init rest =>
    simp [elaborate, annotation_iff.mpr kind, init, rest, Bind.bind, Except.bind]
  | call framed prefixEvidence _ picked kind evidence sub =>
    simp [elaborate, frame_iff.mpr framed, (selects_iff ..).mpr prefixEvidence,
      sub, inferArg_iff.mpr picked, kind_complete kind, argumentShape_iff.mpr evidence.1, require, Bind.bind, Except.bind]
  | callback ah hd op _ kind evidence done sub =>
    simp [elaborate, admits_iff.mpr ah, checkedHeader_iff.mpr hd, prepareCallback_iff.mpr op,
      sub, kind_complete kind, supportedArgument_iff.mpr evidence, finish_iff.mpr done, require, Bind.bind, Except.bind]

theorem elab_iff (e : Expr) : elaborate atoms ks ctx expected e = .ok (q,t) ↔
    Elaborates atoms ks ctx expected e q t := ⟨elab_sound e, elab_complete⟩

private theorem callback_core (a : Admitted atoms ks ctx head) (p : Prepared head header op goal)
    (done : Finished q t op term) (typed : HasType atoms ks (.unit :: ctx) q t)
    (kind : HasKind atoms ks t .star) : HasType atoms ks ctx term t := by
  have thunk := HasType.lam (HasKind.unit (atoms := atoms) (ks := ks)) typed
  cases p with
  | function =>
    cases a with | function staged =>
      cases done
      exact .app (by simpa [callbackScheme, callbackDomain, substAt] using
        (HasType.tapp staged kind (subst_sound 0 t _))) thunk
  | marked _ _ =>
    cases done with | emit same =>
      rw [← same]
      exact Recipe.materialize_typed _ thunk

private theorem accepts_tail {expected : Option Ty} (supplied : Adopted (other ++ expected.toList) header)
    (ok : accepts header t = true) : accepts expected t = true := by
  cases expected with
  | none => rfl
  | some v => simpa [accepts] using anchorsAgree supplied ok v (by simp)

/-- Elaboration preserves the reported type in the ordinary Prime calculus,
    and satisfies any expected type at this boundary. In particular its
    inserted type application uses the actual lexical substitution. -/
theorem Elaborates.prime (h : Elaborates atoms ks ctx expected e q t) :
    HasType atoms ks ctx q t ∧ accepts expected t = true := by
  induction h with
  | body b => exact b.typed
  | typeLambda opened _ adopted _ _ body =>
    refine ⟨.tlam body.1, ?_⟩
    have result := accepts_tail adopted body.2
    cases opened with
    | synth => rfl
    | check => simpa [accepts] using result
  | letE _ _ _ init rest => exact ⟨.letE init.1 rest.1, rest.2⟩
  | @call ks ctx f fr written expected prior arg q u t head seeds _ picked kind _ sub =>
    cases head with
    | selected typed sd sr =>
      obtain ⟨domain, target⟩ := call_agrees sd sr seeds picked sub.2
      exact ⟨.app (.tapp typed kind (subst_sound 0 t _)) (domain ▸ sub.1), target⟩

  | callback admitted supplied prep _ kind _ finish sub =>
    rw [← List.append_assoc] at supplied
    exact ⟨callback_core admitted prep finish sub.1 kind, accepts_tail supplied.1 (prep.keeps sub.2)⟩

/-- When the public stage returns its entire type parameter, an accepted
    check at an exact expected type specializes the callee before its value
    application and returns that type directly. -/
theorem Elaborates.whole_result
    (h : Elaborates atoms ks ctx (some p) (.call f written arg) q t)
    (sig : HasType atoms ks ctx f (.all .star (.binary .arrow d (.bound 0)))) :
    t = p ∧ ∃ x, q = .app (.tapp f p) x := by
  have result : p = t := by simpa [accepts] using h.prime.2
  cases h with
  | call head _ _ _ _ _ =>
    cases head with
    | selected typ _ _ =>
      have same := (infer_complete sig).symm.trans (infer_complete typ)
      cases same
      simp [substAt] at result
      subst p
      exact ⟨rfl, _, rfl⟩

/-- Every occurrence of the selected binder at a product path has the same
    actual type, including occurrences outside the source of the selection. -/
def AllSlots (template actual t : Ty) : Prop :=
  ∀ p : List Side, typeAt template p = some (.bound 0) → typeAt actual p = some t

private theorem slots_subst (raw t : Ty) : AllSlots raw (substAt 0 t raw) t := by
  intro path
  induction path generalizing raw with
  | nil =>
    intro h
    cases h
    rfl
  | cons side path ih =>
    cases raw <;> try (intro h; contradiction)
    rename_i op l r
    cases op <;> try (intro h; contradiction)
    cases side
    · exact ih l
    · exact ih r

/-- A successful ordinary call supplies the selected type at all its
    parameter and result occurrences. When the operand is the source, it
    also has a derivation with no expected type. -/
theorem selection_agreement
    (head : HasType atoms ks ctx f (.all .star (.binary .arrow d r)))
    (ok : elaborate atoms ks ctx expected (.call f written arg) = .ok (out,result)) :
    ∃ t q u, out = .app (.tapp f t) q ∧ HasKind atoms ks t .star ∧ ArgumentShape t ∧
      HasType atoms ks ctx q u ∧
      (written = some t ∨ (∃ a, expected = some a ∧ Supplied r a t) ∨
        (Elaborates atoms ks ctx none arg q u ∧ Supplied d u t)) ∧
      AllSlots d u t ∧ AllSlots r result t ∧ accepts expected result = true := by
  have deriv := (elab_iff _).mp ok
  have core := deriv.prime
  cases deriv with
  | call fr seed operand picked kind evidence =>
    cases fr with
    | selected typed sd sr =>
      cases (infer_complete head).symm.trans (infer_complete typed)
      refine ⟨_, _, _, rfl, kind, evidence.1, operand.prime.1, ?_, ?_, slots_subst _ _, core.2⟩
      · rcases evidence.2 with h | h | ⟨rfl, path⟩
        · exact .inl h
        · exact .inr (.inl h)
        · exact .inr (.inr ⟨operand, path⟩)
      · have app := infer_complete core.1
        simp [infer, infer_complete head, kind_complete kind, substAt, infer_complete operand.prime.1] at app
        rw [app]
        exact slots_subst _ _

end Kio.Surface.Ordinary

import KioSurface.ReturnedStage

namespace Kio.Surface.Ordinary.Visibility

open Kio.Prime

/-- A resolved [T] T → T call with a single pending value argument.
    A missing T means the immediate result is still a goal. -/
def early (written expected : Option Ty) : Option Ty :=
  match written, expected with
  | some t, _ => some t
  | none, some (.all k b) => some (.all k b)
  | none, _ => none

/-- Written macro arguments fix the observation even when the surrounding
    call later specializes the returned value. -/
def header (outer localArg expected independent : Option Ty) : Option Ty :=
  localArg.or ((early outer expected).or independent)

theorem delay (target : Ty) (closed : mono target = true) :
    header none localArg (some target) independent =
    header none localArg none independent := by
  cases target <;> first | rfl | contradiction

theorem whole :
    header none none (some (.all k b)) independent = some (.all k b) := rfl

theorem written :
    header (some t) none expected independent = some t := by
  cases expected <;> rfl

theorem localFirst :
    header outer (some t) expected independent = some t := rfl

def inspect : Program := .inspect (.give .invoke) (.give .invoke)

theorem blocked (closed : mono target = true) :
    prepareMacro (header none none (some target) none) inspect = .error .observation := by
  rw [delay target closed]
  rfl

def scheme : Ty := .all .star (.binary .arrow (.bound 0) (.bound 0))

def invoke (body : Term) : Term := .app (.lam .unit body) .unit
def call (f : Term) (t : Ty) (operand : Term) := Term.app (.tapp f t) operand

structure Trace where
  observed : Ty
  body : Term
  operand : Term
  argument : Ty
  output : Term
  result : Ty

/-- Record the type read before the quotation is built. All three type-only
    stages are inferred from the same unspecialized input in every run. -/
def run (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (f input : Term) (outer localArg expected : Option Ty) : Option Trace := do
  let source ← infer atoms ks (.unit :: ctx) input
  let t ← header outer localArg expected (some source)
  guard (kindOf atoms ks t == some .star && supportedArgument (some t) t)
  let (body, _) ← finishReturned atoms ks input source (some t)
  let (operand, u) ← finishReturned atoms ks (invoke body) t (early outer expected)
  guard (kindOf atoms ks u == some .star && supportedArgument (some u) u)
  let (output, result) ← finishReturned atoms ks (call f u operand) u expected
  return ⟨t, body, operand, u, output, result⟩

theorem reading (t : Ty) :
    prepareMacro (some t) inspect = .ok (⟨.invoke, []⟩, some t) := by
  cases t <;> rfl

private theorem exact_target (h : ReturnedPlacement q source (some t) out result) :
    result = t := by cases h <;> rfl

theorem sound (sig : HasType atoms ks ctx f scheme)
    (ok : run atoms ks ctx f input outer localArg expected = some trace) :
    ∃ source, HasType atoms ks (.unit :: ctx) input source ∧
      header outer localArg expected (some source) = some trace.observed ∧
      Executes (some trace.observed) inspect ⟨.invoke, []⟩ ∧
      ReturnedPlacement input source (some trace.observed) trace.body trace.observed ∧
      ReturnedPlacement (invoke trace.body) trace.observed (early outer expected)
        trace.operand trace.argument ∧
      HasType atoms ks ctx (call f trace.argument trace.operand) trace.argument ∧
      ReturnedPlacement (call f trace.argument trace.operand) trace.argument expected
        trace.output trace.result ∧ HasType atoms ks ctx trace.output trace.result := by
  simp only [run, Bind.bind, Pure.pure, Option.bind_eq_some_iff, Bool.and_eq_true,
    beq_iff_eq, Option.some.injEq] at ok
  obtain ⟨source, found, t, chosen, ⟨⟩, _, ⟨inner, iType⟩, finished,
    ⟨operand, u⟩, middle, ⟨⟩, good, ⟨out, r⟩, last, rfl⟩ := ok
  simp [guard] at good
  have proper := good.1
  have typed := infer_sound input found
  obtain ⟨body, place⟩ := finishReturned_preserves typed finished
  have same := exact_target place
  subst iType
  have invocation : HasType atoms ks ctx (invoke inner) t := .app (.lam .unit body) .unit
  obtain ⟨arg, passage⟩ := finishReturned_preserves invocation middle
  have applied : HasType atoms ks ctx (call f u operand) u :=
    .app (.tapp sig (kind_sound u proper) (.binary .here .here)) arg
  have done := finishReturned_preserves applied last
  exact ⟨source, typed, chosen, (prepareMacro_iff.mp (reading t)).1, place,
    passage, applied, done.2, done.1⟩

private theorem no_move (h : ReturnedPlacement q t (some t) out result) : out = q := by
  cases h with
  | exact => rfl
  | specialize eq m _ _ => rw [eq] at m; contradiction

private theorem must_move (closed : mono target = true)
    (place : ReturnedPlacement q (.all k b) (some target) out result) :
    ∃ arg, out = .tapp q arg ∧ Replaces 0 arg b target ∧
      ∀ other, Replaces 0 other b target → other = arg := by
  cases place with
  | exact => contradiction
  | specialize eq _ inst unique => cases eq; exact ⟨_, rfl, inst, unique⟩

private theorem undetermined (closed : mono t = true) :
    early none (some t) = none := by cases t <;> first | rfl | contradiction

private theorem synth (h : ReturnedPlacement q t none out result) :
    out = q ∧ result = t := by cases h; exact ⟨rfl, rfl⟩

/-- With no written constraints the independently inferred universal reaches
    reflection intact. Specializing the result wraps the completed call. -/
theorem after_call (sig : HasType atoms ks ctx f scheme)
    (poly : HasType atoms ks (.unit :: ctx) input (.all k b))
    (closed : mono target = true)
    (ok : run atoms ks ctx f input none none (some target) = some trace) :
    trace.observed = .all k b ∧ trace.body = input ∧ trace.result = target ∧
    ∃ arg, trace.output = .tapp (call f (.all k b) (invoke input)) arg ∧ Replaces 0 arg b target ∧
      ∀ other, Replaces 0 other b target → other = arg := by
  obtain ⟨source, typed, known, _, inner, mid, _, outer, _⟩ := sound sig ok
  have same := (infer_complete typed).symm.trans (infer_complete poly)
  cases same
  rw [delay target closed] at known
  have visible := (Option.some.inj known).symm
  rw [visible] at inner mid
  rw [undetermined closed] at mid
  have intact := no_move inner
  rw [(synth mid).1, (synth mid).2, intact] at outer
  exact ⟨visible, intact, exact_target outer, must_move closed outer⟩

/-- A written monotype fixes the earlier stage when the macro argument
    is inferred. Neither enclosing application needs specialization. -/
theorem in_callback (sig : HasType atoms ks ctx f scheme)
    (poly : HasType atoms ks (.unit :: ctx) input (.all k b))
    (closed : mono target = true)
    (ok : run atoms ks ctx f input (some target) none (some target) = some trace) :
    trace.observed = target ∧ trace.result = target ∧
    trace.output = call f target (invoke trace.body) ∧
    ∃ arg, trace.body = .tapp input arg ∧ Replaces 0 arg b target ∧
      ∀ other, Replaces 0 other b target → other = arg := by
  obtain ⟨source, typed, known, _, inner, mid, _, outer, _⟩ := sound sig ok
  have same := (infer_complete typed).symm.trans (infer_complete poly)
  cases same
  rw [written] at known
  have visible := (Option.some.inj known).symm
  rw [visible] at inner mid
  simp only [early] at mid
  rw [exact_target mid, no_move mid] at outer
  exact ⟨visible, exact_target outer, no_move outer, must_move closed inner⟩

/-- A written universal at the macro call keeps the callback generic.
    Its invocation must be specialized before the outer operand is passed. -/
theorem between_calls (sig : HasType atoms ks ctx f scheme)
    (poly : HasType atoms ks (.unit :: ctx) input (.all k b))
    (closed : mono target = true)
    (ok : run atoms ks ctx f input (some target) (some (.all k b)) (some target) = some trace) :
    trace.observed = .all k b ∧ trace.body = input ∧ trace.result = target ∧
    trace.output = call f target trace.operand ∧
    ∃ arg, trace.operand = .tapp (invoke input) arg ∧ Replaces 0 arg b target ∧
      ∀ other, Replaces 0 other b target → other = arg := by
  obtain ⟨source, typed, known, _, inner, mid, _, outer, _⟩ := sound sig ok
  have same := (infer_complete typed).symm.trans (infer_complete poly)
  cases same
  rw [localFirst] at known
  have visible := (Option.some.inj known).symm
  rw [visible] at inner mid
  have intact := no_move inner
  rw [intact] at mid
  simp only [early] at mid
  rw [exact_target mid] at outer
  exact ⟨visible, intact, exact_target outer, no_move outer, must_move closed mid⟩

end Kio.Surface.Ordinary.Visibility

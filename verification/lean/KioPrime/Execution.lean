import KioPrime.CompatibleReduction
import KioPrime.Sums

namespace Kio.Prime.Execution

/-- Left-to-right, weak CBV on the explicit term fragment. -/
inductive CBV : Term → Term → Prop where
  | beta : PureValue x → CBV (.app (.lam a b) x) (b.substituteValue x)
  | typeBeta : CBV (.tapp (.tlam k b) a) (b.substituteType 0 a)
  | letValue : PureValue r → CBV (.letE r b) (b.substituteValue r)
  | pairLeft : CBV l l' → CBV (.pair l r) (.pair l' r)
  | pairRight : PureValue l → CBV r r' → CBV (.pair l r) (.pair l r')
  | callee : CBV f f' → CBV (.app f x) (.app f' x)
  | argument : PureValue f → CBV x x' → CBV (.app f x) (.app f x')
  | typeCallee : CBV f f' → CBV (.tapp f a) (.tapp f' a)
  | letRhs : CBV r r' → CBV (.letE r b) (.letE r' b)

theorem CBV.compatible (h : CBV e e') : CompatibleStep e e' := by
  induction h with
  | beta => exact .valueHead .beta
  | typeBeta => exact .typeHead .beta
  | letValue => exact .valueHead .letE
  | pairLeft _ ih => exact .pairLeft ih
  | pairRight _ _ ih => exact .pairRight ih
  | callee _ ih => exact .appCallee ih
  | argument _ _ ih => exact .appArgument ih
  | typeCallee _ ih => exact .tappCallee ih
  | letRhs _ ih => exact .letRhs ih

theorem progress (h : HasType atoms ks ctx e t) :
    ctx = [] → PureValue e ∨ ∃ e', CBV e e' := by
  induction h with
  | var lookup => rintro rfl; simp at lookup
  | unit => exact fun _ => .inl .unit
  | lam => exact fun _ => .inl .lam
  | tlam => exact fun _ => .inl .tlam
  | pair _ _ left right =>
    intro closed
    rcases left closed with l | ⟨_, h⟩
    · rcases right closed with r | ⟨_, h⟩
      · exact .inl (.pair l r)
      · exact .inr ⟨_, .pairRight l h⟩
    · exact .inr ⟨_, .pairLeft h⟩
  | app callee _ left right =>
    intro closed
    rcases left closed with f | ⟨_, h⟩
    · rcases right closed with x | ⟨_, h⟩
      · cases f <;> cases callee
        exact .inr ⟨_, .beta x⟩
      · exact .inr ⟨_, .argument f h⟩
    · exact .inr ⟨_, .callee h⟩
  | tapp callee _ _ left =>
    intro closed
    rcases left closed with f | ⟨_, h⟩
    · cases f <;> cases callee
      exact .inr ⟨_, .typeBeta⟩
    · exact .inr ⟨_, .typeCallee h⟩
  | letE _ _ rhs _ =>
    intro closed
    rcases rhs closed with r | ⟨_, h⟩
    · exact .inr ⟨_, .letValue r⟩
    · exact .inr ⟨_, .letRhs h⟩

inductive Steps (step : α → α → Prop) : α → α → Prop where
  | done : Steps step e e
  | next : step e u → Steps step u v → Steps step e v

/-- Accessibility is the strong-normalization premise for compatible reduction. -/
theorem returnsValue (sn : Acc (fun u v => CompatibleStep v u) e)
    (h : HasType atoms ks [] e t) :
    ∃ v, Steps CBV e v ∧ PureValue v ∧ HasType atoms ks [] v t := by
  induction sn with
  | intro e _ ih =>
    rcases progress h rfl with v | ⟨u, step⟩
    · exact ⟨_, .done, v, h⟩
    · obtain ⟨v, steps, val, typed⟩ := ih u step.compatible (step.compatible.preserves h)
      exact ⟨v, .next step steps, val, typed⟩

theorem noBottomValue (v : PureValue e) : ¬ HasType atoms ks ctx e .bottom := by
  intro h
  cases v <;> cases h

theorem noClosedBottom (sn : Acc (fun u v => CompatibleStep v u) e) :
    ¬ HasType atoms ks [] e .bottom := by
  intro h
  obtain ⟨_, _, val, typed⟩ := returnsValue sn h
  exact noBottomValue val typed

private abbrev arrow := Ty.binary .arrow
private abbrev sum := Ty.binary .sum
private abbrev prod := Ty.binary .product
def loopScheme : Ty := .all .star (.all .star
  (arrow (prod (arrow (.bound 1) (sum (.bound 1) (.bound 0))) (.bound 1)) (.bound 0)))

/-- A resolved reference to the left intrinsic is supplied under the state binder.
    The trial uses the same product-domain and two written type stages as Kio. -/
def loopTrial (implementation leftUnderBinder : Term) : Term :=
  .app (.tapp (.tapp implementation .unit) .bottom)
    (.pair (.lam .unit (Sums.inject leftUnderBinder .unit .bottom (.var 0))) .unit)

theorem loopTrialBottom (impl : HasType atoms ks ctx implementation loopScheme)
    (left : HasType atoms ks (.unit :: ctx) leftUnderBinder (Sums.injectionScheme .left)) :
    HasType atoms ks ctx (loopTrial implementation leftUnderBinder) .bottom := by
  have first := HasType.tapp impl HasKind.unit (subst_sound 0 .unit _)
  have second := HasType.tapp first HasKind.bottom (subst_sound 0 .bottom _)
  have specialized := HasType.tapp left HasKind.unit (subst_sound 0 .unit _)
  have finalLeft := HasType.tapp specialized HasKind.bottom (subst_sound 0 .bottom _)
  exact .app second (.pair (.lam .unit (.app finalLeft (.var rfl))) .unit)

end Kio.Prime.Execution

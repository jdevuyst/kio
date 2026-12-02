import KioPrime.TypeReduction
import KioPrime.ValueReduction

namespace Kio.Prime

/-- The compatible closure of the explicit fragment's three head rules.
    Any term child may step, including abstraction bodies. Type annotations
    and written type arguments are not term positions. -/
inductive CompatibleStep : Term → Term → Prop where
  | valueHead : ValueHeadStep e e' → CompatibleStep e e'
  | typeHead : TypeHeadStep e e' → CompatibleStep e e'
  | pairLeft : CompatibleStep l l' → CompatibleStep (.pair l r) (.pair l' r)
  | pairRight : CompatibleStep r r' → CompatibleStep (.pair l r) (.pair l r')
  | lamBody : CompatibleStep e e' → CompatibleStep (.lam a e) (.lam a e')
  | tlamBody : CompatibleStep e e' → CompatibleStep (.tlam k e) (.tlam k e')
  | appCallee : CompatibleStep f f' → CompatibleStep (.app f x) (.app f' x)
  | appArgument : CompatibleStep x x' → CompatibleStep (.app f x) (.app f x')
  | tappCallee : CompatibleStep f f' → CompatibleStep (.tapp f a) (.tapp f' a)
  | letRhs : CompatibleStep r r' → CompatibleStep (.letE r e) (.letE r' e)
  | letBody : CompatibleStep e e' → CompatibleStep (.letE r e) (.letE r e')

theorem CompatibleStep.preserves (step : CompatibleStep e e')
    (typed : HasType atoms ks ctx e t) : HasType atoms ks ctx e' t := by
  induction step generalizing ks ctx t with
  | valueHead head => exact head.preserves typed
  | typeHead head => exact head.preserves typed
  | pairLeft _ ih =>
    cases typed with
    | pair l r => exact .pair (ih l) r
  | pairRight _ ih =>
    cases typed with
    | pair l r => exact .pair l (ih r)
  | lamBody _ ih =>
    cases typed with
    | lam a body => exact .lam a (ih body)
  | tlamBody _ ih =>
    cases typed with
    | tlam body => exact .tlam (ih body)
  | appCallee _ ih =>
    cases typed with
    | app f x => exact .app (ih f) x
  | appArgument _ ih =>
    cases typed with
    | app f x => exact .app f (ih x)
  | tappCallee _ ih =>
    cases typed with
    | tapp f kind replaces => exact .tapp (ih f) kind replaces
  | letRhs _ ih =>
    cases typed with
    | letE rhs body => exact .letE (ih rhs) body
  | letBody _ ih =>
    cases typed with
    | letE rhs body => exact .letE rhs (ih body)

/-- Values of the pure fragment. Abstraction bodies need not be normal. -/
inductive PureValue : Term → Prop where
  | unit : PureValue .unit
  | pair : PureValue l → PureValue r → PureValue (.pair l r)
  | lam : PureValue (.lam a body)
  | tlam : PureValue (.tlam k body)

/-- In the absence of local value variables and opaque host items, a typed
    term is a pure value or admits a compatible step. Type context and atom
    kinds remain arbitrary because types themselves do not evaluate. -/
theorem HasType.progress (typed : HasType atoms ks ctx e t) :
    ctx = [] → PureValue e ∨ ∃ e', CompatibleStep e e' := by
  induction typed with
  | var lookup =>
    rintro rfl
    simp at lookup
  | unit => exact fun _ => .inl .unit
  | pair _ _ left right =>
    intro closed
    rcases left closed with l | ⟨_, step⟩
    · rcases right closed with r | ⟨_, step⟩
      · exact .inl (.pair l r)
      · exact .inr ⟨_, .pairRight step⟩
    · exact .inr ⟨_, .pairLeft step⟩
  | lam => exact fun _ => .inl .lam
  | tlam => exact fun _ => .inl .tlam
  | app callee _ progress _ =>
    intro closed
    rcases progress closed with value | ⟨_, step⟩
    · cases value <;> cases callee
      exact .inr ⟨_, .valueHead .beta⟩
    · exact .inr ⟨_, .appCallee step⟩
  | tapp callee _ _ progress =>
    intro closed
    rcases progress closed with value | ⟨_, step⟩
    · cases value <;> cases callee
      exact .inr ⟨_, .typeHead .beta⟩
    · exact .inr ⟨_, .tappCallee step⟩
  | letE => exact fun _ => .inr ⟨_, .valueHead .letE⟩

end Kio.Prime

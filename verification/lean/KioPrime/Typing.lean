import KioPrime.Kinding

namespace Kio.Prime

/-- Raw terms for the explicit fragment: variables, Unit, products, term and
    type abstraction and application, and scalar lets. Ill-typed terms are representable. -/
inductive Term where
  | var (index : Nat)
  | unit
  | pair (left right : Term)
  | lam (arg : Ty) (body : Term)
  | tlam (arg : Kind) (body : Term)
  | app (callee argument : Term)
  | tapp (callee : Term) (argument : Ty)
  | letE (rhs body : Term)
  deriving Repr

def infer (atoms : AtomKinds) (kinds : List Kind) (ctx : List Ty) : Term → Option Ty
  | .var i => ctx[i]?
  | .unit => some .unit
  | .pair l r => do
    return .binary .product (← infer atoms kinds ctx l) (← infer atoms kinds ctx r)
  | .lam a body => do
    if (← kindOf atoms kinds a) = .star then
      return .binary .arrow a (← infer atoms kinds (a :: ctx) body)
    else none
  | .tlam k body => do
    return .all k (← infer atoms (k :: kinds) (ctx.map (liftAt 0)) body)
  | .app f x => do
    let .binary .arrow domain result ← infer atoms kinds ctx f | none
    if (← infer atoms kinds ctx x) = domain then some result else none
  | .letE rhs body => do
    let a ← infer atoms kinds ctx rhs
    infer atoms kinds (a :: ctx) body
  | .tapp f arg => do
    let .all k body ← infer atoms kinds ctx f | none
    if (← kindOf atoms kinds arg) = k then some (substAt 0 arg body) else none

inductive HasType (atoms : AtomKinds) : List Kind → List Ty → Term → Ty → Prop where
  | var : ctx[i]? = some t → HasType atoms ks ctx (.var i) t
  | unit : HasType atoms ks ctx .unit .unit
  | pair : HasType atoms ks ctx l a → HasType atoms ks ctx r b →
      HasType atoms ks ctx (.pair l r) (.binary .product a b)
  | lam : HasKind atoms ks a .star → HasType atoms ks (a :: ctx) body b →
      HasType atoms ks ctx (.lam a body) (.binary .arrow a b)
  | tlam : HasType atoms (k :: ks) (ctx.map (liftAt 0)) body t →
      HasType atoms ks ctx (.tlam k body) (.all k t)
  | app : HasType atoms ks ctx f (.binary .arrow a b) → HasType atoms ks ctx x a →
      HasType atoms ks ctx (.app f x) b
  | letE : HasType atoms ks ctx rhs a → HasType atoms ks (a :: ctx) body b →
      HasType atoms ks ctx (.letE rhs body) b
  | tapp : HasType atoms ks ctx f (.all k body) → HasKind atoms ks arg k →
      Replaces 0 arg body t → HasType atoms ks ctx (.tapp f arg) t

theorem infer_complete (h : HasType atoms ks ctx e t) : infer atoms ks ctx e = some t := by
  induction h with
  | var lookup => exact lookup
  | unit => rfl
  | pair _ _ l r => simp [infer, l, r]
  | lam kind _ body => simp [infer, kind_complete kind, body]
  | tlam _ body => simp [infer, body]
  | app _ _ f x => simp [infer, f, x]
  | letE _ _ rhs body => simp [infer, rhs, body]
  | tapp _ kind replaced f => simp [infer, f, kind_complete kind, subst_complete replaced]

theorem infer_sound (e : Term) (h : infer atoms ks ctx e = some t) : HasType atoms ks ctx e t := by
  induction e generalizing ks ctx t with
  | var => exact .var h
  | unit => cases h; exact .unit
  | pair l r il ir =>
    cases hl : infer atoms ks ctx l <;> simp [infer, hl] at h
    cases hr : infer atoms ks ctx r <;> simp [hr] at h
    subst t; exact .pair (il hl) (ir hr)
  | lam a body ih =>
    cases ka : kindOf atoms ks a <;> simp [infer, ka] at h
    rename_i k
    by_cases good : k = .star
    · subst k
      cases hb : infer atoms ks (a :: ctx) body <;> simp [hb] at h
      subst t; exact .lam (kind_sound a ka) (ih hb)
    · simp [good] at h
  | tlam k body ih =>
    cases hb : infer atoms (k :: ks) (ctx.map (liftAt 0)) body <;> simp [infer, hb] at h
    subst t; exact .tlam (ih hb)
  | app f x iff ix =>
    cases hf : infer atoms ks ctx f <;> simp [infer, hf] at h
    rename_i ty
    cases ty <;> try simp at h
    rename_i op a b
    cases op <;> try simp at h
    cases hx : infer atoms ks ctx x <;> simp [hx] at h
    rename_i tx
    by_cases good : tx = a
    · subst tx; try simp at h; subst t; exact .app (iff hf) (ix hx)
    · simp [good] at h
  | letE rhs body ir ib =>
    cases hr : infer atoms ks ctx rhs <;> simp [infer, hr] at h
    exact .letE (ir hr) (ib h)
  | tapp f arg ih =>
    cases hf : infer atoms ks ctx f <;> simp [infer, hf] at h
    rename_i ty
    cases ty <;> try simp at h
    rename_i k body
    cases ka : kindOf atoms ks arg <;> simp [ka] at h
    rename_i actual
    by_cases good : actual = k
    · subst actual; try simp at h; subst t; exact .tapp (ih hf) (kind_sound arg ka) (subst_sound 0 arg body)
    · simp [good] at h

theorem infer_iff (e : Term) : infer atoms ks ctx e = some t ↔ HasType atoms ks ctx e t :=
  ⟨infer_sound e, infer_complete⟩

/-- Every value binder carries a proper type in the current kind context. -/
def WellKindedContext (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) : Prop :=
  ∀ t ∈ ctx, HasKind atoms ks t .star

private theorem WellKindedContext.extend (context : WellKindedContext atoms ks ctx)
    (kind : HasKind atoms ks a .star) : WellKindedContext atoms ks (a :: ctx) := by
  intro t member
  rcases List.mem_cons.mp member with rfl | inContext
  · exact kind
  · exact context t inContext

private theorem WellKindedContext.lift (context : WellKindedContext atoms ks ctx) :
    WellKindedContext atoms (k :: ks) (ctx.map (liftAt 0)) := by
  intro t member
  obtain ⟨original, inContext, rfl⟩ := List.mem_map.mp member
  exact weaken_kind [] ks k original (context original inContext)

/-- The result of an explicit term is a proper type under a well-kinded
    lexical value context. The variable rule relies on this premise. -/
theorem HasType.result_kind (typed : HasType atoms ks ctx e t) :
    WellKindedContext atoms ks ctx → HasKind atoms ks t .star := by
  induction typed with
  | var lookup =>
    intro context
    exact context _ (List.mem_of_getElem? lookup)
  | unit => exact fun _ => .unit
  | pair _ _ left right => exact fun context => .binary (left context) (right context) .product
  | lam kind _ body => exact fun context => .binary kind (body (context.extend kind)) .arrow
  | tlam _ body => exact fun context => .all (body context.lift)
  | app _ _ callee _ =>
    intro context
    have kind := callee context
    cases kind with
    | binary _ result form => cases form; exact result
  | letE _ _ rhs body => exact fun context => body (context.extend (rhs context))
  | tapp _ argument replaced callee =>
    intro context
    have kind := callee context
    cases kind with
    | all body =>
      rw [← subst_complete replaced]
      exact subst_kind [] _ _ _ _ body argument

end Kio.Prime

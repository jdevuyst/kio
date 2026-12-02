import KioPrime.Typing
import KioPrime.TypeSubstitution

namespace Kio.Prime

/-- Remove a kind binder and substitute its argument through a term. Value
    references keep their indices because this operation removes no value slot. -/
def Term.substituteType (slot : Nat) (arg : Ty) : Term → Term
  | .var i => .var i
  | .unit => .unit
  | .pair l r => .pair (l.substituteType slot arg) (r.substituteType slot arg)
  | .lam a body => .lam (substAt slot arg a) (body.substituteType slot arg)
  | .tlam k body => .tlam k (body.substituteType (slot + 1) (liftAt 0 arg))
  | .app f x => .app (f.substituteType slot arg) (x.substituteType slot arg)
  | .tapp f a => .tapp (f.substituteType slot arg) (substAt slot arg a)
  | .letE rhs body => .letE (rhs.substituteType slot arg) (body.substituteType slot arg)

/-- Instantiating a kind binder preserves the derivation after the same
    substitution in all contextual value types and the result type. -/
theorem HasType.substituteType (h : HasType atoms ks ctx e t) (pre post : List Kind)
    (binder : Kind) (arg : Ty) (split : ks = pre ++ binder :: post)
    (kind : HasKind atoms (pre ++ post) arg binder) :
    HasType atoms (pre ++ post) (ctx.map (substAt pre.length arg))
      (e.substituteType pre.length arg) (substAt pre.length arg t) := by
  induction h generalizing pre post binder arg with
  | var lookup => exact .var (by simp [List.getElem?_map, lookup])
  | unit => exact .unit
  | pair _ _ left right =>
    exact .pair (left pre post binder arg split kind) (right pre post binder arg split kind)
  | lam domain _ body =>
    rw [split] at domain
    exact .lam (subst_kind pre post binder _ arg domain kind) (body pre post binder arg split kind)
  | @tlam k ks body result ctx _ ih =>
    have lifted := weaken_kind [] (pre ++ post) k arg kind
    have typed := ih (k :: pre) post binder (liftAt 0 arg) (congrArg (List.cons k) split) lifted
    have contexts : (ctx.map (liftAt 0)).map (substAt (pre.length+1) (liftAt 0 arg)) =
        (ctx.map (substAt pre.length arg)).map (liftAt 0) := by
      simp only [List.map_map]
      congr 1
      funext a
      exact (lift_subst_before a pre.length 0 arg (Nat.zero_le _)).symm
    change HasType atoms (k :: (pre ++ post))
      ((ctx.map (liftAt 0)).map (substAt (pre.length+1) (liftAt 0 arg)))
      (body.substituteType (pre.length+1) (liftAt 0 arg))
      (substAt (pre.length+1) (liftAt 0 arg) result) at typed
    rw [contexts] at typed
    exact .tlam typed
  | app _ _ f x =>
    exact .app (f pre post binder arg split kind) (x pre post binder arg split kind)
  | letE _ _ rhs body =>
    exact .letE (rhs pre post binder arg split kind) (body pre post binder arg split kind)
  | tapp _ argument replaced f =>
    rw [split] at argument
    have typed := HasType.tapp (f pre post binder arg split kind)
      (subst_kind pre post binder _ arg argument kind) (subst_sound 0 _ _)
    simpa only [Term.substituteType, ← subst_complete replaced,
      subst_commute _ 0 _ _ _ (Nat.zero_le _)] using typed

/-- A type application to a type abstraction consumes one kind binder. -/
inductive TypeHeadStep : Term → Term → Prop where
  | beta : TypeHeadStep (.tapp (.tlam k body) arg) (body.substituteType 0 arg)

theorem TypeHeadStep.preserves (step : TypeHeadStep e e') (typed : HasType atoms ks ctx e t) :
    HasType atoms ks ctx e' t := by
  cases step with
  | beta =>
    cases typed with
    | tapp callee arg replaced =>
      cases callee with
      | tlam body =>
        have result := body.substituteType [] _ _ _ rfl arg
        simpa [List.map_map, Function.comp_def, subst_lift, ← subst_complete replaced] using result

end Kio.Prime

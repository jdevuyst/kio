import KioPrime.Typing
import KioPrime.TypeSubstitution

namespace Kio.Prime

/-- Insert one type binder in the ambient kind context of a term. -/
def Term.liftType (cutoff : Nat) : Term → Term
  | .var i => .var i
  | .unit => .unit
  | .pair l r => .pair (l.liftType cutoff) (r.liftType cutoff)
  | .lam a body => .lam (liftAt cutoff a) (body.liftType cutoff)
  | .tlam k body => .tlam k (body.liftType (cutoff+1))
  | .app f x => .app (f.liftType cutoff) (x.liftType cutoff)
  | .tapp f a => .tapp (f.liftType cutoff) (liftAt cutoff a)
  | .letE rhs body => .letE (rhs.liftType cutoff) (body.liftType cutoff)

/-- Type-context weakening acts on the term, its result and every contextual
    value type. The insertion depth varies under nested type abstractions. -/
theorem HasType.weakenType (h : HasType atoms ks ctx e t) (pre post : List Kind)
    (extra : Kind) (split : ks = pre ++ post) :
    HasType atoms (pre ++ extra :: post) (ctx.map (liftAt pre.length))
      (e.liftType pre.length) (liftAt pre.length t) := by
  induction h generalizing pre post with
  | var lookup => exact .var (by simp [List.getElem?_map, lookup])
  | unit => exact .unit
  | pair _ _ left right => exact .pair (left pre post split) (right pre post split)
  | lam kind _ body =>
    rw [split] at kind
    exact .lam (weaken_kind pre post extra _ kind) (body pre post split)
  | @tlam k ks body result ctx _ ih =>
    have lifted := ih (k :: pre) post (congrArg (List.cons k) split)
    have contexts : (ctx.map (liftAt 0)).map (liftAt (pre.length+1)) =
        (ctx.map (liftAt pre.length)).map (liftAt 0) := by
      simp only [List.map_map]
      congr 1
      funext a
      exact (lift_commute a 0 pre.length (Nat.zero_le _)).symm
    change HasType atoms (k :: (pre ++ extra :: post))
      ((ctx.map (liftAt 0)).map (liftAt (pre.length+1)))
      (body.liftType (pre.length+1)) (liftAt (pre.length+1) result) at lifted
    rw [contexts] at lifted
    exact .tlam lifted
  | app _ _ f x => exact .app (f pre post split) (x pre post split)
  | letE _ _ rhs body => exact .letE (rhs pre post split) (body pre post split)
  | tapp _ kind replaced f =>
    rw [split] at kind
    have typed := HasType.tapp (f pre post split) (weaken_kind pre post extra _ kind)
      (subst_sound 0 (liftAt pre.length _) _)
    simpa only [Term.liftType, ← subst_complete replaced, lift_subst _ 0 _ _ (Nat.zero_le _)]
      using typed

private def underValue (rename : Nat → Nat) : Nat → Nat
  | 0 => 0
  | i+1 => rename i + 1

/-- Rename free value references, keeping bound references in place. -/
def Term.renameValue (rename : Nat → Nat) : Term → Term
  | .var i => .var (rename i)
  | .unit => .unit
  | .pair l r => .pair (l.renameValue rename) (r.renameValue rename)
  | .lam a body => .lam a (body.renameValue (underValue rename))
  | .tlam k body => .tlam k (body.renameValue rename)
  | .app f x => .app (f.renameValue rename) (x.renameValue rename)
  | .tapp f a => .tapp (f.renameValue rename) a
  | .letE rhs body => .letE (rhs.renameValue rename) (body.renameValue (underValue rename))

private theorem rename_underValue {src dst : List Ty} {rename : Nat → Nat}
    (ok : ∀ i t, src[i]? = some t → dst[rename i]? = some t) (a : Ty) :
    ∀ i t, (a :: src)[i]? = some t → (a :: dst)[underValue rename i]? = some t := by
  intro i t lookup
  cases i with
  | zero => exact lookup
  | succ i => exact ok i t lookup

private theorem HasType.renameValue (h : HasType atoms ks src e t) (rename : Nat → Nat)
    (ok : ∀ i t, src[i]? = some t → dst[rename i]? = some t) :
    HasType atoms ks dst (e.renameValue rename) t := by
  induction h generalizing dst rename with
  | var lookup => exact .var (ok _ _ lookup)
  | unit => exact .unit
  | pair _ _ left right => exact .pair (left rename ok) (right rename ok)
  | lam kind _ body => exact .lam kind (body _ (rename_underValue ok _))
  | @tlam _ _ _ _ src _ body =>
    apply HasType.tlam (body rename ?_)
    intro i t lookup
    simp only [List.getElem?_map] at lookup ⊢
    cases found : src[i]? with
    | none => simp [found] at lookup
    | some original => simpa [found, ok i original found] using lookup
  | app _ _ f x => exact .app (f rename ok) (x rename ok)
  | letE _ _ rhs body => exact .letE (rhs rename ok) (body _ (rename_underValue ok _))
  | tapp _ kind replaced f => exact .tapp (f rename ok) kind replaced

private def underValueBinder (replace : Nat → Term) : Nat → Term
  | 0 => .var 0
  | i+1 => (replace i).renameValue Nat.succ

/-- Simultaneously replace the free value references of a term. The supplied
    terms move under both sorts of binders without capturing references. -/
def Term.substituteValues (replace : Nat → Term) : Term → Term
  | .var i => replace i
  | .unit => .unit
  | .pair l r => .pair (l.substituteValues replace) (r.substituteValues replace)
  | .lam a body => .lam a (body.substituteValues (underValueBinder replace))
  | .tlam k body => .tlam k (body.substituteValues (fun i => (replace i).liftType 0))
  | .app f x => .app (f.substituteValues replace) (x.substituteValues replace)
  | .tapp f a => .tapp (f.substituteValues replace) a
  | .letE rhs body => .letE (rhs.substituteValues replace)
      (body.substituteValues (underValueBinder replace))

private theorem substitute_underValue {src dst : List Ty} {replace : Nat → Term}
    (ok : ∀ i t, src[i]? = some t → HasType atoms ks dst (replace i) t) (a : Ty) :
    ∀ i t, (a :: src)[i]? = some t → HasType atoms ks (a :: dst) (underValueBinder replace i) t := by
  intro i t lookup
  cases i with
  | zero => exact .var lookup
  | succ i => exact (ok i t lookup).renameValue Nat.succ (fun _ _ found => found)

/-- Substitution preserves a typing derivation when each supplied term has
    the type of the corresponding free value reference. -/
theorem HasType.substituteValues (h : HasType atoms ks src e t) (replace : Nat → Term)
    (ok : ∀ i t, src[i]? = some t → HasType atoms ks dst (replace i) t) :
    HasType atoms ks dst (e.substituteValues replace) t := by
  induction h generalizing dst replace with
  | var lookup => exact ok _ _ lookup
  | unit => exact .unit
  | pair _ _ left right => exact .pair (left replace ok) (right replace ok)
  | lam kind _ body => exact .lam kind (body _ (substitute_underValue ok _))
  | @tlam _ _ _ _ src _ body =>
    apply HasType.tlam (body _ ?_)
    intro i t lookup
    simp only [List.getElem?_map] at lookup
    cases found : src[i]? with
    | none => simp [found] at lookup
    | some original =>
      have equality : liftAt 0 original = t := by simpa [found] using lookup
      subst t
      exact (ok i original found).weakenType [] _ _ rfl
  | app _ _ f x => exact .app (f replace ok) (x replace ok)
  | letE _ _ rhs body => exact .letE (rhs replace ok) (body _ (substitute_underValue ok _))
  | tapp _ kind replaced f => exact .tapp (f replace ok) kind replaced

private def replaceHead (argument : Term) : Nat → Term
  | 0 => argument
  | i+1 => .var i

/-- Eliminate the nearest free value slot. This is the contractum used by
    value application to a lambda and by scalar let. -/
def Term.substituteValue (body argument : Term) : Term := body.substituteValues (replaceHead argument)

theorem HasType.substituteValue (body : HasType atoms ks (a :: ctx) e t)
    (argument : HasType atoms ks ctx arg a) :
    HasType atoms ks ctx (e.substituteValue arg) t := by
  apply body.substituteValues
  intro i ty lookup
  cases i with
  | zero =>
    have equality : a = ty := by simpa using lookup
    exact equality ▸ argument
  | succ i => exact .var lookup

/-- These head steps are part of compatible core reduction. Under
    call-by-value evaluation only the value-ready instances are selected. -/
inductive ValueHeadStep : Term → Term → Prop where
  | beta : ValueHeadStep (.app (.lam a body) arg) (body.substituteValue arg)
  | letE : ValueHeadStep (.letE rhs body) (body.substituteValue rhs)

theorem ValueHeadStep.preserves (step : ValueHeadStep e e') (typed : HasType atoms ks ctx e t) :
    HasType atoms ks ctx e' t := by
  cases step with
  | beta =>
    cases typed with
    | app callee arg =>
      cases callee with
      | lam _ body => exact body.substituteValue arg
  | letE =>
    cases typed with
    | letE rhs body => exact body.substituteValue rhs

end Kio.Prime

import KioPrime.Types

namespace Kio.Prime

/-- Kinds of free atoms are fixed by the caller. Bound variables and term
    variables each have a separate nearest-binder-first context. -/
abbrev AtomKinds := Nat → Option Kind

def combineKinds : Form → Kind → Kind → Option Kind
  | .apply, .constructor k, .star => some k
  | .arrow, .star, .star | .product, .star, .star | .sum, .star, .star => some .star
  | _, _, _ => none

inductive Forms : Form → Kind → Kind → Kind → Prop where
  | arrow : Forms .arrow .star .star .star
  | product : Forms .product .star .star .star
  | sum : Forms .sum .star .star .star
  | apply : Forms .apply (.constructor k) .star k

theorem forms_iff (op left right result) :
    combineKinds op left right = some result ↔ Forms op left right result := by
  constructor
  · intro h
    cases op <;> cases left <;> cases right <;> simp [combineKinds] at h <;> subst result <;> constructor
  · intro rule; cases rule <;> rfl

def kindOf (atoms : AtomKinds) (ctx : List Kind) : Ty → Option Kind
  | .unit | .bottom => some .star
  | .bound i => ctx[i]?
  | .atom a => atoms a
  | .all k t => do
    if (← kindOf atoms (k :: ctx) t) = .star then some .star else none
  | .binary op l r => do
    combineKinds op (← kindOf atoms ctx l) (← kindOf atoms ctx r)

inductive HasKind (atoms : AtomKinds) : List Kind → Ty → Kind → Prop where
  | unit : HasKind atoms ks .unit .star
  | bottom : HasKind atoms ks .bottom .star
  | bound : ks[i]? = some k → HasKind atoms ks (.bound i) k
  | atom : atoms a = some k → HasKind atoms ks (.atom a) k
  | all : HasKind atoms (k :: ks) t .star → HasKind atoms ks (.all k t) .star
  | binary : HasKind atoms ks l kl → HasKind atoms ks r kr → Forms op kl kr k →
      HasKind atoms ks (.binary op l r) k

theorem kind_complete (h : HasKind atoms ks t k) : kindOf atoms ks t = some k := by
  induction h with
  | unit | bottom => rfl
  | bound lookup | atom lookup => exact lookup
  | all _ body => simp [kindOf, body]
  | binary _ _ form l r => simpa [kindOf, l, r] using (forms_iff _ _ _ _).2 form

theorem kind_sound (t : Ty) (h : kindOf atoms ks t = some k) : HasKind atoms ks t k := by
  induction t generalizing ks k with
  | unit => cases h; exact .unit
  | bottom => cases h; exact .bottom
  | bound => exact .bound h
  | atom => exact .atom h
  | all binder body ih =>
    cases kb : kindOf atoms (binder :: ks) body <;> simp [kindOf, kb] at h
    rename_i actual
    cases actual <;> simp at h
    subst k; exact .all (ih kb)
  | binary op l r il ir =>
    cases kl : kindOf atoms ks l <;> simp [kindOf, kl] at h
    cases kr : kindOf atoms ks r <;> simp [kr] at h
    exact .binary (il kl) (ir kr) ((forms_iff _ _ _ _).1 h)

/-- Inserting a binder after `pre` shifts precisely the outer references. -/
private theorem lookup_insert (pre post : List Kind) (k : Kind) (i : Nat) :
    (pre ++ k :: post)[if i < pre.length then i else i+1]? = (pre ++ post)[i]? := by
  induction pre generalizing i with
  | nil => simp
  | cons hd tl ih =>
    cases i with
    | zero => simp
    | succ i =>
      by_cases inside : i < tl.length <;>
        simpa [inside] using ih i

theorem weaken_kind (pre post : List Kind) (extra : Kind) (t : Ty)
    (ht : HasKind atoms (pre ++ post) t k) :
    HasKind atoms (pre ++ extra :: post) (liftAt pre.length t) k := by
  induction t generalizing pre k with
  | unit => cases ht; exact .unit
  | bottom => cases ht; exact .bottom
  | atom => cases ht with | atom h => exact .atom h
  | bound i =>
    cases ht with
    | bound h =>
      have lookup := (lookup_insert pre post extra i).trans h
      by_cases near : i < pre.length
      · simpa [liftAt, near] using (HasKind.bound (atoms := atoms) lookup)
      · simpa [liftAt, near] using (HasKind.bound (atoms := atoms) lookup)
  | binary op l r il ir =>
    cases ht with
    | binary hl hr op => exact .binary (il pre hl) (ir pre hr) op
  | all binder body ih =>
    cases ht with
    | all h => exact .all (ih (binder :: pre) h)

/-- Substitution preserves kind, including under any prefix of remaining
    binders. The argument belongs to the caller's context after removal. -/
theorem subst_kind (pre post : List Kind) (binder : Kind) (t arg : Ty)
    (ht : HasKind atoms (pre ++ binder :: post) t k)
    (ha : HasKind atoms (pre ++ post) arg binder) :
    HasKind atoms (pre ++ post) (substAt pre.length arg t) k := by
  induction t generalizing pre arg k with
  | unit => cases ht; exact .unit
  | bottom => cases ht; exact .bottom
  | atom => cases ht with | atom h => exact .atom h
  | bound i =>
    cases ht with
    | bound h =>
      by_cases selected : i = pre.length
      · subst i
        have same : binder = k := by simpa using h
        subst k; simpa [substAt] using ha
      · by_cases far : pre.length < i
        · have outside : ¬ i-1 < pre.length := by omega
          have succ : i-1+1 = i := by omega
          have lookup := lookup_insert pre post binder (i-1)
          simp [outside, succ] at lookup
          simpa [substAt, selected, far] using
            (HasKind.bound (atoms := atoms) (lookup.symm.trans h))
        · have near : i < pre.length := by omega
          have lookup := lookup_insert pre post binder i
          simp [near] at lookup
          simpa [substAt, selected, far] using
            (HasKind.bound (atoms := atoms) (lookup.symm.trans h))
  | binary op l r il ir =>
    cases ht with
    | binary hl hr form => exact .binary (il pre arg hl ha) (ir pre arg hr ha) form
  | all inner body ih =>
    cases ht with
    | all h =>
      have lifted := weaken_kind [] (pre ++ post) inner arg ha
      exact .all (ih (inner :: pre) (liftAt 0 arg) h lifted)

/-- A scheme's leading universal run ends in a function. Its result need not
    use the quantified type. -/
inductive FunctionTail : Ty → Prop where
  | arrow : FunctionTail (.binary .arrow a b)
  | nested : FunctionTail t → FunctionTail (.all k t)

def functionTail : Ty → Bool
  | .binary .arrow _ _ => true
  | .all _ t => functionTail t
  | _ => false

private theorem functionTail_iff (t : Ty) : functionTail t = true ↔ FunctionTail t := by
  constructor
  · intro ok
    induction t with
    | all k body ih => exact .nested (ih ok)
    | binary form a b => cases form <;> first | exact .arrow | cases ok
    | _ => cases ok
  · intro tail
    induction tail with
    | arrow => rfl
    | nested _ ih => exact ih

def schemeOK : Kind → Ty → Bool
  | .star, _ => true
  | .constructor _, t => functionTail t

theorem schemeOK_iff : schemeOK k t = true ↔ (k ≠ .star → FunctionTail t) := by
  cases k <;> simp [schemeOK, functionTail_iff]

/-- Every embedded higher-kinded universal in a resolved type has a complete
    function tail. Ordinary kinding is a separate premise. -/
def AdmissibleSchemes : Ty → Prop
  | .binary _ l r => AdmissibleSchemes l ∧ AdmissibleSchemes r
  | .all k t => (k ≠ .star → FunctionTail t) ∧ AdmissibleSchemes t
  | _ => True

def admissibleSchemes : Ty → Bool
  | .binary _ l r => admissibleSchemes l && admissibleSchemes r
  | .all k t => schemeOK k t && admissibleSchemes t
  | _ => true

theorem admissibleSchemes_iff (t : Ty) : admissibleSchemes t = true ↔ AdmissibleSchemes t := by
  induction t with
  | binary _ _ _ l r => simp [admissibleSchemes, AdmissibleSchemes, l, r]
  | all _ _ body => simp [admissibleSchemes, AdmissibleSchemes, schemeOK_iff, body]
  | _ => simp [admissibleSchemes, AdmissibleSchemes]

end Kio.Prime

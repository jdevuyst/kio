namespace Kio.Prime

/-- Kio kinds are finite arities. Every constructor consumes a proper type. -/
inductive Kind where
  | star
  | constructor (result : Kind)
  deriving DecidableEq, Repr

inductive Form where
  | arrow | product | sum | apply
  deriving DecidableEq, Repr

/-- A bound index counts intervening binders, starting at zero. Free atoms
    identify ambient types independently of how any local binder is spelled. -/
inductive Ty where
  | unit | bottom
  | bound (index : Nat)
  | atom (name : Nat)
  | binary (op : Form) (left right : Ty)
  | all (kind : Kind) (body : Ty)
  deriving DecidableEq, Repr

def liftAt (cutoff : Nat) : Ty → Ty
  | .unit => .unit
  | .bottom => .bottom
  | .bound i => if i < cutoff then .bound i else .bound (i+1)
  | .atom a => .atom a
  | .binary op l r => .binary op (liftAt cutoff l) (liftAt cutoff r)
  | .all k body => .all k (liftAt (cutoff+1) body)

/-- Instantiate one binder and remove that slot from the enclosing context. -/
def substAt (slot : Nat) (arg : Ty) : Ty → Ty
  | .unit => .unit
  | .bottom => .bottom
  | .atom a => .atom a
  | .bound i =>
    if i = slot then arg else if slot < i then .bound (i-1) else .bound i
  | .binary op l r => .binary op (substAt slot arg l) (substAt slot arg r)
  | .all k body => .all k (substAt (slot+1) (liftAt 0 arg) body)

/-- Structural substitution judgment. The three variable rules distinguish the
    selected binder, nearer binders, and outer references whose index falls. -/
inductive Replaces : Nat → Ty → Ty → Ty → Prop where
  | unit : Replaces s a .unit .unit
  | bottom : Replaces s a .bottom .bottom
  | atom : Replaces s a (.atom n) (.atom n)
  | here : Replaces s a (.bound s) a
  | inner (near : i < s) : Replaces s a (.bound i) (.bound i)
  | outer (far : s < i) : Replaces s a (.bound i) (.bound (i-1))
  | binary : Replaces s a l l' → Replaces s a r r' →
      Replaces s a (.binary op l r) (.binary op l' r')
  | all : Replaces (s+1) (liftAt 0 a) t t' → Replaces s a (.all k t) (.all k t')

theorem subst_sound (s : Nat) (a t : Ty) : Replaces s a t (substAt s a t) := by
  induction t generalizing s a with
  | unit => exact .unit
  | bottom => exact .bottom
  | atom => exact .atom
  | bound i =>
    by_cases same : i = s
    · subst i; simpa [substAt] using (Replaces.here (s := s) (a := a))
    · by_cases far : s < i
      · simpa [substAt, same, far] using (Replaces.outer (a := a) far)
      · have near : i < s := by omega
        simpa [substAt, same, far] using (Replaces.inner (a := a) near)
  | binary op l r left right => exact .binary (left s a) (right s a)
  | all k t ih => exact .all (ih (s+1) (liftAt 0 a))

theorem subst_complete (deriv : Replaces s a t u) : substAt s a t = u := by
  induction deriv with
  | unit | bottom | atom => rfl
  | here => simp [substAt]
  | inner near => simp [substAt, Nat.ne_of_lt near, Nat.not_lt_of_ge (Nat.le_of_lt near)]
  | outer far => simp [substAt, Nat.ne_of_gt far, far]
  | binary _ _ left right => simp only [substAt, left, right]
  | all _ body => simp only [substAt, body]

def applyOne : Ty → Ty → Option Ty
  | .all _ body, arg => some (substAt 0 arg body)
  | _, _ => none

/-- One bracket consumes one universal. Supplying no more brackets returns the
    complete residual, including every untouched binder and value layer. -/
def specialize (scheme : Ty) : List Ty → Option Ty
  | [] => some scheme
  | arg :: args => (applyOne scheme arg).bind (fun t => specialize t args)

inductive Specializes : Ty → List Ty → Ty → Prop where
  | done : Specializes t [] t
  | bracket : Replaces 0 arg body mid → Specializes mid args result →
      Specializes (.all k body) (arg :: args) result

theorem specialize_iff (scheme : Ty) (args : List Ty) (result : Ty) :
    specialize scheme args = some result ↔ Specializes scheme args result := by
  constructor
  · intro eqn
    induction args generalizing scheme with
    | nil =>
      simp only [specialize, Option.some.injEq] at eqn
      exact eqn ▸ Specializes.done
    | cons arg args ih =>
      cases scheme <;> simp [specialize, applyOne] at eqn
      exact .bracket (subst_sound 0 arg _) (ih _ eqn)
  · intro deriv
    induction deriv with
    | done => rfl
    | bracket replaced _ ih => simpa [specialize, applyOne, subst_complete replaced] using ih

def Free (a : Nat) : Ty → Prop
  | .atom n => a = n
  | .unit | .bottom | .bound _ => False
  | .binary _ l r => Free a l ∨ Free a r
  | .all _ t => Free a t

def Uses (s : Nat) : Ty → Prop
  | .bound i => i = s
  | .unit | .bottom | .atom _ => False
  | .binary _ l r => Uses s l ∨ Uses s r
  | .all _ t => Uses (s+1) t

theorem free_lift (a s : Nat) (t : Ty) : Free a (liftAt s t) ↔ Free a t := by
  induction t generalizing s with
  | unit | bottom | atom => rfl
  | bound i => by_cases h : i < s <;> simp [liftAt, Free, h]
  | binary _ _ _ l r => simp only [liftAt, Free, l, r]
  | all _ _ ih => exact ih (s+1)

private theorem support_union {A B C D E : Prop} :
    ((A ∨ C ∧ E) ∨ (B ∨ D ∧ E)) ↔ ((A ∨ B) ∨ (C ∨ D) ∧ E) := by
  constructor
  · intro h
    rcases h with (ha | ⟨hc, he⟩) | (hb | ⟨hd, he⟩)
    · exact Or.inl (Or.inl ha)
    · exact Or.inr ⟨Or.inl hc, he⟩
    · exact Or.inl (Or.inr hb)
    · exact Or.inr ⟨Or.inr hd, he⟩
  · intro h
    rcases h with (ha | hb) | ⟨hc | hd, he⟩
    · exact Or.inl (Or.inl ha)
    · exact Or.inr (Or.inl hb)
    · exact Or.inl (Or.inr ⟨hc, he⟩)
    · exact Or.inr (Or.inr ⟨hd, he⟩)

theorem free_replaced (a : Nat) (deriv : Replaces s arg t u) :
    Free a u ↔ Free a t ∨ (Uses s t ∧ Free a arg) := by
  induction deriv with
  | unit | bottom | atom | here => simp [Free, Uses]
  | inner near => simp [Free, Uses, Nat.ne_of_lt near]
  | outer far => simp [Free, Uses, Nat.ne_of_gt far]
  | binary _ _ l r => simp only [Free, Uses, l, r]; exact support_union
  | all _ ih => simpa only [Free, Uses, free_lift] using ih

end Kio.Prime

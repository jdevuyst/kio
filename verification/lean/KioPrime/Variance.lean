import Std

namespace Kio.Prime.Positivity

inductive Sign where | pos | neg
  deriving DecidableEq, Repr

def Sign.times : Sign → Sign → Sign
  | .pos, s => s
  | .neg, .pos => .neg
  | .neg, .neg => .pos

private theorem existsSign {P : Sign → Prop} : (∃ s, P s) ↔ P .pos ∨ P .neg :=
  ⟨fun ⟨s, h⟩ => by cases s <;> simp_all, fun h =>
    h.elim (fun p => ⟨_, p⟩) (fun p => ⟨_, p⟩)⟩

inductive Variance where | unused | pos | neg | inv
  deriving DecidableEq, Repr

def admits : Variance → Sign → Bool
  | .unused, _ => false
  | .pos, .pos | .neg, .neg | .inv, _ => true
  | _, _ => false

def join : Variance → Variance → Variance
  | .unused, b | b, .unused => b
  | .pos, .pos => .pos
  | .neg, .neg => .neg
  | _, _ => .inv

def compose : Variance → Variance → Variance
  | .unused, _ | _, .unused => .unused
  | .pos, b => b
  | .neg, .pos => .neg
  | .neg, .neg => .pos
  | _, _ => .inv

def positive : Variance → Bool
  | .unused | .pos => true
  | .neg | .inv => false

theorem compose_iff (a b : Variance) (s : Sign) :
    admits (compose a b) s = true ↔
      ∃ l r, admits a l = true ∧ admits b r = true ∧ l.times r = s := by
  cases a <;> cases b <;> cases s <;> simp [existsSign, admits, compose, Sign.times]

theorem join_iff (a b : Variance) (s : Sign) :
    admits (join a b) s = true ↔ admits a s = true ∨ admits b s = true := by
  cases a <;> cases b <;> cases s <;> decide

theorem positive_iff (v : Variance) : positive v = true ↔ ¬ admits v .neg = true := by
  cases v <;> decide

private theorem positive_join (a b : Variance) :
    positive (join a b) = (positive a && positive b) := by cases a <;> cases b <;> rfl
private theorem compose_join (a b c : Variance) :
    compose a (join b c) = join (compose a b) (compose a c) := by
  cases a <;> cases b <;> cases c <;> rfl
private theorem compose_assoc (a b c : Variance) :
    compose (compose a b) c = compose a (compose b c) := by
  cases a <;> cases b <;> cases c <;> rfl

/-- A finite payload after alias unfolding and resolution. A member names one
    of the recursive families being varied. Operator slots describe the two
    operand positions. Unary positions use a constant for the other operand. -/
inductive Payload (Member Op : Type) where
  | fixed (id : Nat)
  | member (id : Member)
  | node (op : Op) (left right : Payload Member Op)

abbrev Slots (Op : Type) := Op → Variance × Variance

def infer (slots : Slots Op) : Payload Member Op → Variance
  | .fixed _ => .unused
  | .member _ => .pos
  | .node op l r => join (compose (slots op).1 (infer slots l))
                           (compose (slots op).2 (infer slots r))

/-- A path to one particular member, with a sign chosen at each slot. -/
inductive Occurs (slots : Slots Op) (i : Member) : Payload Member Op → Sign → Prop where
  | here : Occurs slots i (.member i) .pos
  | left : admits (slots op).1 a = true → Occurs slots i l b →
      Occurs slots i (.node op l r) (a.times b)
  | right : admits (slots op).2 a = true → Occurs slots i r b →
      Occurs slots i (.node op l r) (a.times b)

theorem infer_iff (slots : Slots Op) (e : Payload Member Op) (s : Sign) :
    admits (infer slots e) s = true ↔ ∃ i, Occurs slots i e s := by
  induction e generalizing s with
  | fixed =>
    constructor
    · intro h; cases s <;> cases h
    · rintro ⟨_, h⟩; cases h
  | member i =>
    constructor
    · intro h; cases s with
      | pos => exact ⟨i, .here⟩
      | neg => cases h
    · rintro ⟨_, h⟩; cases h; rfl
  | node op l r hl hr =>
    simp only [infer, join_iff, compose_iff, hl, hr]
    constructor
    · rintro (⟨a, b, ha, ⟨i, hb⟩, rfl⟩ | ⟨a, b, ha, ⟨i, hb⟩, rfl⟩)
      · exact ⟨i, .left ha hb⟩
      · exact ⟨i, .right ha hb⟩
    · rintro ⟨i, h⟩
      cases h with
      | left a b => exact .inl ⟨_, _, a, ⟨i, b⟩, rfl⟩
      | right a b => exact .inr ⟨_, _, a, ⟨i, b⟩, rfl⟩

def check (slots : Slots Op) (outer : Variance) : Payload Member Op → Bool
  | .fixed _ => true
  | .member _ => positive outer
  | .node op l r => check slots (compose outer (slots op).1) l &&
                      check slots (compose outer (slots op).2) r

theorem check_infer (slots : Slots Op) (outer : Variance) (e : Payload Member Op) :
    check slots outer e = positive (compose outer (infer slots e)) := by
  induction e generalizing outer with
  | fixed => cases outer <;> rfl
  | member => cases outer <;> rfl
  | node op l r hl hr => simp only [check, infer, hl, hr, compose_join, compose_assoc, positive_join]

theorem check_iff (slots : Slots Op) (e : Payload Member Op) :
    check slots .pos e = true ↔ ¬ ∃ i, Occurs slots i e .neg := by
  have id (v : Variance) : compose .pos v = v := by cases v <;> rfl
  rw [check_infer, id, positive_iff, infer_iff]

/-- Directional change of an interpretation. At an invariant slot both
    directions are required. A phantom slot requires neither. -/
def directed (le : A → A → Prop) : Sign → A → A → Prop
  | .pos, x, y => le x y
  | .neg, x, y => le y x

structure Interpretation (Op A : Type) (slots : Slots Op) (le : A → A → Prop) where
  fixed : Nat → A
  operator : Op → A → A → A
  respects : ∀ op x x' y y',
    (∀ a, admits (slots op).1 a = true → directed le a x x') →
    (∀ a, admits (slots op).2 a = true → directed le a y y') →
    le (operator op x y) (operator op x' y')

def denote (m : Interpretation Op A slots le) (family : Member → A) : Payload Member Op → A
  | .fixed k => m.fixed k
  | .member i => family i
  | .node op l r => m.operator op (denote m family l) (denote m family r)

/-- Every negative path reverses the required relation on that member.
    Different members, parameters and witnesses may have different values. -/
theorem denote_order (m : Interpretation Op A slots le) (refl : ∀ x, le x x)
    (e : Payload Member Op) (x y : Member → A)
    (h : ∀ i s, Occurs slots i e s → directed le s (x i) (y i)) :
    le (denote m x e) (denote m y e) := by
  induction e generalizing x y with
  | fixed => apply refl
  | member i => exact h i .pos .here
  | node op l r hl hr =>
    apply m.respects
    · intro a ha
      cases a with
      | pos => exact hl x y fun i s hs => h i _ (.left ha hs)
      | neg =>
        apply hl y x
        intro i s hs
        have hit := h i _ (.left ha hs)
        cases s <;> exact hit
    · intro a ha
      cases a with
      | pos => exact hr x y fun i s hs => h i _ (.right ha hs)
      | neg =>
        apply hr y x
        intro i s hs
        have hit := h i _ (.right ha hs)
        cases s <;> exact hit

theorem positive_monotone (m : Interpretation Op A slots le) (refl : ∀ x, le x x)
    (e : Payload Member Op) (ok : check slots .pos e = true)
    (x y : Member → A) (xy : ∀ i, le (x i) (y i)) :
    le (denote m x e) (denote m y e) := by
  apply denote_order m refl
  intro i s path
  cases s with
  | pos => exact xy i
  | neg => exact (check_iff slots e |>.mp ok ⟨i, path⟩).elim

end Kio.Prime.Positivity

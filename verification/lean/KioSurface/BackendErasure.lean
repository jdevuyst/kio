import KioSurface.BackendTyped

namespace Kio.Backend.Typed.Erasure

/- An untyped body can attempt a projection on a closure, call a pair
   or exchange arguments with identical representations. Only the
   public declaration retains the source parameter identities. -/
inductive Code where
  | env | unit
  | pair (a b : Code)
  | fst (p : Code)
  | snd (p : Code)
  | inl (a : Code)
  | inr (b : Code)
  | branch (x l r : Code)
  | lam (body : Code)
  | call (f arg : Code)
  | enter
  deriving DecidableEq

inductive Raw (V : Type) where
  | opaque (v : V)
  | unit
  | pair (a b : Raw V)
  | inl (v : Raw V)
  | inr (v : Raw V)
  | closure (saved : Raw V) (body : Code)
  | host (id : Nat)

abbrev Host (V : Type) := Nat → Raw V → Option (Raw V)

variable {V : Type} {h : Host V} {ρ : Types}

inductive Runs (h : Host V) : Code → Raw V → Raw V → Prop where
  | env : Runs h .env e e
  | unit : Runs h .unit e .unit
  | pair : Runs h l e x → Runs h r e y → Runs h (.pair l r) e (.pair x y)
  | fst : Runs h p e (.pair x y) → Runs h (.fst p) e x
  | snd : Runs h p e (.pair x y) → Runs h (.snd p) e y
  | inl : Runs h a e x → Runs h (.inl a) e (.inl x)
  | inr : Runs h b e y → Runs h (.inr b) e (.inr y)
  | onLeft : Runs h t e (.inl x) → Runs h l (.pair e x) v → Runs h (.branch t l r) e v
  | onRight : Runs h t e (.inr y) → Runs h r (.pair e y) v → Runs h (.branch t l r) e v
  | lam : Runs h (.lam b) e (.closure e b)
  | call : Runs h f e c → Runs h a e x → Runs h .enter (.pair c x) v → Runs h (.call f a) e v
  | enter : Runs h b (.pair saved arg) y → Runs h .enter (.pair (.closure saved b) arg) y
  | host : h i x = some y → Runs h .enter (.pair (.host i) x) y

theorem unique (first : Runs h c e x) (second : Runs h c e y) : x = y := by
  induction first generalizing y with
  | env | unit | lam => cases second; rfl
  | pair _ _ l r => cases second with | pair a b => rw [l a, r b]
  | fst _ ih => cases second with | fst a => exact (Raw.pair.inj (ih a)).1
  | snd _ ih => cases second with | snd a => exact (Raw.pair.inj (ih a)).2
  | inl _ ih => cases second with | inl a => rw [ih a]
  | inr _ ih => cases second with | inr a => rw [ih a]
  | onLeft _ _ s l =>
    cases second with
    | onLeft a b => cases Raw.inl.inj (s a); exact l b
    | onRight a _ => cases s a
  | onRight _ _ s r =>
    cases second with
    | onLeft a _ => cases s a
    | onRight a b => cases Raw.inr.inj (s a); exact r b
  | call _ _ _ hf hx hb =>
    cases second with
    | call f x b => cases hf f; cases hx x; exact hb b
  | enter _ ih => cases second with | enter b => exact ih b
  | host a => cases second with | host b => exact Option.some.inj (a.symm.trans b)

abbrev Params (ρ : Types) (V : Type) := (i : Nat) → ρ i → Raw V → Prop

def Represents (h : Host V) (r : Params ρ V) : (t : Shape) → Value ρ t → Raw V → Prop
  | .param i, x, v => r i x v
  | .unit, _, v => v = .unit
  | .pair a b, x, v => ∃ l u, v = .pair l u ∧ Represents h r a x.1 l ∧ Represents h r b x.2 u
  | .choice a b, x, v => match x with
    | .inl l => ∃ z, v = .inl z ∧ Represents h r a l z
    | .inr u => ∃ z, v = .inr z ∧ Represents h r b u z
  | .arrow a b, f, v => ∀ x u, Represents h r a x u →
      ∃ y, Runs h .enter (.pair v u) y ∧ Represents h r b (f x) y

def lower : {g a : Shape} → Expr g a → Code
  | _, _, .env => .env
  | _, _, .unit => .unit
  | _, _, .pair x y => .pair (lower x) (lower y)
  | _, _, .left p => .fst (lower p)
  | _, _, .right p => .snd (lower p)
  | _, _, .inl x => .inl (lower x)
  | _, _, .inr y => .inr (lower y)
  | _, _, .branch x l r => .branch (lower x) (lower l) (lower r)
  | _, _, .lam body => .lam (lower body)
  | _, _, .call f x => .call (lower f) (lower x)

variable {g a : Shape} {r : Params ρ V}

theorem correct (d : Expr g a) {e v} (env : Represents h r g e v) :
    ∃ w, Runs h (lower d) v w ∧ Represents h r a (source ρ d e) w := by
  induction d generalizing v with
  | env => exact ⟨_, .env, env⟩
  | unit => exact ⟨_, .unit, rfl⟩
  | pair _ _ il ir =>
    obtain ⟨l, runL, relL⟩ := il env
    obtain ⟨u, runR, relR⟩ := ir env
    exact ⟨_, .pair runL runR, l, u, rfl, relL, relR⟩
  | left _ ih =>
    obtain ⟨_, ran, l, u, rfl, hl, _⟩ := ih env
    exact ⟨l, .fst ran, hl⟩
  | right _ ih =>
    obtain ⟨_, ran, l, u, rfl, _, hu⟩ := ih env
    exact ⟨u, .snd ran, hu⟩
  | inl _ ih =>
    obtain ⟨x, ran, rel⟩ := ih env
    exact ⟨_, .inl ran, x, rfl, rel⟩
  | inr _ ih =>
    obtain ⟨x, ran, rel⟩ := ih env
    exact ⟨_, .inr ran, x, rfl, rel⟩
  | branch x l u test il ir =>
    obtain ⟨tag, ran, rel⟩ := test env
    simp only [source, lower]
    cases eq : source ρ x e with
    | inl a =>
      rw [eq] at rel
      obtain ⟨z, rfl, hz⟩ := rel
      obtain ⟨out, runL, hl⟩ := il (e := (e,a)) (v := .pair v z) ⟨_, _, rfl, env, hz⟩
      exact ⟨out, .onLeft ran runL, hl⟩
    | inr b =>
      rw [eq] at rel
      obtain ⟨z, rfl, hz⟩ := rel
      obtain ⟨out, runR, hr⟩ := ir (e := (e,b)) (v := .pair v z) ⟨_, _, rfl, env, hz⟩
      exact ⟨out, .onRight ran runR, hr⟩
  | lam body ih =>
    refine ⟨_, .lam, ?_⟩
    intro x u arg
    obtain ⟨out, ran, rel⟩ := ih (e := (e,x)) (v := .pair v u) ⟨_, _, rfl, env, arg⟩
    exact ⟨out, .enter ran, rel⟩
  | call _ _ hf hx =>
    obtain ⟨f, rf, callback⟩ := hf env
    obtain ⟨x, rx, arg⟩ := hx env
    obtain ⟨out, ran, rel⟩ := callback _ x arg
    exact ⟨out, .call rf rx ran, rel⟩

abbrev Subst := Nat → Shape

def subst (s : Subst) : Shape → Shape
  | .param i => s i
  | .unit => .unit
  | .pair x y => .pair (subst s x) (subst s y)
  | .choice x y => .choice (subst s x) (subst s y)
  | .arrow x y => .arrow (subst s x) (subst s y)

def actual (ρ : Types) (s : Subst) : Types := fun i => Value ρ (s i)

def induced (h : Host V) (r : Params ρ V) (s : Subst) : Params (actual ρ s) V :=
  fun i => Represents h r (s i)

theorem layout (ρ : Types) (s : Subst) (t : Shape) :
    Value (actual ρ s) t = Value ρ (subst s t) := by
  induction t with
  | unit | param => rfl
  | pair _ _ ha hb | choice _ _ ha hb | arrow _ _ ha hb =>
    simp only [subst, Value, ha, hb]

private theorem pair_cast {α β γ δ : Type} (a : α = γ) (b : β = δ)
    (ab : (α × β) = (γ × δ)) (x : α × β) :
    cast ab x = (cast a x.1, cast b x.2) := by cases a; cases b; rfl

private theorem choice_cast {α β γ δ : Type} (a : α = γ) (b : β = δ)
    (ab : Sum α β = Sum γ δ) (x : Sum α β) :
    cast ab x = Sum.map (cast a) (cast b) x := by cases a; cases b; cases x <;> rfl

private theorem arrow_cast {α β γ δ : Type} (a : α = γ) (b : β = δ)
    (ab : (α → β) = (γ → δ)) (f : α → β) (x : γ) :
    cast ab f x = cast b (f (cast a.symm x)) := by cases a; cases b; rfl

theorem specialize (h : Host V) (r : Params ρ V) (s : Subst) (t : Shape)
    (x : Value (actual ρ s) t) (u : Raw V) :
    Represents h (induced h r s) t x u ↔ Represents h r (subst s t) (cast (layout ρ s t) x) u := by
  induction t generalizing u with
  | unit | param => rfl
  | pair a b il ir =>
    erw [pair_cast (layout ρ s a) (layout ρ s b) (layout ρ s (.pair a b))]
    simp only [subst, Represents, il, ir]
  | choice a b il ir =>
    erw [choice_cast (layout ρ s a) (layout ρ s b) (layout ρ s (.choice a b))]
    cases x <;> simp only [subst, Represents, Sum.map, Sum.elim, Function.comp_apply, il, ir]
  | arrow a b il ir =>
    constructor
    · intro rel y v arg
      have arg' := (il (cast (layout ρ s a).symm y) v).mpr (by simpa using arg)
      obtain ⟨out, ran, result⟩ := rel _ _ arg'
      refine ⟨out, ran, ?_⟩
      erw [arrow_cast (layout ρ s a) (layout ρ s b) (layout ρ s (.arrow a b))]
      exact (ir _ _).mp result
    · intro rel y v arg
      obtain ⟨out, ran, result⟩ := rel _ _ ((il y v).mp arg)
      refine ⟨out, ran, (ir _ _).mpr ?_⟩
      erw [arrow_cast (layout ρ s a) (layout ρ s b) (layout ρ s (.arrow a b))] at result
      simpa using result

deriving instance DecidableEq for Shape

def verify (d : Expr g a) (signature : Shape) (implementation : Code) :=
  decide (signature = .arrow g a) && decide (implementation = lower d)

/-- Compare a proposed declaration and an untyped implementation independently.
    Every valid instance runs. Uniqueness rules out a different result from
    any other derivation of the same invocation. -/
theorem published {d : Expr g a} (ok : verify d signature implementation = true)
    (h : Host V) (r : Params ρ V) (s : Subst) :
    subst s signature = .arrow (subst s g) (subst s a) ∧
    ∀ (x : Value (actual ρ s) g) v, Represents h r (subst s g) (cast (layout ρ s g) x) v →
      ∃ w, Runs h implementation v w ∧
        Represents h r (subst s a) (cast (layout ρ s a) (source (actual ρ s) d x)) w ∧
        ∀ other, Runs h implementation v other → other = w := by
  simp only [verify, Bool.and_eq_true, decide_eq_true_eq] at ok
  rw [ok.1, ok.2]
  refine ⟨rfl, ?_⟩
  intro x v input
  obtain ⟨w, ran, rel⟩ := correct d ((specialize h r s g x v).mpr input)
  exact ⟨w, ran, (specialize h r s a _ _).mp rel, fun _ other => unique other ran⟩

def first : Expr (.pair (.param 0) (.param 1)) (.param 0) := .left .env
def firstSig := Shape.arrow (.pair (.param 0) (.param 1)) (.param 0)

example : verify first firstSig (.fst .env) = true := by decide
example : verify first firstSig (.snd .env) = false := by decide
example : verify first (.arrow (.pair (.param 0) (.param 1)) (.param 1)) (.fst .env) = false :=
  by decide

/- A decoder at a leaf can be partial. It must succeed on the image of
   the corresponding encoder. Returning a function has a behavioral
   specification (the arrow case of Represents) instead of data equality. -/
structure Codec (ρ : Types) (V : Type) where
  pack : (i : Nat) → ρ i → Raw V
  read : (i : Nat) → Raw V → Option (ρ i)
  inverse : ∀ i x, read i (pack i x) = some x

def view (c : Codec ρ V) : Params ρ V := fun i x v => v = c.pack i x

inductive Data : Shape → Prop where
  | unit : Data .unit
  | param : Data (.param i)
  | pair : Data l → Data u → Data (.pair l u)
  | choice : Data l → Data u → Data (.choice l u)

def read (c : Codec ρ V) : (t : Shape) → Raw V → Option (Value ρ t)
  | .param i => c.read i
  | .unit => fun v => match v with | .unit => some () | _ => none
  | .pair a b => fun v => match v with
    | .pair x y => do return (← read c a x, ← read c b y)
    | _ => none
  | .choice a b => fun v => match v with
    | .inl x => (read c a x).map Sum.inl
    | .inr y => (read c b y).map Sum.inr
    | _ => none
  | .arrow _ _ => fun _ => none

theorem decode {c : Codec ρ V} (data : Data a) {x v}
    (rel : Represents h (view c) a x v) : read c a v = some x := by
  induction data generalizing v with
  | unit => cases x; cases rel; rfl
  | param => cases rel; exact c.inverse _ _
  | pair _ _ il ir =>
    obtain ⟨l, u, rfl, hl, hu⟩ := rel
    simp only [read, il hl, ir hu]; rfl
  | choice _ _ il ir =>
    cases x with
    | inl a =>
      obtain ⟨z, rfl, hz⟩ := rel
      simp only [read, il hz]; rfl
    | inr b =>
      obtain ⟨z, rfl, hz⟩ := rel
      simp only [read, ir hz]; rfl

theorem result {d : Expr g a} (ok : verify d signature implementation = true)
    (h : Host V) (c : Codec ρ V) (s : Subst) (data : Data (subst s a))
    (x : Value (actual ρ s) g) (v : Raw V)
    (input : Represents h (view c) (subst s g) (cast (layout ρ s g) x) v) :
    ∃ w, Runs h implementation v w ∧
      read c (subst s a) w = some (cast (layout ρ s a) (source (actual ρ s) d x)) := by
  obtain ⟨w, ran, rel, _⟩ := (published ok h (view c) s).2 x v input
  exact ⟨w, ran, decode data rel⟩

end Kio.Backend.Typed.Erasure

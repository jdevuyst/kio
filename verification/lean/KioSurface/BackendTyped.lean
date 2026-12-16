namespace Kio.Backend.Typed

/- Source type parameters can have unrelated meanings. The target uses
   a single carrier for all of them, retaining the structural layout. -/
inductive Shape where
  | param (i : Nat)
  | unit
  | pair (a b : Shape)
  | choice (a b : Shape)
  | arrow (a b : Shape)

abbrev Types := Nat → Type

def Value (ρ : Types) : Shape → Type
  | .param i => ρ i
  | .unit => Unit
  | .pair a b => Value ρ a × Value ρ b
  | .choice a b => Sum (Value ρ a) (Value ρ b)
  | .arrow a b => Value ρ a → Value ρ b

abbrev Erased (V : Type) := Value (fun _ => V)

variable {ρ : Types} {V : Type}
abbrev Interpretation (ρ : Types) (V : Type) := (i : Nat) → ρ i → V → Prop

def Related (r : Interpretation ρ V) :
    (t : Shape) → Value ρ t → Erased V t → Prop
  | .param i, x, y => r i x y
  | .unit, _, _ => True
  | .pair a b, x, y => Related r a x.1 y.1 ∧ Related r b x.2 y.2
  | .choice a b, x, y =>
    match x, y with
    | .inl u, .inl v => Related r a u v
    | .inr u, .inr v => Related r b u v
    | _, _ => False
  | .arrow a b, f, g => ∀ x y, Related r a x y → Related r b (f x) (g y)

/- An explicit environment is extended by a pair for each new binder.
   These are structural expressions, without general recursion, host
   primitives, nominal unpacking or internal type abstraction. -/
inductive Expr : Shape → Shape → Type where
  | env : Expr g g
  | unit : Expr g .unit
  | pair : Expr g a → Expr g b → Expr g (.pair a b)
  | left : Expr g (.pair a b) → Expr g a
  | right : Expr g (.pair a b) → Expr g b
  | inl : Expr g a → Expr g (.choice a b)
  | inr : Expr g b → Expr g (.choice a b)
  | branch : Expr g (.choice a b) → Expr (.pair g a) c → Expr (.pair g b) c → Expr g c
  | lam : Expr (.pair g a) b → Expr g (.arrow a b)
  | call : Expr g (.arrow a b) → Expr g a → Expr g b

variable {g a : Shape}

def source (ρ : Types) : {g a : Shape} → Expr g a → Value ρ g → Value ρ a
  | _, _, .env, e => e
  | _, _, .unit, _ => ()
  | _, _, .pair l r, e => (source ρ l e, source ρ r e)
  | _, _, .left p, e => (source ρ p e).1
  | _, _, .right p, e => (source ρ p e).2
  | _, _, .inl x, e => .inl (source ρ x e)
  | _, _, .inr x, e => .inr (source ρ x e)
  | _, _, .branch x l r, e => Sum.elim
      (fun v => source ρ l (e, v)) (fun v => source ρ r (e, v)) (source ρ x e)
  | _, _, .lam body, e => fun x => source ρ body (e, x)
  | _, _, .call f x, e => source ρ f e (source ρ x e)

def target (V : Type) : {g a : Shape} → Expr g a → Erased V g → Erased V a
  | _, _, .env, slots => slots
  | _, _, .unit, _ => ()
  | _, _, .pair l r, slots => (target V l slots, target V r slots)
  | _, _, .left p, slots => (target V p slots).1
  | _, _, .right p, slots => (target V p slots).2
  | _, _, .inl x, slots => .inl (target V x slots)
  | _, _, .inr x, slots => .inr (target V x slots)
  | _, _, .branch x l r, slots =>
    match target V x slots with
    | Sum.inl v => target V l (slots, v)
    | Sum.inr v => target V r (slots, v)
  | _, _, .lam body, slots => fun arg => target V body (slots, arg)
  | _, _, .call f x, slots => target V f slots (target V x slots)

theorem agreement (r : Interpretation ρ V) (term : Expr g a)
    (e : Value ρ g) (slots : Erased V g) (inputs : Related r g e slots) :
    Related r a (source ρ term e) (target V term slots) := by
  induction term with
  | env => exact inputs
  | unit => trivial
  | pair _ _ l r => exact ⟨l e slots inputs, r e slots inputs⟩
  | left _ ih => exact (ih e slots inputs).1
  | right _ ih => exact (ih e slots inputs).2
  | inl _ ih => exact ih e slots inputs
  | inr _ ih => exact ih e slots inputs
  | branch x l r ih il ir =>
    have rel := ih e slots inputs
    simp only [source, target]
    cases hx : source ρ x e <;> cases hy : target V x slots <;>
      simp [Related, hx, hy] at rel
    · exact il _ _ ⟨inputs, rel⟩
    · exact ir _ _ ⟨inputs, rel⟩
  | lam _ ih =>
    intro x y arg
    exact ih _ _ ⟨inputs, arg⟩
  | call _ _ f x => exact f e slots inputs _ _ (x e slots inputs)


/- Dispatch on the original three-way domain. Each arm returns the bound
   value. The second elimination consumes the complete right tail. -/
def pick (t : Shape) : Expr (.choice t (.choice t t)) t :=
  .branch .env (.right .env)
    (.branch (.right .env) (.right .env) (.right .env))

def removeTag {A : Type} : Sum A (Sum A A) → A
  | .inl a => a
  | .inr (.inl a) => a
  | .inr (.inr a) => a

theorem pick_payload (r : Interpretation ρ V) (t : Shape)
    (x : Value ρ (.choice t (.choice t t)))
    (y : Erased V (.choice t (.choice t t)))
    (input : Related r (.choice t (.choice t t)) x y) :
    Related r t (removeTag (A := Value ρ t) x) (target V (pick t) y) := by
  have h := agreement r (pick t) x y input
  have eq : source ρ (pick t) x = removeTag (A := Value ρ t) x := by
    cases x with
    | inl => rfl
    | inr rest => cases rest <;> rfl
  rw [eq] at h
  exact h

end Kio.Backend.Typed

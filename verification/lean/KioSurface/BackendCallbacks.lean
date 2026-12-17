import KioSurface.BackendDelivery

namespace Kio.Backend.Callbacks

open Body Signatures
open Typed (Shape)
open Typed.Erasure (Subst subst)

variable {P Q S H E A B : Type}

/-- At an arrow, observe what happens when the caller uses the value.
    Both the argument and the result can themselves be functions. -/
structure Interface (P Q S H E A B : Type) where
  source : Source P S E A
  native : Native Q H E B
  tag : P → Q
  call : P
  heap : S → H → Prop
  parameter : Nat → A → B → Prop
  unit : A → B → Prop
  unpack : A → A × A
  fields : B → B × B

variable (i : Interface P Q S H E A B)

def related : Relation A B
  | .param j, a, b => i.parameter j a b
  | .unit, a, b => i.unit a b
  | .pair x y, a, b =>
    related x (i.unpack a).1 (i.fields b).1 ∧ related y (i.unpack a).2 (i.fields b).2
  | .choice x y, a, b =>
    let p := i.source.split a
    let q := i.native.split b
    p.1 = q.1 ∧ (if p.1 then related x p.2 q.2 else related y p.2 q.2)
  | .arrow x y, a, b =>
    ∀ u v, related x u v →
      Agree i.heap (related y) (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [b,v])

/-- Identify the ordinary call instruction by its typing rule. For a
    closure made here, each side resumes its own body and environment. -/
structure Implementation (ops : Operations P) (σ : Subst) : Prop where
  signature : ∀ ts t, ops i.call ts t → ∃ x, ts = [.arrow x t, x]
  primitive : ∀ p ts t, p ≠ i.call → ops p ts t →
    ∀ xs ys, Packet (instanceOf σ (related i)) ts xs ys →
      Agree i.heap (related i (subst σ t)) (i.source.op p xs) (i.native.op (i.tag p) ys)
  resume : ∀ ts x y body e f, Checks ops (x :: ts) body y →
    Matches (instanceOf σ (related i)) ts e f →
    ∀ u v, related i (subst σ x) u v →
      i.source.op i.call [i.source.close body e,u] = eval i.source (push u e) body ∧
      i.native.op (i.tag i.call) [i.native.close (emit i.tag body) f,v] =
        execute i.native (push v f) (emit i.tag body)

theorem rules (abi : Implementation i ops σ) :
    Rules i.source i.native i.tag ops i.heap (instanceOf σ (related i)) where
  op p ts t ok xs ys args := by
    by_cases isCall : p = i.call
    · subst p
      obtain ⟨x,rfl⟩ := abi.signature ts t ok
      cases args with
      | cons fn tail =>
        cases tail with
        | cons arg empty =>
          cases empty
          simp only [instanceOf, subst, related] at fn
          exact fn _ _ arg
    · exact abi.primitive _ _ _ isCall ok _ _ args
  split x y a b h := by
    simp only [instanceOf, subst, related] at h ⊢
    split <;> simp_all
  save ts x y t e f typed env body := by
    simp only [instanceOf, subst, related]
    intro u v pair
    obtain ⟨left, right⟩ := abi.resume ts x y t e f typed env u v pair
    rw [left, right]
    exact body u v pair

open Package (readKey)
open Delivery (Delivered Page)

/-- A caller may save the result and invoke it any number of times.
    Each invocation starts with any related heaps, including the heaps
    left behind by earlier calls. -/
theorem returned {d : Export P} {pages : List (Page Q)}
    (hit : Delivered (S:=S) (H:=H) (E:=E) (A:=A) (B:=B) key d ops i.tag pages)
    (abi : Implementation i ops σ)
    (inputs : Matches (related i) (d.parameters.map (subst σ)) e f)
    (arrow : subst σ d.result = .arrow x y) :
    readKey key (pages.flatMap Page.signature) = some (d.parameters,d.result) ∧
    ∃ code, readKey key (pages.flatMap Page.code) = some code ∧
      Agree i.heap (fun a b => ∀ u v, related i x u v →
        Agree i.heap (related i y)
          (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [b,v]))
        (eval i.source e d.value) (execute i.native f code) := by
  obtain ⟨decl, impl, result⟩ := hit
  refine ⟨decl, _, impl, ?_⟩
  have run := result σ i.source i.native i.heap (related i) (rules i abi) e f inputs
  simp only [specialize, arrow] at run
  have fn : related i (.arrow x y) = fun a b => ∀ u v, related i x u v →
      Agree i.heap (related i y)
        (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [b,v]) := by
    funext a b
    rw [related]
  rwa [fn] at run

end Kio.Backend.Callbacks

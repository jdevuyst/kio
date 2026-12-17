import KioSurface.Fold

namespace Kio.Fold.Extraction

open StructuralRecursion

inductive Query where
  | product | sum | binders | arguments
  deriving DecidableEq

/-- A node records the head after unfolding, the original identity of each
    argument or left child, and the body in its own binding context. -/
inductive View where
  | unknown
  | atom (id : Nat)
  | path (id : Nat) (args : List Nat)
  | product (id left : Nat) (right : View)
  | sum (id left : Nat) (right : View)
  | binder (id variableId : Nat) (body : View)

def identity : View → Nat
  | .unknown => 0
  | .atom i | .path i _ | .product i _ _ | .sum i _ _ | .binder i _ _ => i

structure Batch where
  items : List Nat
  remainder : Option Nat
  deriving DecidableEq

def Batch.push (x : Nat) (b : Batch) : Batch := { b with items := x :: b.items }

def specification : Query → View → Option Batch
  | _, .unknown => none
  | .product, .product _ x tail => (specification .product tail).map (Batch.push x)
  | .sum, .sum _ x tail => (specification .sum tail).map (Batch.push x)
  | .binders, .binder _ x tail => (specification .binders tail).map (Batch.push x)
  | .binders, v => some ⟨[], some (identity v)⟩
  | .arguments, .path _ xs => some ⟨xs, none⟩
  | .arguments, _ => some ⟨[], none⟩
  | _, v => some ⟨[identity v], none⟩

/-- A pending head matters only if this query inspects it. Fold arguments
    are carried unchanged, including those containing an unknown. -/
def known : Query → View → Bool
  | _, .unknown => false
  | .product, .product _ _ r => known .product r
  | .sum, .sum _ _ r => known .sum r
  | .binders, .binder _ _ r => known .binders r
  | _, _ => true

def walk : Query → View → List Nat → Batch
  | .product, .product _ x r, acc => walk .product r (acc ++ [x])
  | .sum, .sum _ x r, acc => walk .sum r (acc ++ [x])
  | .binders, .binder _ x r, acc => walk .binders r (acc ++ [x])
  | .binders, v, acc => ⟨acc, some (identity v)⟩
  | .arguments, .path _ args, acc => ⟨acc ++ args, none⟩
  | .arguments, _, acc => ⟨acc, none⟩
  | _, v, acc => ⟨acc ++ [identity v], none⟩

def collect (q : Query) (t : View) (acc : List Nat) :=
  if known q t then some (walk q t acc) else none

theorem order (q : Query) (v : View) (acc : List Nat) :
    collect q v acc =
      (specification q v).map (fun b => {b with items := acc ++ b.items}) := by
  induction v generalizing acc <;> cases q <;>
    simp [collect, known, walk, specification, Batch.push, Function.comp_def]
  all_goals
    rename_i x _ ih
    specialize ih (acc ++ [x])
    simp [collect] at ih
    exact ih

theorem emptyStart (q : Query) (v : View) :
    collect q v [] = specification q v := by
  rw [order]
  cases specification q v <;> rfl

theorem completes (q : Query) (v : View) (found : collect q v [] = some b)
    {P : S → Prop} (step : S → Option Nat → Run S)
    (good : ∀ s x, P s → Computes P (step s x)) (seen : Option Fault)
    (acc : S) (start : P acc) :
    specification q v = some b ∧
    ∃ r, resume step seen acc (.values b.items) = some r ∧ P r.result ∧
      r.calls.map Prod.snd = b.items.map some := by
  rw [emptyStart] at found
  obtain ⟨r, run, ok, _⟩ := total step good seen acc start (.values b.items)
  exact ⟨found, r, run, ok, Kio.Fold.order _ _ _ _ run⟩

end Kio.Fold.Extraction

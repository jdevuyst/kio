import KioSurface.BackendWrappers

namespace Kio.Backend.Instances

variable {H σ E V : Type}

/-- A host binding belongs to one factory invocation in one package.
    The same native export index can occur in any number of packages. -/
structure Owner (H : Type) where
  pkg : Nat
  host : H

abbrev Store (H : Type) := List (Owner H)

def allocate (heap : Store H) (h : Owner H) : Store H × Nat :=
  (heap ++ [h], heap.length)

theorem allocation (heap : Store H) (h : Owner H) :
    let (later, token) := allocate heap h
    later[token]? = some h ∧ heap[token]? = none ∧
    ∀ (i : Nat) old, heap[i]? = some old → later[i]? = some old := by
  simp only [allocate]
  refine ⟨by simp, by simp, ?_⟩
  intro i old found
  have lt := (List.getElem?_eq_some_iff.mp found).choose
  rw [List.getElem?_append_left lt, found]

theorem distinct (heap : Store H) (a b : Owner H) :
    let (first, i) := allocate heap a
    let (second, j) := allocate first b
    i ≠ j ∧ second[i]? = some a ∧ second[j]? = some b := by
  have old := allocation heap a
  have new := allocation (allocate heap a).1 b
  exact ⟨by simp,
    new.2.2 _ _ old.1, new.1⟩

/-- An invocation can re-enter any instance. Each layer transforms the
    argument before calling the next layer and observes its return. -/
structure Code (H σ E V : Type) where
  leaf : Owner H → Action σ E V
  layer : Owner H → Boundary σ E V

inductive Chain (I : Type) where
  | capture (i : I)
  | relay (i : I) (inner : Chain I)

/-- A source closure records a binding. A native closure can instead
    carry a pointer or index. Repeated indices are intentional. -/
inductive Represents (heap : Store H) : Chain (Owner H) → Chain Nat → Prop where
  | capture : heap[i]? = some h → Represents heap (.capture h) (.capture i)
  | relay : heap[i]? = some h → Represents heap f g →
      Represents heap (.relay h f) (.relay i g)

theorem stable (r : Represents store f g) (other : Store H) :
    Represents (store ++ other) f g := by
  induction r with
  | capture hit =>
    apply Represents.capture
    rw [List.getElem?_append_left (List.getElem?_eq_some_iff.mp hit).choose, hit]
  | relay hit _ ih =>
    refine .relay ?_ ih
    rw [List.getElem?_append_left (List.getElem?_eq_some_iff.mp hit).choose, hit]

theorem relay_after_creation (r : Represents store f g) (h : Owner H) :
    let (later, token) := allocate store h
    Represents later (.relay h f) (.relay token g) :=
  .relay (allocation store h).1 (stable r [h])

def source (code : Code H σ E V) : Chain (Owner H) → Action σ E V
  | .capture h => code.leaf h
  | .relay h f => fun v =>
    seqRun ((code.layer h).enter v) fun x => seqRun (source code f x) (code.layer h).exit

/-- Read the saved handle for each wrapper, retaining the return stack.
    An unreachable handle gives no action. The live receiver supplies
    only the outermost layer of a delivery. -/
def load (code : Code H σ E V) (heap : Store H) :
    Chain Nat → List (Boundary σ E V) → Option (Action σ E V)
  | .capture i, bs => do
    let h ← heap[i]?
    return descend (code.leaf h) bs []
  | .relay i f, bs => do
    let h ← heap[i]?
    load code heap f (bs ++ [code.layer h])

private theorem wrap_append (body : Action σ E V) (xs ys : List (Boundary σ E V)) :
    wrapped body (xs ++ ys) = wrapped (wrapped body ys) xs := by
  induction xs with
  | nil => rfl
  | cons b xs ih => funext v; simp only [List.cons_append, wrapped, ih]

theorem execute (code : Code H σ E V) (r : Represents store f g)
    (bs : List (Boundary σ E V)) :
    load code store g bs = some (wrapped (source code f) bs) := by
  induction r generalizing bs with
  | capture hit =>
    simp only [load, hit, Option.bind_eq_bind, Option.bind_some, Option.pure_def, source]
    congr 1
    funext v
    rw [boundary_order]
    rfl
  | relay hit _ ih =>
    simp only [load, hit, Option.bind_eq_bind, Option.bind_some, ih, wrap_append]
    rfl

theorem delivery (code : Code H σ E V) (r : Represents store f g)
    (other : Store H) (receiver : Owner H) :
    load code (store ++ other) g [code.layer receiver] =
      some (source code (.relay receiver f)) := by
  rw [execute code (stable r other)]
  rfl

end Kio.Backend.Instances

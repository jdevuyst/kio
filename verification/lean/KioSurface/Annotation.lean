namespace Kio.Surface.Annotation

/-- Only binary structural order, quantifier ancestry and selected arguments
    affect this predicate. A closed part contains no authored holes. -/
inductive Tree (α : Type) where
  | closed
  | slot (source : α)
  | binary (left right : Tree α)
  | binder (origin : Nat) (body : Tree α)
  deriving Repr

/-- Replace resolved formal occurrences by their actual argument trees. -/
def plug (args : α → Tree β) : Tree α → Tree β
  | .closed => .closed
  | .slot i => args i
  | .binary l r => .binary (plug args l) (plug args r)
  | .binder b t => .binder b (plug args t)

/-- Materialized left-to-right paths retain the originating source slot.
    Each path lists its enclosing binders outermost first. -/
def routes (parents : List Nat) : Tree α → List (α × List Nat)
  | .closed => []
  | .slot h => [(h, parents)]
  | .binary l r => routes parents l ++ routes parents r
  | .binder b t => routes (parents ++ [b]) t

theorem routes_plug (template : Tree α) (args : α → Tree β) (parents : List Nat) :
    routes parents (plug args template) =
      (routes parents template).flatMap (fun (i, parents) => routes parents (args i)) := by
  induction template generalizing parents with
  | closed => rfl
  | slot i => simp [plug, routes]
  | binary l r il ir => simp [plug, routes, il, ir, List.flatMap_append]
  | binder b t ih => exact ih _

/-- Proof that a particular copy of a written hole has the stated ancestry. -/
inductive Reaches : Tree α → List Nat → α → List Nat → Prop where
  | slot : Reaches (.slot h) parents h parents
  | left : Reaches l parents h path → Reaches (.binary l r) parents h path
  | right : Reaches r parents h path → Reaches (.binary l r) parents h path
  | binder : Reaches t (parents ++ [b]) h path → Reaches (.binder b t) parents h path

theorem route_iff (t : Tree α) :
    (h, path) ∈ routes parents t ↔ Reaches t parents h path := by
  constructor
  · intro member
    induction t generalizing parents with
    | closed => cases member
    | slot i =>
      obtain ⟨rfl, rfl⟩ : h = i ∧ path = parents := by simpa [routes] using member
      exact .slot
    | binary l r il ir =>
      rcases List.mem_append.mp member with left | right
      · exact .left (il left)
      · exact .right (ir right)
    | binder b t ih => exact .binder (ih member)
  · intro reaches
    induction reaches with
    | slot => simp [routes]
    | left _ ih => exact List.mem_append_left _ ih
    | right _ ih => exact List.mem_append_right _ ih
    | binder _ ih => exact ih

private def first (f : α → Option β) : List α → Option β
  | [] => none
  | x :: xs => (f x).orElse (fun _ => first f xs)

/-- The first match has an eligible result and every preceding candidate lacks one. -/
inductive First (eligible : α → β → Prop) : List α → β → Prop where
  | here : eligible x b → First eligible (x :: xs) b
  | later : (∀ b, ¬ eligible x b) → First eligible xs b → First eligible (x :: xs) b

private theorem first_iff (spec : ∀ x b, f x = some b ↔ eligible x b) :
    first f xs = some b ↔ First eligible xs b := by
  constructor
  · intro hit
    induction xs with
    | nil => cases hit
    | cons x xs ih =>
      cases hx : f x with
      | none =>
        apply First.later _ (ih (by simpa [first, hx] using hit))
        intro b h
        have impossible := (spec x b).mpr h
        simp [hx] at impossible
      | some v =>
        have same : v = b := by simpa [first,hx] using hit
        exact .here ((spec x b).mp (same ▸ hx))
  · intro chosen
    induction chosen with
    | here h => simp [first, (spec ..).mpr h]
    | @later x xs b empty _ ih =>
      cases hx : f x with
      | none => simpa [first, hx] using ih
      | some v => exact (empty _ ((spec ..).mp hx)).elim

private theorem first_none (f : α → Option β) (xs : List α) :
    first f xs = none ↔ ∀ x ∈ xs, f x = none := by
  induction xs with
  | nil => simp [first]
  | cons x xs ih => cases hx : f x <;> simp [first, hx, ih]

def offender [DecidableEq α] (h : α) (row : α × List Nat) : Option Nat :=
  if h = row.1 then row.2.head? else none

def Enclosed (h : α) (row : α × List Nat) (b : Nat) : Prop :=
  h = row.1 ∧ ∃ more, row.2 = b :: more

private theorem offender_iff [DecidableEq α] (h : α) (row : α × List Nat) (b : Nat) :
    offender h row = some b ↔ Enclosed h row b := by
  rcases row with ⟨i, _ | ⟨j, rest⟩⟩ <;> simp [offender, Enclosed, eq_comm]

def diagnose [DecidableEq α] (written : List α) (t : Tree α) : Option (α × Nat) :=
  first (fun h => (first (offender h) (routes [] t)).map (fun b => (h, b))) written

def Reports (written : List α) (t : Tree α) (answer : α × Nat) : Prop :=
  First (fun h out => out.1 = h ∧ First (Enclosed h) (routes [] t) out.2) written answer

theorem diagnose_iff [DecidableEq α] (written : List α) (t : Tree α) (answer : α × Nat) :
    diagnose written t = some answer ↔ Reports written t answer := by
  apply first_iff
  intro h pair
  rcases pair with ⟨i, b⟩
  simp only [Option.map_eq_some_iff, Prod.mk.injEq]
  constructor
  · rintro ⟨j, found, hi, rfl⟩
    exact ⟨hi.symm, (first_iff (offender_iff h)).mp found⟩
  · rintro ⟨rfl, found⟩
    exact ⟨b, (first_iff (offender_iff _)).mpr found, rfl, rfl⟩

theorem admitted_iff [DecidableEq α] (written : List α) (t : Tree α) :
    diagnose written t = none ↔
      ∀ h ∈ written, ∀ path, Reaches t [] h path → path = [] := by
  simp only [diagnose, first_none, Option.map_eq_none_iff]
  constructor
  · intro admitted h writtenH path reachable
    have clean := admitted h writtenH (h, path) ((route_iff t).mpr reachable)
    cases path <;> simp_all [offender]
  · intro clean h writtenH
    rintro ⟨i, path⟩ member
    by_cases same : h = i
    · subst i
      have empty := clean h writtenH path ((route_iff t).mp member)
      simp [offender, empty]
    · simp [offender, same]

end Kio.Surface.Annotation

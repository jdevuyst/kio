import KioSurface.Macros

namespace Kio.Surface.Equations

open Kio.Prime

/-- A known outer product may still contain unknown children. Slot numbers
    denote distinct, authenticated goals of one local call. -/
inductive Shape where
  | slot (index : Nat)
  | closed (type : Ty)
  | product (left right : Shape)
  deriving Repr

def Shape.value (env : Nat → Ty) : Shape → Ty
  | .slot i => env i
  | .closed t => t
  | .product l r => .binary .product (l.value env) (r.value env)

abbrev Binding := Nat × Ty
abbrev Link := Nat × Nat

def Agrees (env : Nat → Ty) (bindings : List Binding) : Prop :=
  ∀ binding ∈ bindings, env binding.1 = binding.2

private theorem agrees_append : Agrees env (l ++ r) ↔ Agrees env l ∧ Agrees env r := by
  exact List.forall_mem_append

/-- Comparing a declared result shape with a completely known type produces
    exactly its leaf equations. Constant and product mismatches reject. -/
def decompose : Shape → Ty → Option (List Binding)
  | .slot i, t => some [(i, t)]
  | .closed a, t => if a = t then some [] else none
  | .product l r, .binary .product a b => do
    return (← decompose l a) ++ (← decompose r b)
  | .product _ _, _ => none

theorem decompose_iff (s : Shape) (t : Ty) (env : Nat → Ty) :
    (∃ bs, decompose s t = some bs ∧ Agrees env bs) ↔ s.value env = t := by
  induction s generalizing t with
  | slot i => simp [decompose, Shape.value, Agrees]
  | closed c => by_cases same : c = t <;> simp [decompose, Shape.value, Agrees, same]
  | product l r il ir =>
    cases t <;> try (solve | simp [decompose, Shape.value])
    rename_i op a b
    cases op <;> try (solve | simp [decompose, Shape.value])
    specialize il a
    specialize ir b
    cases hl : decompose l a <;> simp [hl] at il
    · simp [decompose, hl, Shape.value, il]
    · cases hr : decompose r b <;> simp [hr] at ir
      · simp [decompose, hl, hr, Shape.value, ir]
      · simp [decompose, hl, hr, Shape.value, ← il, ← ir, agrees_append]

/-- Merging two existing equivalence classes changes only the class of the
    first goal. This reference algorithm uses no ambient pool of types. -/
def representative : List Link → Nat → Nat
  | [], i => i
  | (a, b) :: rest, i =>
    let previous := representative rest
    if previous i = previous a then previous b else previous i

def LinksHold {α : Type} (f : Nat → α) (links : List Link) : Prop :=
  ∀ link ∈ links, f link.1 = f link.2

theorem representative_links (links : List Link) : LinksHold (representative links) links := by
  induction links with
  | nil => simp [LinksHold]
  | cons link tail ih =>
    rcases link with ⟨a, b⟩
    intro edge mem
    rcases List.mem_cons.mp mem with rfl | old
    · simp [representative]
    · simp only [representative, ih edge old]

/-- Class merging never identifies two goals distinguished by any solution. -/
theorem representative_factors (links : List Link) (env : Nat → Ty)
    (holds : LinksHold env links) (i : Nat) :
    env (representative links i) = env i := by
  induction links generalizing i with
  | nil => rfl
  | cons link tail ih =>
    rcases link with ⟨a, b⟩
    have old : LinksHold env tail := fun e m => holds e (List.mem_cons_of_mem _ m)
    have linked : env a = env b := holds _ (List.mem_cons_self ..)
    simp only [representative]
    split
    next same =>
      rw [ih old b, ← linked, ← ih old a, ← same, ih old i]
    next => exact ih old i

def classAnchors (links : List Link) (bs : List Binding) (i : Nat) : List Ty :=
  bs.filterMap fun ⟨j, t⟩ =>
    if representative links j = representative links i then some t else none

theorem class_mem_iff (links : List Link) (bs : List Binding) (i : Nat) (t : Ty) :
    t ∈ classAnchors links bs i ↔
      ∃ j, (j, t) ∈ bs ∧ representative links j = representative links i := by
  simp only [classAnchors, List.mem_filterMap, Prod.exists]
  constructor
  · rintro ⟨j, a, member, h⟩
    split at h
    next same => cases h; exact ⟨j, member, same⟩
    next => contradiction
  · rintro ⟨j, member, same⟩
    exact ⟨j, t, member, by simp [same]⟩

/-- Reuse the one-goal agreement rule on an entire class, including
    ground anchors found in another component of a product. -/
def resolve (links : List Link) (bs : List Binding) (i : Nat) : Option (Option Ty) :=
  adopt (classAnchors links bs i)

theorem solution_resolves (env : Nat → Ty) (edges : LinksHold env links)
    (bound : Agrees env bs) (anchor : (j, t) ∈ bs)
    (same : representative links j = representative links i) :
    resolve links bs i = some (some (env i)) := by
  have compatible : ∀ a ∈ classAnchors links bs i, a = env i := by
    intro a member
    obtain ⟨k, present, share⟩ := (class_mem_iff ..).mp member
    calc
      a = env k := (bound _ present).symm
      _ = env (representative links k) := (representative_factors links env edges k).symm
      _ = env (representative links i) := congrArg env share
      _ = env i := representative_factors links env edges i
  obtain ⟨o, h, agrees⟩ := (adopt_iff _ _).mpr compatible
  have present := (class_mem_iff links bs i t).mpr ⟨j, anchor, same⟩
  cases o with
  | none =>
    cases entries : classAnchors links bs i with
    | nil => simp [entries] at present
    | cons hd tail =>
      simp only [entries, adopt] at h
      split at h <;> simp at h
  | some a =>
    have equal : a = env i := agrees a (by simp)
    simpa [resolve, equal] using h

/-- Flattening a list of structural equations preserves their simultaneous
    meaning, even when the same slot occurs in multiple positions. -/
abbrev Ground := Shape × Ty

def flatten : List Ground → Option (List Binding)
  | [] => some []
  | (s, t) :: rest => do return (← decompose s t) ++ (← flatten rest)

theorem flatten_iff (eqs : List Ground) (env : Nat → Ty) :
    (∃ bs, flatten eqs = some bs ∧ Agrees env bs) ↔
      ∀ eq ∈ eqs, eq.1.value env = eq.2 := by
  induction eqs with
  | nil => simp [flatten, Agrees]
  | cons eq rest ih =>
    rcases eq with ⟨s,t⟩
    constructor
    · rintro ⟨bs, flat, good⟩
      cases hd : decompose s t <;> simp [flatten, hd] at flat
      cases tl : flatten rest <;> simp [tl] at flat
      subst bs
      obtain ⟨first, others⟩ := agrees_append.mp good
      exact List.forall_mem_cons.mpr
        ⟨(decompose_iff s t env).mp ⟨_, hd, first⟩, ih.mp ⟨_, tl, others⟩⟩
    · intro all
      have head := all (s,t) (List.mem_cons_self ..)
      have tail := fun e (m : e ∈ rest) => all e (List.mem_cons_of_mem _ m)
      obtain ⟨b, hd, first⟩ := (decompose_iff s t env).mpr head
      obtain ⟨c, tl, others⟩ := ih.mpr tail
      exact ⟨b ++ c, by simp [flatten, hd, tl], agrees_append.mpr ⟨first, others⟩⟩

inductive View where
  | product (left right : Shape)
  | other (complete : Ty)
  deriving Repr

private def knownView : Ty → View
  | .binary .product l r => .product (.closed l) (.closed r)
  | t => .other t

/-- Only the original header is an input to reflection, including when
    the target of an earlier equation was one of this product's children. -/
def view (header : Nat → Option Ty) : Shape → Option View
  | .closed t => some (knownView t)
  | .slot i => (header i).map knownView
  | .product l r => some (.product l r)

def View.value (env : Nat → Ty) : View → Ty
  | .product l r => .binary .product (l.value env) (r.value env)
  | .other t => t

private theorem knownView_value (t : Ty) : (knownView t).value env = t := by
  cases t <;> try rfl
  rename_i f _ _
  cases f <;> rfl

theorem view_agrees (s : Shape) (respects : ∀ i t, header i = some t → env i = t)
    (seen : view header s = some v) : v.value env = s.value env := by
  cases s with
  | closed t => simp [view] at seen; subst v; exact knownView_value t
  | product l r => cases seen; rfl
  | slot i =>
    cases h : header i <;> simp [view, h] at seen
    subst v
    simpa [Shape.value, respects _ _ h] using knownView_value _

inductive Side where
  | left | right
  deriving Repr

private def selectSide (side : Side) (l r : α) := match side with
  | .left => l
  | .right => r

/-- Requesting a view at a nested focus requires each head along that path.
    Siblings remain unobserved, including when a sibling is an inference goal. -/
def viewAt (header : Nat → Option Ty) (s : Shape) : List Side → Option View
  | [] => view header s
  | side :: rest => do
    let .product l r ← view header s | none
    viewAt header (selectSide side l r) rest

def typeAt (t : Ty) : List Side → Option Ty
  | [] => some t
  | side :: rest => do
    let .binary .product l r := t | none
    typeAt (selectSide side l r) rest

theorem viewAt_agrees (path : List Side) (s : Shape)
    (respects : ∀ i t, header i = some t → env i = t)
    (seen : viewAt header s path = some v) :
    typeAt (s.value env) path = some (v.value env) := by
  induction path generalizing s with
  | nil => exact congrArg some (view_agrees s respects seen).symm
  | cons side rest ih =>
    cases head : view header s <;> simp [viewAt, head] at seen
    rename_i outer
    cases outer with
    | other _ => simp at seen
    | product l r =>
      have whole := view_agrees s respects head
      rw [← whole]
      cases side <;> exact ih _ seen

/-- Check every returned binding, even for a class unrelated to a queried
    output slot. An inconsistent transcript cannot partly publish. -/
def consistent (ls : List Link) (bs : List Binding) : Bool :=
  bs.all fun ⟨i,t⟩ => resolve ls bs i == some (some t)

theorem consistent_iff (ls : List Link) (bs : List Binding) :
    consistent ls bs = true ↔ ∃ env : Nat → Ty, LinksHold env ls ∧ Agrees env bs := by
  constructor
  · intro good
    -- A total mathematical assignment may pick any type for an unconstrained
    -- class. The executable resolver still reports that class as unanchored.
    let env := fun i => ((resolve ls bs i).join).getD .unit
    refine ⟨env, ?_, ?_⟩
    · intro edge present
      have same := representative_links ls edge present
      simp only [env, resolve, classAnchors, same]
    · rintro ⟨i,t⟩ present
      have solved : resolve ls bs i = some (some t) :=
        beq_iff_eq.mp (List.all_eq_true.mp good _ present)
      simp [env, solved]
  · rintro ⟨env, linked, holds⟩
    apply List.all_eq_true.mpr
    rintro ⟨i,t⟩ present
    have result := solution_resolves env linked holds present (i := i) rfl
    exact beq_iff_eq.mpr (by simpa [holds (i,t) present] using result)

def solvable (ls : List Link) (eqs : List Ground) : Bool :=
  (flatten eqs).any (consistent ls)

theorem solvable_iff (ls : List Link) (eqs : List Ground) :
    solvable ls eqs = true ↔ ∃ env : Nat → Ty, LinksHold env ls ∧
      ∀ eq ∈ eqs, eq.1.value env = eq.2 := by
  constructor
  · intro solved
    cases flattened : flatten eqs <;> simp [solvable, flattened] at solved
    obtain ⟨env, linked, agrees⟩ := (consistent_iff ..).mp solved
    exact ⟨env, linked, (flatten_iff eqs env).mp ⟨_, flattened, agrees⟩⟩
  · rintro ⟨env, links, eqsHold⟩
    obtain ⟨bs, flattened, agrees⟩ := (flatten_iff eqs env).mpr eqsHold
    simpa [solvable, flattened] using (consistent_iff ls bs).mpr ⟨env,links,agrees⟩

/-- A query bundles only equations already supplied before callback checking.
    The two bodies consume the inferred result types of their respective
    Unit callbacks. General producer scheduling is outside this footprint. -/
def finishPair (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty)
    (links : List Link) (ground : List Ground) (left right : Body) : Option (Term × Ty) := do
  let bs ← flatten ground
  if !consistent links bs then none else
    let some a ← resolve links bs 0 | none
    let some b ← resolve links bs 1 | none
    let (l, tl) ← complete atoms ks (.unit :: ctx) (some a) left
    let (r, tr) ← complete atoms ks (.unit :: ctx) (some b) right
    return (.pair (Recipe.invoke.materialize (.lam .unit l)) (Recipe.invoke.materialize (.lam .unit r)),
            .binary .product tl tr)

private theorem checked_type (body : Body)
    (ok : complete atoms ks ctx (some a) body = some (q, b)) :
    HasType atoms ks ctx q b ∧ b = a := by
  have ⟨typed, equal⟩ := complete_typed body ok
  exact ⟨typed, (by simpa [accepts] using equal : a = b).symm⟩

/-- Exact acceptance and residual term for the anchored fragment. Any
    satisfying assignment gives the same two inferred callback expectations.
    There is no need to guess or to enumerate candidate assignments. -/
theorem finishPair_iff (env : Nat → Ty) (linked : LinksHold env ls)
    (sat : ∀ eq ∈ eqs, eq.1.value env = eq.2)
    (covers : ∀ bs, flatten eqs = some bs →
      ∀ i ∈ [0,1], ∃ j t, (j,t) ∈ bs ∧ representative ls j = representative ls i) :
    finishPair atoms ks ctx ls eqs l r = some out ↔
      ∃ q v, ElaboratesBody atoms ks (.unit :: ctx) (some (env 0)) l q (env 0) ∧
        ElaboratesBody atoms ks (.unit :: ctx) (some (env 1)) r v (env 1) ∧
        out = (.pair (Recipe.invoke.materialize (.lam .unit q))
                     (Recipe.invoke.materialize (.lam .unit v)),
               .binary .product (env 0) (env 1)) := by
  simp only [← complete_iff]
  obtain ⟨bs, flat, agree⟩ := (flatten_iff eqs env).mpr sat
  have solved (i : Nat) (mem : i ∈ [0,1]) :
      resolve ls bs i = some (some (env i)) := by
    obtain ⟨j,t,known,same⟩ := covers bs flat i mem
    exact solution_resolves env linked agree known same
  have s0 := solved 0 (by decide)
  have s1 := solved 1 (by decide)
  have ok := (consistent_iff ls bs).mpr ⟨env,linked,agree⟩
  constructor
  · intro donePair
    cases cl : complete atoms ks (.unit :: ctx) (some (env 0)) l with
    | none => simp [finishPair, flat, ok, s0, s1, cl] at donePair
    | some lp =>
      rcases lp with ⟨q,t⟩
      have et := (checked_type l cl).2
      subst t
      cases cr : complete atoms ks (.unit :: ctx) (some (env 1)) r with
      | none => simp [finishPair, flat, ok, s0, s1, cr] at donePair
      | some rp =>
        rcases rp with ⟨v,u⟩
        have eu := (checked_type r cr).2
        subst u
        exact ⟨q, v, rfl, rfl, (by simpa [finishPair, flat, ok, s0, s1, cl, cr] using donePair.symm)⟩
  · rintro ⟨q,v,cl,cr,rfl⟩
    simp [finishPair, flat, ok, s0, s1, cl, cr]

/-- Every computed residual pair checks under the independent Kio′ judgment,
    including with arbitrary types of the caller's free values. -/
theorem finishPair_typed (ok : finishPair atoms ks ctx ls eqs l r = some (out, t)) :
    HasType atoms ks ctx out t := by
  cases f : flatten eqs <;> simp [finishPair, f] at ok
  rename_i bs
  cases valid : consistent ls bs <;> simp [valid] at ok
  cases left : resolve ls bs 0 <;> simp [left] at ok
  rename_i lo
  cases lo <;> simp at ok
  rename_i a
  cases right : resolve ls bs 1 <;> simp [right] at ok
  rename_i ro
  cases ro <;> simp at ok
  rename_i b
  cases cl : complete atoms ks (.unit :: ctx) (some a) l <;> simp [cl] at ok
  rename_i pairL
  rcases pairL with ⟨ql, tl⟩
  cases cr : complete atoms ks (.unit :: ctx) (some b) r <;> simp [cr] at ok
  rename_i pairR
  rcases pairR with ⟨qr, tr⟩
  obtain ⟨rfl, rfl⟩ := ok
  exact .pair (.app (.lam .unit (checked_type l cl).1) .unit)
              (.app (.lam .unit (checked_type r cr).1) .unit)

end Kio.Surface.Equations

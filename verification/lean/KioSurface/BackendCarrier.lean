import Std

namespace Kio.Backend.Carrier

/- Binder indices increase down each path. An outside parameter can
   stand for an entire closed type, including a partial constructor.
   Read a many-argument application as a left-associated binary spine. -/
inductive Op where
  | prod | sum | fn | app
  deriving Repr, DecidableEq

inductive Ty where
  | outside (name : Nat)
  | bound (i : Nat)
  | node (op : Op) (a b : Ty)
  | quant (i : Nat) (body : Ty)
  deriving Repr, DecidableEq

def uses : Ty → Nat → Prop
  | .outside _, _ => False
  | .bound i, n => i = n
  | .node _ a b, n => uses a n ∨ uses b n
  | .quant i t, n => uses t n ∧ n ≠ i

/-- At a binder, each free reference of its body is either to that binder
    or to an enclosing one with a smaller preorder index. -/
def ordered : Ty → Prop
  | .outside _ | .bound _ => True
  | .node _ a b => ordered a ∧ ordered b
  | .quant i t => ordered t ∧ ∀ j, uses t j → j ≤ i

def least : Option Nat → Option Nat → Option Nat
  | some i, some j => some (min i j)
  | x, y => x.or y

def dep : Ty → Option Nat
  | .outside _ => none
  | .bound i => some i
  | .node _ a b => least (dep a) (dep b)
  | .quant i t => if dep t = some i then none else dep t

def lower (d : Option Nat) (k : Nat) : Prop := ∃ i, d = some i ∧ i ≤ k

theorem combine (x y : Option Nat) :
    lower (least x y) k ↔ lower x k ∨ lower y k := by
  cases x <;> cases y <;> simp [lower, least, Option.or] <;> omega

/-- Dropping the least order at a binder cannot lose an outer reference. -/
theorem minimum (t : Ty) (h : ordered t) (k : Nat) :
    lower (dep t) k ↔ ∃ j, uses t j ∧ j ≤ k := by
  induction t generalizing k with
  | outside => simp [lower, dep, uses]
  | bound => simp [lower, dep, uses]
  | node op a b ia ib =>
    simp only [ordered] at h
    rw [dep, combine, ia h.1, ib h.2]
    simp only [uses, or_and_right, exists_or]
  | quant i t ih =>
    simp only [ordered] at h
    simp only [dep, uses]
    constructor
    · intro found
      split at found
      · simp [lower] at found
      · rename_i ne
        obtain ⟨a, ha, ak⟩ := found
        have useAt (m : Nat) (um : uses t m) : a ≤ m := by
          have hh := (ih h.1 m).mpr ⟨m, um, Nat.le_refl _⟩
          simpa [lower, ha] using hh
        obtain ⟨j, u, ja⟩ := (ih h.1 a).mp ⟨a, ha, Nat.le_refl _⟩
        have eq := Nat.le_antisymm (useAt j u) ja
        exact ⟨j, ⟨u, fun e => ne (ha.trans (congrArg some (eq.trans e)))⟩, by omega⟩
    · rintro ⟨j, ⟨u, ne⟩, jk⟩
      have := h.2 j u
      obtain ⟨a, eq, aj⟩ := (ih h.1 j).mpr ⟨j, u, Nat.le_refl _⟩
      rw [eq, ite_eq_right (by simp; omega)]
      exact ⟨a, rfl, by omega⟩

theorem independent (t : Ty) (h : ordered t) :
    dep t = none ↔ ∀ i, ¬uses t i := by
  constructor
  · intro e i u
    have := (minimum t h i).mpr ⟨i, u, Nat.le_refl _⟩
    simp [lower, e] at this
  · intro closed
    cases e : dep t with
    | none => rfl
    | some j =>
      obtain ⟨i, u, _⟩ := (minimum t h j).mp ⟨j, e, Nat.le_refl _⟩
      exact False.elim (closed i u)

inductive Shape where
  | hole
  | bound (i : Nat)
  | node (op : Op) (a b : Shape)
  | quant (i : Nat) (body : Shape)
  deriving Repr, DecidableEq

structure Plan where
  shape : Shape
  fields : List Ty
  deriving Repr, DecidableEq

def join (op : Op) (left right : Plan) : Plan :=
  ⟨.node op left.shape right.shape, left.fields ++ right.fields⟩

def bindAt (i : Nat) (p : Plan) : Plan := ⟨.quant i p.shape, p.fields⟩

def factor : Ty → Plan
  | .outside x => ⟨.hole, [.outside x]⟩
  | .bound i => ⟨.bound i, []⟩
  | .node op a b =>
    if dep (.node op a b) = none then ⟨.hole, [.node op a b]⟩
    else join op (factor a) (factor b)
  | .quant i t =>
    if dep (.quant i t) = none then ⟨.hole, [.quant i t]⟩
    else bindAt i (factor t)

/-- The requested stage itself always stays visible. -/
def stage (i : Nat) (body : Ty) : Plan := bindAt i (factor body)

/- An algebra can interpret the fields before the carrier is used. In
   particular it can retain just each field's kind. The lookup of a local
   variable uses the original binder, even inside a nested stage. -/
structure Meaning (α : Type) where
  outside : Nat → α
  bound : Nat → α
  node : Op → α → α → α
  quant : Nat → α → α

def denote (m : Meaning α) : Ty → α
  | .outside x => m.outside x
  | .bound i => m.bound i
  | .node op a b => m.node op (denote m a) (denote m b)
  | .quant i t => m.quant i (denote m t)

def consume (m : Meaning α) : Shape → List α → Option (α × List α)
  | .hole, [] => none
  | .hole, x :: xs => some (x, xs)
  | .bound i, xs => some (m.bound i, xs)
  | .node op a b, xs => do
    let (x, rest) ← consume m a xs
    let (y, tail) ← consume m b rest
    return (m.node op x y, tail)
  | .quant i t, xs => do
    let (body, tail) ← consume m t xs
    return (m.quant i body, tail)

theorem compositional (m : Meaning α) (t : Ty) (rest : List α) :
    consume m (factor t).shape ((factor t).fields.map (denote m) ++ rest) =
      some (denote m t, rest) := by
  induction t generalizing rest with
  | outside | bound => rfl
  | node op a b ia ib =>
    rw [factor]
    split
    · rfl
    · simp [join, consume, ia, ib, denote]
  | quant i t ih =>
    rw [factor]
    split
    · rfl
    · simp [bindAt, consume, ih, denote]

theorem apply_stage (m : Meaning α) (i : Nat) (t : Ty) (rest : List α) :
    consume m (stage i t).shape ((stage i t).fields.map (denote m) ++ rest) =
      some (denote m (.quant i t), rest) := by
  simp [stage, bindAt, consume, compositional, denote]

inductive Kind where
  | star
  | arrow (domain result : Kind)
  deriving DecidableEq

def resultKind : Option Kind → Option Kind → Option Kind
  | some (.arrow d r), some a => if d = a then some r else none
  | _, _ => none

def kinds (outside bound : Nat → Kind) : Meaning (Option Kind) where
  outside i := some (outside i)
  bound i := some (bound i)
  node op a b := if op = .app then resultKind a b
    else if a = some .star ∧ b = some .star then some .star else none
  quant _ b := if b = some .star then some .star else none

/-- A well-kinded application prefix consumes precisely one arrow for
    each argument. The production kind walk need not recheck domains. -/
def drop : Option Kind → Nat → Option Kind
  | k, 0 => k
  | some (.arrow _ r), n + 1 => drop (some r) n
  | _, _ + 1 => none

theorem residual (k : Option Kind) (args : List (Option Kind))
    (h : args.foldl resultKind k = some r) : drop k args.length = some r := by
  induction args generalizing k with
  | nil => exact h
  | cons x xs ih =>
    simp only [List.foldl_cons] at h
    have good : resultKind k x ≠ none := by
      intro bad
      rw [bad] at h
      have empty (ys : List (Option Kind)) : ys.foldl resultKind none = none := by
        induction ys with
        | nil => rfl
        | cons y ys step => simpa [resultKind] using step
      simp [empty] at h
    cases k with
    | none => contradiction
    | some f =>
      cases f with
      | star => contradiction
      | arrow d b =>
        cases x with
        | none => contradiction
        | some a =>
          simp [resultKind] at good
          subst a
          simp [resultKind] at h
          exact ih _ h

def tree : Meaning Ty := ⟨.outside, .bound, .node, .quant⟩

theorem identity (t : Ty) : denote tree t = t := by
  induction t <;> simp only [denote, *] <;> rfl

theorem stage_restore (i : Nat) (body : Ty) (rest : List Ty) :
    consume tree (stage i body).shape ((stage i body).fields ++ rest) =
      some (.quant i body, rest) := by
  simpa [show denote tree = id by funext t; exact identity t] using
    apply_stage tree i body rest

theorem safe (t : Ty) (h : ordered t) (x : Ty) (hx : x ∈ (factor t).fields) :
    ∀ n, ¬uses x n := by
  induction t with
  | outside j => simp [factor] at hx; subst x; simp [uses]
  | bound j => simp [factor] at hx
  | node op a b ia ib =>
    rw [factor] at hx
    split at hx
    · simp at hx; subst x; exact (independent _ h).mp ‹_›
    · simp only [ordered] at h
      simp only [join, List.mem_append] at hx
      exact hx.elim (ia h.1) (ib h.2)
  | quant i t ih =>
    rw [factor] at hx
    split at hx
    · simp at hx; subst x; exact (independent _ h).mp ‹_›
    · simp only [ordered] at h
      exact ih h.1 hx

def subst (σ : Nat → Ty) : Ty → Ty
  | .outside i => σ i
  | .bound i => .bound i
  | .node op a b => .node op (subst σ a) (subst σ b)
  | .quant i t => .quant i (subst σ t)

theorem same_dep (σ : Nat → Ty) (closed : ∀ i, dep (σ i) = none) (t : Ty) :
    dep (subst σ t) = dep t := by
  induction t <;> simp [subst, dep, *]

theorem one (t : Ty) (h : dep t = none) : factor t = ⟨.hole, [t]⟩ := by
  cases t with
  | outside => rfl
  | bound => contradiction
  | node | quant => simp [factor, h]

def Plan.fill (p : Plan) (σ : Nat → Ty) : Plan := ⟨p.shape, p.fields.map (subst σ)⟩

theorem stable (σ : Nat → Ty) (closed : ∀ i, dep (σ i) = none) (t : Ty) :
    factor (subst σ t) = (factor t).fill σ := by
  induction t with
  | outside i => exact one _ (closed i)
  | bound => rfl
  | node op a b ia ib =>
    have same := same_dep σ closed (.node op a b)
    simp only [subst] at same
    simp only [subst, factor, same, ia, ib]
    split <;> simp [join, Plan.fill, subst]
  | quant i t ih =>
    have same := same_dep σ closed (.quant i t)
    simp only [subst] at same
    simp only [subst, factor, same, ih]
    split <;> simp [bindAt, Plan.fill, subst]

/-- Even a substitution identifying two captures keeps both positions. -/
theorem specialize (σ : Nat → Ty) (closed : ∀ i, dep (σ i) = none)
    (i : Nat) (t : Ty) :
    stage i (subst σ t) = (stage i t).fill σ := by
  simp [stage, stable σ closed, bindAt, Plan.fill]


/- A native family closes one binder after closing its children. Its
   descriptor is a name with a vector of captures. A partial application
   has the same form, with the previous constructor and one argument.
   Tags distinguish constructors and carry no free variables. -/
inductive Marker where
  | var (id : Nat)
  | named (tag : Nat) (args : List Marker)

def mentions (j : Nat) : Marker → Bool
  | .var k => j == k
  | .named _ args => args.any (mentions j)

def captures (i : Nat) : Marker → List Marker
  | .var k => if i == k then [] else [.var k]
  | .named tag args =>
    if args.any (mentions i) then args.flatMap (captures i)
    else [.named tag args]

theorem visible (i j : Nat) (m : Marker) :
    (∃ a ∈ captures i m, mentions j a = true) ↔ mentions j m = true ∧ j ≠ i := by
  cases m with
  | var k =>
    by_cases h : i = k <;> simp [captures, mentions, h] <;> grind
  | named tag args =>
    rw [captures]
    split
    · simp only [List.mem_flatMap, mentions, List.any_eq_true]
      constructor
      · rintro ⟨a, ⟨child, mem, ha⟩, found⟩
        obtain ⟨yes, ne⟩ := (visible i j child).mp ⟨a, ha, found⟩
        exact ⟨⟨child, mem, yes⟩, ne⟩
      · rintro ⟨⟨child, mem, yes⟩, ne⟩
        obtain ⟨a, ha, found⟩ := (visible i j child).mpr ⟨yes, ne⟩
        exact ⟨a, ⟨child, mem, ha⟩, found⟩
    · rename_i h
      by_cases eq : j = i
      · simp [eq, mentions, h]
      · simp [eq]
termination_by sizeOf m
decreasing_by
  all_goals
    have := List.sizeOf_lt_of_mem mem
    simp only [Marker.named.sizeOf_spec]
    omega

/-- Applying an enclosing binder must still see precisely the free
    variables, however many families have already been closed. -/
def pack (tag binder : Nat) (m : Marker) : Marker := .named tag (captures binder m)

theorem outside_pack (tag i j : Nat) (m : Marker) :
    mentions j (pack tag i m) = true ↔ mentions j m = true ∧ j ≠ i := by
  simp only [pack, mentions, List.any_eq_true, visible]

theorem outside_many (stages : List (Nat × Nat)) (m : Marker) (j : Nat) :
    mentions j (stages.foldl (fun x s => pack s.1 s.2 x) m) = true ↔
    mentions j m = true ∧ j ∉ stages.map Prod.snd := by
  induction stages generalizing m with
  | nil => simp
  | cons s tail ih => simp [ih, outside_pack, and_assoc]

end Kio.Backend.Carrier

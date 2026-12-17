import KioSurface.BackendNames

namespace Kio.Backend.Receivers

/-- Swift product getters use a path down a right-nested product,
    optionally followed by one left edge. -/
structure Path where
  rights : Nat
  left : Bool
  deriving DecidableEq, Repr

structure Claim where
  path : Path
  nominal : Option Nat
  deriving DecidableEq

def locate (i arity : Nat) : Path := ⟨i, decide (i + 1 < arity)⟩

def ancestor (a b : Path) : Bool :=
  !a.left && decide (a ≠ b) && decide (a.rights ≤ b.rights)

def blocks (a b : Claim) := a.nominal.isSome && ancestor a.path b.path

def compete (a b : Claim) : Bool :=
  if a.path = b.path then
    a.nominal.isNone || b.nominal.isNone || decide (a.nominal = b.nominal)
  else !(blocks a b || blocks b a)

inductive Shape where
  | nominal (head : Nat)
  | product (l r : Shape)
  | other
  deriving DecidableEq

def rights : Nat → Shape → Option Shape
  | 0, t => some t
  | n+1, .product _ r => rights n r
  | _+1, _ => none

def finish : Bool → Shape → Option Shape
  | false, v => some v
  | true, .product l _ => some l
  | true, _ => none

def select (s : Shape) (p : Path) := (rights p.rights s).bind (finish p.left)

def applies (s : Shape) (c : Claim) :=
  match c.nominal with
  | none => (select s c.path).isSome
  | some n => decide (select s c.path = some (Shape.nominal n))

theorem then_right (s : Shape) (n m : Nat) :
    rights (n+m) s = (rights n s).bind (rights m) := by
  induction n generalizing s with
  | zero => simp [rights]
  | succ n ih => cases s <;> simp [Nat.succ_add, rights, ih]

theorem outside (h : ancestor a b) (hit : select s a = some (Shape.nominal n)) :
    select s b = none := by
  rcases a with ⟨i,l⟩
  rcases b with ⟨j,r⟩
  simp [ancestor] at h
  obtain ⟨⟨rfl, ne⟩, le⟩ := h
  change (rights i s).bind (finish false) = _ at hit
  have got : rights i s = some (Shape.nominal n) := by
    cases eq : rights i s <;> simp [eq, finish] at hit ⊢
    exact hit
  change (rights j s).bind (finish r) = none
  rw [← Nat.add_sub_of_le le, then_right, got, Option.bind_some]
  cases r <;> cases e : j-i with
  | zero => simp_all [rights, finish] <;> omega
  | succ k => rfl

theorem free (left : applies s a) (right : applies s b) : blocks a b = false := by
  unfold blocks
  cases n : a.nominal with
  | none => rfl
  | some i =>
    simp [applies, n] at left
    by_cases path : ancestor a.path b.path = true
    · have miss := outside path left
      cases m : b.nominal <;> simp [applies, m, miss] at right
    · simp [path]

theorem shared (u : applies s a) (v : applies s b) : compete a b = true := by
  unfold compete
  split
  next same =>
    cases ha : a.nominal <;> cases hb : b.nominal <;> simp
    simp [applies, ha, same] at u
    simp [applies, hb] at v
    exact Shape.nominal.inj (Option.some.inj (u.symm.trans v))
  next => simp [free u v, free v u]

theorem stable (claims : Nat → Claim) (s : Shape) (env choices out : Entries)
    (ok : record (fun i j => compete (claims i) (claims j)) env choices = some out) :
    let visibleHere := fun i => applies s (claims i)
    Extends (visible visibleHere env) (visible visibleHere out) :=
  shared_history _ _ (fun _ _ => shared) _ _ _ ok

/-- A wide row names intermediate projections by powers of two. The
    initial right edge reads the second field without a protocol. -/
def hops (n : Nat) : List Nat :=
  if _ : n = 0 then [] else
    let width := 2^n.log2
    width :: hops (n - width)
termination_by n
decreasing_by
  have : 0 < 2^n.log2 := Nat.pow_pos (by decide)
  omega

theorem span (n : Nat) : (hops n).sum = n := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    rw [hops]
    split
    next eq => simp [eq]
    next nz =>
      have pos : 0 < 2^n.log2 := Nat.pow_pos (by decide)
      have le := Nat.log2_self_le nz
      simp only [List.sum_cons, ih _ (show n - 2^n.log2 < n by omega)]
      omega

def along (s : Shape) : List Nat → Option Shape
  | [] => some s
  | k :: ks => (rights k s).bind fun t => along t ks

theorem path_sum (s : Shape) (ks : List Nat) : along s ks = rights ks.sum s := by
  induction ks generalizing s with
  | nil => rfl
  | cons k ks ih => simp only [along, List.sum_cons, then_right, ih]

def rendered (s : Shape) (p : Path) : Option Shape :=
  if p.rights = 0 then finish true s else
    (rights 1 s).bind fun t => (along t (hops (p.rights - 1))).bind (finish p.left)

theorem getter (s : Shape) (i : Nat) (wide : 2 ≤ n) :
    rendered s (locate i n) = select s (locate i n) := by
  cases i with
  | zero =>
    have head : (locate 0 n).left = true := by simp [locate]; omega
    simp only [rendered, select, head]
    rfl
  | succ i =>
    simp only [locate, rendered, select, Nat.succ_ne_zero, ite_false,
      path_sum, span, Nat.succ_sub_one, ← Option.bind_assoc]
    rw [← then_right, Nat.add_comm 1]

def row (last : Shape) : List Shape → Shape
  | [] => last
  | t :: ts => .product t (row last ts)

theorem slot (last : Shape) (xs : List Shape) (valid : i ≤ xs.length) :
    select (row last xs) (locate i (xs.length + 1)) = (xs ++ [last])[i]? := by
  induction xs generalizing i with
  | nil =>
    obtain rfl : i = 0 := by simpa using valid
    rfl
  | cons t ts ih =>
    cases i with
    | zero => simp [select, row, locate, rights, finish]
    | succ j => simpa [row, locate, select, rights] using ih (Nat.le_of_succ_le_succ valid)

theorem projected (last : Shape) (xs : List Shape) (wide : xs ≠ []) (valid : i ≤ xs.length) :
    rendered (row last xs) (locate i (xs.length + 1)) = (xs ++ [last])[i]? := by
  have : 0 < xs.length := by cases xs <;> simp_all
  rw [getter _ _ (by omega), slot last xs valid]

end Kio.Backend.Receivers

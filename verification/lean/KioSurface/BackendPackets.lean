import KioSurface.BackendErasure

namespace Kio.Backend.Typed.Packets

open Erasure

/-- Slot selection reads the declaration before substituting actual types. -/
def width : Shape → Nat
  | .pair _ b => 1 + width b
  | _ => 1

theorem positive (t : Shape) : 0 < width t := by
  cases t <;> simp [width] <;> omega

def flatten : Shape → Raw V → Option (List (Raw V))
  | .pair _ b, .pair x y => (flatten b y).map (x :: ·)
  | .pair _ _, _ => none
  | _, v => some [v]

def packet : List (Raw V) → Raw V
  | [] => .unit
  | [v] => v
  | x :: y :: rest => .pair x (packet (y :: rest))

theorem cons (x : Raw V) (h : tail ≠ []) :
    packet (x :: tail) = .pair x (packet tail) := by
  cases tail with
  | nil => contradiction
  | cons => rfl

theorem represented (t : Shape) (x : Value ρ t) (v : Raw V)
    (valid : Represents h r t x v) :
    ∃ slots, flatten t v = some slots ∧ slots.length = width t ∧ packet slots = v := by
  induction t generalizing v with
  | pair a b _ ih =>
    obtain ⟨l, u, rfl, _, right⟩ := valid
    obtain ⟨tail, got, size, eq⟩ := ih x.2 u right
    have nonempty : tail ≠ [] := by
      intro zero
      have := positive b
      simp [zero] at size
      omega
    exact ⟨l :: tail, by simp [flatten, got], by simp [size, width, Nat.add_comm],
      by rw [cons _ nonempty, eq]⟩
  | _ => exact ⟨[v], rfl, rfl, rfl⟩

/-- Split the public packet into the private parameters. Only the final
    parameter can consume more than one slot. -/
def adapt : Nat → List (Raw V) → Option (List (Raw V))
  | 0, [] => some []
  | 1, inputs => some [packet inputs]
  | n + 2, x :: rest => (adapt (n+1) rest).map (x :: ·)
  | _, _ => none

theorem repack (n : Nat) (slots : List (Raw V))
    (ok : n = 1 ∨ 0 < n ∧ n ≤ slots.length ∨ n = 0 ∧ slots = []) :
    ∃ args, adapt n slots = some args ∧ args.length = n ∧ packet args = packet slots := by
  induction n generalizing slots with
  | zero =>
    simp at ok
    subst slots
    exact ⟨[], rfl, rfl, rfl⟩
  | succ n ih =>
    cases n with
    | zero => exact ⟨[packet slots], rfl, rfl, rfl⟩
    | succ k =>
      cases slots with
      | nil => simp at ok
      | cons x xs =>
        simp at ok
        obtain ⟨ys, inputs, size, eq⟩ := ih xs (by omega)
        have hx : xs ≠ [] := by intro hz; simp [hz] at ok
        have hy : ys ≠ [] := by intro hz; simp [hz] at size
        refine ⟨x :: ys, by simp [adapt, inputs], by simp [size], ?_⟩
        rw [cons _ hy, cons _ hx, eq]

/-- For an empty public packet, a nullary private call needs no arguments.
    A declaration retaining one unit binder needs exactly the unit value. -/
theorem noSlots (abi : Nat) (small : abi ≤ 1) :
    ∃ args : List (Raw V), adapt abi [] = some args ∧ args.length = abi ∧ packet args = .unit := by
  obtain (rfl | rfl) : abi = 0 ∨ abi = 1 := by omega
  · exact ⟨[], rfl, rfl, rfl⟩
  · exact ⟨[.unit], rfl, rfl, rfl⟩

/-- A source-level type may be replaced by unit or an arbitrary product
    without changing any of its parent's slot boundaries. -/
theorem frozen (h : Host V) (r : Params ρ V) (s : Subst)
    (t : Shape) (x : Value (actual ρ s) t) (v : Raw V)
    (valid : Represents h r (subst s t) (cast (layout ρ s t) x) v) :
    ∃ xs, flatten t v = some xs ∧ xs.length = width t ∧ packet xs = v :=
  represented t x v ((specialize h r s t x v).mpr valid)

theorem executable {d : Expr g a} (ok : verify d signature implementation = true)
    (h : Host V) (r : Params ρ V) (s : Subst) (abi : Nat)
    (cut : 0 < abi ∧ abi ≤ width g)
    (x : Value (actual ρ s) g) (v : Raw V)
    (valid : Represents h r (subst s g) (cast (layout ρ s g) x) v) :
    ∃ xs args out, flatten g v = some xs ∧ xs.length = width g ∧
      adapt abi xs = some args ∧ args.length = abi ∧
      Runs h implementation (packet args) out ∧
      Represents h r (subst s a) (cast (layout ρ s a) (source (actual ρ s) d x)) out := by
  obtain ⟨xs, got, n, pk⟩ := frozen h r s g x v valid
  obtain ⟨args, linked, size, rebuilt⟩ := repack abi xs (.inr (.inl ⟨cut.1, n.symm ▸ cut.2⟩))
  obtain ⟨out, ran, rel, _⟩ := (published ok h r s).2 x v valid
  exact ⟨xs, args, out, got, n, linked, size, by rw [rebuilt, pk]; exact ran, rel⟩

/-- The emitted operation at a binder takes a head and advances to the
    right, except that the last binder takes the entire remaining domain. -/
def binders : Nat → Raw V → Option (List (Raw V))
  | 0, .unit => some []
  | 1, v => some [v]
  | n + 2, .pair x xs => (binders (n + 1) xs).map (x :: ·)
  | _, _ => none

theorem recover (xs : List (Raw V)) :
    binders xs.length (packet xs) = some xs := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    cases rest with
    | nil => rfl
    | cons y ys =>
      change (binders (y :: ys).length (packet (y :: ys))).map (x :: ·) = _
      rw [ih]
      rfl

theorem staging (n : Nat) (slots : List (Raw V))
    (ok : n = 1 ∨ 0 < n ∧ n ≤ slots.length ∨ n = 0 ∧ slots = []) :
    ∃ args, binders n (packet slots) = some args ∧ adapt n slots = some args ∧
      binders slots.length (packet args) = some slots := by
  obtain ⟨args, got, count, packed⟩ := repack n slots ok
  refine ⟨args, ?_, got, ?_⟩
  · rw [← count, ← packed, recover]
  · rw [packed, recover]

end Kio.Backend.Typed.Packets

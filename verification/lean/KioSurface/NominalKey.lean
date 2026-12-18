import KioSurface.BackendSpelling
import Std.Data.String.ToNat

namespace Kio.Backend.NominalKey

open Spelling

abbrev Word := List Nat

def digits (n : Nat) : Word := (Nat.toDigits 10 n).map Char.toNat

def header (tag n : Nat) : Word := tag :: (digits n ++ [95])
def piece (tag : Nat) (word : Word) : Word := header tag word.length ++ word

def encode (modules : List Word) (leaf : Word) :=
  header 77 modules.length ++ modules.flatMap (piece 67) ++ piece 78 leaf

def key (modules : List Word) (leaf : Word) : Option Word := do
  return encode (← segments modules) (← render true leaf)

private theorem sep (n : Nat) : 95 ∉ digits n := by
  intro h
  obtain ⟨c, mem, eq⟩ := List.mem_map.mp h
  have e : c = '_' := by
    have v := congrArg Char.ofNat eq
    simpa using v
  exact Nat.underscore_not_in_toDigits (e ▸ mem)

private theorem count (e : digits m = digits n) : m = n := by
  apply Nat.repr_injective
  have h := congrArg (List.map Char.ofNat) e
  simp only [digits, List.map_map] at h
  simp [Function.comp_def] at h
  rw [Nat.repr_eq_ofList_toDigits, Nat.repr_eq_ofList_toDigits, h]

private theorem cut {xs ys a b : Word} (x : 95 ∉ xs) (y : 95 ∉ ys)
    (eq : xs ++ 95 :: a = ys ++ 95 :: b) : xs = ys ∧ a = b := by
  induction xs generalizing ys with
  | nil =>
    cases ys with
    | nil => exact ⟨rfl, (List.cons.inj eq).2⟩
    | cons v vs =>
      have head := (List.cons.inj eq).1
      exact absurd (List.mem_cons.mpr (.inl head)) y
  | cons u us ih =>
    cases ys with
    | nil => exact absurd (List.mem_cons.mpr (.inl (List.cons.inj eq).1.symm)) x
    | cons v vs =>
      have ⟨hd,tl⟩ := List.cons.inj eq
      have ⟨same,rest⟩ := ih (fun h => x (.tail _ h)) (fun h => y (.tail _ h)) tl
      exact ⟨by rw [hd,same],rest⟩

private theorem size {a b : Word} (eq : header tag m ++ a = header tag n ++ b) :
    m = n ∧ a = b := by
  have h := (List.cons.inj eq).2
  change (digits m ++ [95]) ++ a = (digits n ++ [95]) ++ b at h
  rw [List.append_assoc, List.append_assoc] at h
  obtain ⟨num, rest⟩ := cut (sep _) (sep _) h
  exact ⟨count num, rest⟩

theorem component {a b : Word} (eq : piece tag x ++ a = piece tag y ++ b) :
    x = y ∧ a = b := by
  simp only [piece, List.append_assoc] at eq
  have ⟨len, words⟩ := size eq
  have h := congrArg (List.take x.length) words
  rw [List.take_left, len, List.take_left] at h
  exact ⟨h, List.append_cancel_left (h ▸ words)⟩

theorem exactName (eq : encode xs x = encode ys y) : xs = ys ∧ x = y := by
  simp only [encode, List.append_assoc] at eq
  have ⟨n, e⟩ := size eq
  clear eq
  induction xs generalizing ys with
  | nil =>
    cases ys with
    | cons => contradiction
    | nil =>
      have pieceEq : piece 78 x = piece 78 y := e
      exact ⟨rfl, (component (congrArg (· ++ []) pieceEq)).1⟩
  | cons u us ih =>
    cases ys with
    | nil => contradiction
    | cons v vs =>
      simp only [List.flatMap_cons, List.append_assoc] at e
      obtain ⟨head, tail⟩ := component e
      obtain ⟨more, last⟩ := ih (Nat.succ.inj n) tail
      exact ⟨by rw [head,more], last⟩

private theorem recovered (ok : segments xs = some result) : result.map recover = xs := by
  unfold segments at ok
  induction xs generalizing result with
  | nil => simp at ok; subst result; rfl
  | cons x xs ih =>
    cases a : render false x with
    | none => simp [List.mapM_cons, a] at ok
    | some w =>
      cases b : xs.mapM (render false) with
      | none => simp [List.mapM_cons, a, b] at ok
      | some ws =>
        simp [List.mapM_cons, a, b] at ok
        subst result
        rw [List.map_cons, inverse a, ih b]

private theorem decode (ok : key xs x = some out) :
    ∃ parts name, encode parts name = out ∧ parts.map recover = xs ∧ recover name = x := by
  cases a : segments xs with
  | none => simp [key, a] at ok
  | some parts =>
    cases b : render true x with
    | none => simp [key, a, b] at ok
    | some name =>
      simp [key, a, b] at ok
      exact ⟨parts, name, ok, recovered a, inverse b⟩

theorem identity (left : key xs x = some out) (right : key ys y = some out) :
    xs = ys ∧ x = y := by
  obtain ⟨p, n, h, rfl, rfl⟩ := decode left
  obtain ⟨q, m, g, rfl, rfl⟩ := decode right
  obtain ⟨rfl, rfl⟩ := exactName (h.trans g.symm)
  exact ⟨rfl, rfl⟩

end Kio.Backend.NominalKey

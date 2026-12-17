import KioSurface.BackendDispatch

namespace Kio.Backend.Branches

/- Treat each payload binder and each expression as a separate token.
   Interpretation supplies the body in its surrounding environment with
   exactly this binding. A wrong binder can change the computation even
   when the branch index and the body token are right. -/
structure Binding where
  binder : Nat
  body : Nat
  deriving DecidableEq, Repr

structure Row where
  label : Nat
  bind : Binding
  deriving DecidableEq, Repr

def number : Nat → List Binding → List Row
  | _, [] => []
  | i, b :: bs => ⟨i, b⟩ :: number (i+1) bs

def jump (tag : Nat) : List Row → Option Binding
  | [] => none
  | r :: rs => if tag = r.label then some r.bind else jump tag rs

theorem label (bs : List Binding) (start i : Nat) :
    jump (start + i) (number start bs) = bs[i]? := by
  induction bs generalizing start i with
  | nil => simp [jump, number]
  | cons b bs ih =>
    cases i with
    | zero => simp [jump, number]
    | succ i =>
      rw [number, jump, ite_eq_right (by simp)]
      rw [show start + (i + 1) = start + 1 + i by omega]
      exact ih _ _

/-- Three ways of executing a recovered match. The terminal binding
    of a binary chain takes the whole remainder without a tag read. -/
inductive Program where
  | table (arity : Nat) (cases : List Row)
  | vector (arms : List Binding)
  | binary (left : List Binding) (terminal : Binding)
  deriving DecidableEq, Repr

variable {V σ E R : Type}
abbrev Eval (σ E V R : Type) := Binding → Arm σ E V R

def cascade (c : Encoding V) (eval : Eval σ E V R) (last : Binding) :
    List Binding → V → Run σ E R
  | [], v => eval last v
  | b :: rest, v =>
    match c.view v with
    | .inl p => eval b p
    | .inr t => cascade c eval last rest t

def execute (c : Encoding V) (eval : Eval σ E V R) (v : V) :
    Program → Option (Run σ E R)
  | .table n rs =>
    let (tag, x) := walk c (n - 1) 0 v
    (jump tag rs).map (fun b => eval b x)
  | .vector rows =>
    let (tag, x) := walk c (rows.length - 1) 0 v
    rows[tag]?.map (fun b => eval b x)
  | .binary left last => some (cascade c eval last left v)

def accepts (bs : List Binding) (last : Binding) : Program → Bool
  | .table n rows => decide (n = bs.length + 1 ∧ rows = number 0 (bs ++ [last]))
  | .vector rows => decide (rows = bs ++ [last])
  | .binary left final => decide (left = bs ∧ final = last)

theorem nested_body (c : Encoding V) (eval : Eval σ E V R) (last : Binding)
    (bs : List Binding) (v : V) :
    cascade c eval last bs v = original c (eval last) (bs.map eval) v := by
  induction bs generalizing v with
  | nil => rfl
  | cons b bs ih =>
    cases h : c.view v with
    | inl p => simp only [cascade, h, List.map_cons, original]; rfl
    | inr t => simp only [cascade, h, ih, List.map_cons, original]; rfl

theorem position (c : Encoding V) (eval : Eval σ E V R) (last : Binding)
    (bs : List Binding) (v : V) :
    let p := walk c bs.length 0 v
    (bs ++ [last])[p.1]?.map (fun b => eval b p.2) =
      some (original c (eval last) (bs.map eval) v) := by
  have agree := switch_original c (eval last) (bs.map eval) v
  rw [switchBody, List.length_map,
    show bs.map eval ++ [eval last] = (bs ++ [last]).map eval by simp,
    List.getElem?_map, Option.map_map] at agree
  exact agree

theorem sound (c : Encoding V) (eval : Eval σ E V R) (last : Binding)
    (bs : List Binding) (v : V) (p : Program) (accepted : accepts bs last p) :
    execute c eval v p = some (original c (eval last) (bs.map eval) v) := by
  cases p with
  | table n rs =>
    simp only [accepts, decide_eq_true_eq] at accepted
    obtain ⟨rfl, rfl⟩ := accepted
    have zero (i : Nat) : jump i (number 0 (bs ++ [last])) = (bs ++ [last])[i]? := by
      simpa using label (bs ++ [last]) 0 i
    simp only [execute, Nat.add_sub_cancel, zero]
    exact position c eval last bs v
  | vector rs =>
    simp only [accepts, decide_eq_true_eq] at accepted
    subst rs
    simp only [execute, List.length_append, List.length_cons, List.length_nil, Nat.add_sub_cancel]
    exact position c eval last bs v
  | binary left final =>
    simp only [accepts, decide_eq_true_eq] at accepted
    obtain ⟨rfl, rfl⟩ := accepted
    exact congrArg some (nested_body c eval _ _ v)

end Kio.Backend.Branches

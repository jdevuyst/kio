namespace Kio.AliasArguments

/-- Each element identifies a view with its original context. The same
    view may occur many times. A shared subtree is read once per use. -/
inductive Rope (α : Type) where
  | leaf (xs : List α)
  | concat (left right : Rope α)

variable {α : Type}

def items : Rope α → List α
  | .leaf xs => xs
  | .concat a b => items a ++ items b

def count : Rope α → Nat
  | .leaf xs => xs.length
  | .concat a b => count a + count b

theorem count_exact (r : Rope α) : count r = (items r).length := by
  induction r <;> simp_all [items, count]

def visits : Rope α → Nat
  | .leaf _ => 1
  | .concat a b => 1 + visits a + visits b

/-- The top of each worklist comes first. -/
def collect (out : List α) : List (Rope α) → List α
  | [] => out
  | .leaf xs :: rest => collect (out ++ xs) rest
  | .concat a b :: rest => collect out (a :: b :: rest)
termination_by todo => (todo.map visits).sum
decreasing_by all_goals simp [visits] <;> omega

theorem collect_exact (out : List α) (todo : List (Rope α)) :
    collect out todo = out ++ todo.flatMap items := by
  induction out, todo using collect.induct <;> simp_all [collect, items, List.append_assoc]

def finish (r : Rope α) (siblings : List (Rope α)) := siblings.foldl Rope.concat r

theorem finish_exact (r : Rope α) (siblings : List (Rope α)) :
    items (finish r siblings) = items r ++ siblings.flatMap items := by
  induction siblings generalizing r with
  | nil => simp [finish]
  | cons s ss ih =>
    change items (finish (.concat r s) ss) = _
    simp [ih, items, List.append_assoc]

/-- Descend one path, accumulating consumed views on the left and saving
    right siblings for rebuilding the suffix from the inside out. -/
def split (r : Rope α) (n : Nat) (out : List α) (siblings : List (Rope α)) :
    List α × Rope α :=
  match r with
  | .leaf xs => (out ++ xs.take n, finish (.leaf (xs.drop n)) siblings)
  | .concat a b =>
    if n < count a then split a n out (b :: siblings)
    else if n = count a then (collect out [a], finish b siblings)
    else split b (n - count a) (collect out [a]) siblings

theorem split_exact (r : Rope α) (n : Nat) (out : List α) (siblings : List (Rope α)) :
    (split r n out siblings).1 = out ++ (items r).take n ∧
    items (split r n out siblings).2 = (items r).drop n ++ siblings.flatMap items := by
  induction r generalizing n out siblings with
  | leaf xs => simp [split, items, finish_exact]
  | concat a b left right =>
    rw [split, count_exact]
    split
    next h =>
      rw [items, List.take_append_of_le_length (Nat.le_of_lt h), List.drop_append_of_le_length (Nat.le_of_lt h)]
      simp only [(left n out (b :: siblings)).1, (left n out (b :: siblings)).2,
                 List.flatMap_cons, List.append_assoc, and_self]
    next h =>
      split
      next eq => simp [eq, items, collect_exact, finish_exact]
      next ne =>
        have le : (items a).length ≤ n := Nat.le_of_not_lt h
        rw [items, List.take_append, List.drop_append]
        simp [right, collect_exact, List.take_of_length_le le, List.drop_eq_nil_of_le le,
              List.append_assoc]

def formal (bound : Rope α) (native : List α) (later : Rope α) : Rope α :=
  .concat (.concat bound (.leaf native)) later

theorem formal_order (bound : Rope α) (native : List α) (later : Rope α) :
    collect [] [formal bound native later] = items bound ++ native ++ items later := by
  simp [collect_exact, formal, items]

def bindArgs (n : Nat) (native : List α) (extra : Rope α) :=
  split extra (n - native.length) native []

theorem bind_exact (n : Nat) (native : List α) (extra : Rope α)
    (fits : native.length ≤ n) (enough : n ≤ native.length + count extra) :
    (bindArgs n native extra).1.length = n ∧
    (bindArgs n native extra).1 ++ items (bindArgs n native extra).2 = native ++ items extra := by
  rw [count_exact] at enough
  unfold bindArgs
  rw [(split_exact ..).1, (split_exact ..).2, List.length_append, List.length_take]
  constructor
  · omega
  · simp [List.append_assoc]

end Kio.AliasArguments

namespace Kio.Surface.Splice

/- Values are occurrences. The fresh receiver has its own tag even
   when an original argument has exactly the same spelling and type. -/
abbrev Groups (A : Type) := List (List A)

inductive Form where
  | forward | forwardLast | reverse | reverseFirst
  deriving DecidableEq

def front : Form → Bool
  | .forward | .forwardLast => true
  | _ => false

def first : Form → Bool
  | .forward | .reverseFirst => true
  | _ => false

def orient (f : Form) (xs : Groups A) := if front f then xs else xs.reverse
def tag (xs : Groups A) := xs.map (List.map some)
def insert (f : Form) (xs : List A) : List (Option A) :=
  if first f then none :: xs.map some else xs.map some ++ [none]

def nearest (f : Form) : Groups A → Option (Groups (Option A))
  | [] => some [[none]]
  | [] :: _ => none
  | (a :: xs) :: rest => some (insert f (a :: xs) :: tag rest)

def splice (f : Form) (xs : Groups A) :=
  (nearest f (orient f xs)).map (orient f)

theorem forward (right : front f = true) (rest : Groups A) :
    splice f ((a :: xs) :: rest) = some (insert f (a :: xs) :: tag rest) := by
  simp [splice, orient, right, nearest]

theorem reverse (left : front f = false) (prev : Groups A) :
    splice f (prev ++ [a :: xs]) = some (tag prev ++ [insert f (a :: xs)]) := by
  simp [splice, orient, left, nearest, tag]

theorem positions (a : A) (xs : List A) :
    let group := a :: xs
    let marked := group.map some
    splice .forward [group] = some [none :: marked] ∧
    splice .forwardLast [group] = some [marked ++ [none]] ∧
    splice .reverse [group] = some [marked ++ [none]] ∧
    splice .reverseFirst [group] = some [none :: marked] := by
  exact ⟨rfl,rfl,rfl,rfl⟩

theorem missing (f : Form) : splice (A := A) f [] = some [[none]] := by
  cases f <;> rfl

theorem empty (f : Form) (xs : Groups A) : splice f (orient f ([] :: xs)) = none := by
  simp only [splice, orient]
  cases front f <;> simp [nearest]

/-- Position the receiver in a split of the original occurrence stream.
    The two lists retain the exact original order and multiplicity. -/
def Marked (xs : Groups A) (ys : Groups (Option A)) :=
  ∃ before after, xs.flatten = before ++ after ∧
    ys.flatten = before.map some ++ none :: after.map some

private theorem tagged (rest : Groups A) :
    (tag rest).flatten = rest.flatten.map some := by
  induction rest <;> simp_all [tag]

theorem only {xs : Groups A} (hit : splice f xs = some ys) : Marked xs ys := by
  cases side : front f
  · obtain ⟨rs, rfl⟩ : ∃ rs, xs = rs.reverse := ⟨xs.reverse, by simp⟩
    cases rs with
    | nil =>
      rw [List.reverse_nil, missing] at hit
      cases hit; exact ⟨[],[],rfl,rfl⟩
    | cons x rest =>
      rw [List.reverse_cons] at hit
      cases x with
      | nil => simp [splice, orient, side, nearest] at hit
      | cons a more =>
        rw [reverse side] at hit
        cases hit
        cases pos : first f
        · refine ⟨rest.reverse.flatten ++ (a :: more), [], ?_, ?_⟩
          all_goals simp only [List.reverse_cons, List.flatten_append, List.flatten_cons, List.flatten_nil,
            List.append_nil, insert, pos, Bool.false_eq_true, ↓reduceIte, tagged, List.map_append,
            List.map_nil, List.append_assoc]
        · refine ⟨rest.reverse.flatten, a :: more, ?_, ?_⟩
          all_goals simp only [List.reverse_cons, List.flatten_append, List.flatten_cons, List.flatten_nil,
            List.append_nil, insert, pos, ↓reduceIte, tagged]
  · cases xs with
    | nil => rw [missing] at hit; cases hit; exact ⟨[],[],rfl,rfl⟩
    | cons x rest =>
      cases x with
      | nil => simp [splice, orient, side, nearest] at hit
      | cons a more =>
        rw [forward side] at hit
        cases hit
        cases pos : first f
        · refine ⟨a :: more, rest.flatten, rfl, ?_⟩
          simp only [List.flatten_cons, insert, pos, Bool.false_eq_true, ↓reduceIte, tagged,
            List.append_assoc, List.singleton_append]
        · refine ⟨[], (a :: more) ++ rest.flatten, rfl, ?_⟩
          simp only [List.flatten_cons, insert, pos, ↓reduceIte, tagged, List.map_append,
            List.map_nil, List.nil_append, List.cons_append, List.map_cons]

/- The left operand is already parsed. A type stage, a preceding
   splice or a bare function is a boundary. Only an outer ordinary
   value application exposes its packet for insertion. -/
inductive Head (A : Type) where
  | root (value : A)
  | types (fn : Head A) (arg : A)
  | call (fn : Head A) (args : List A)
  | spliced (term : Head A)

def split : Head A → Head A × Groups A
  | .call callee xs => (callee, [xs])
  | other => (other, [])

theorem outside (f : Form) (e : Head A) (arg : A) :
    (split (.types e arg)).1 = .types e arg ∧
    splice f (split (.types e arg)).2 = some [[none]] ∧
    splice f (split (.spliced e)).2 = some [[none]] := ⟨rfl,missing f,missing f⟩

/-- The last packet is one input beside the projected blocks. Packets
    preceding it remain separate application stages. -/
structure Invocation (A B : Type) where
  earlier : Groups A
  packet : List A
  blocks : List B

def attach (xs : Groups A) (bs : List B) : Option (Invocation A B) :=
  match xs.reverse with
  | [] => none
  | x :: rest => some ⟨rest.reverse, x, bs⟩

theorem finalPacket (others : Groups A) (last : List A) (bs : List B) :
    attach (others ++ [last]) bs = some ⟨others, last, bs⟩ := by
  simp [attach]

theorem separate (hit : splice f xs = some ys) (bs : List B) :
    ∃ call, attach ys bs = some call ∧ call.blocks = bs ∧
      Marked xs (call.earlier ++ [call.packet]) := by
  have one := only hit
  obtain ⟨before, after, _, flat⟩ := one
  cases shape : ys.reverse with
  | nil =>
    have empty : ys = [] := by simpa using congrArg List.reverse shape
    simp [empty] at flat
  | cons packet rest =>
    have eq : ys = rest.reverse ++ [packet] := by
      simpa using congrArg List.reverse shape
    subst ys
    exact ⟨_, finalPacket rest.reverse packet bs, rfl, only hit⟩

end Kio.Surface.Splice

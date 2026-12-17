import KioSurface.Equiv

namespace Kio.Equiv.Residual

/-- Each opaque split carries the two residual branches with their
    payloads abstracted. A world gives an interpretation of opaque inputs. -/
inductive Cases (W A : Type) : Type 1 where
  | leaf (value : A)
  | split {L R : Type} (subject : W → Sum L R)
      (left : L → Cases W A) (right : R → Cases W A)

variable {W A B L R : Type}

def eval (w : W) : Cases W A → A
  | .leaf a => a
  | .split subject l r => match subject w with
    | .inl x => eval w (l x)
    | .inr y => eval w (r y)

/-- Move an elimination through symbolic branches without reading an atom. -/
def distribute (f : A → Cases W B) : Cases W A → Cases W B
  | .leaf a => f a
  | .split subject l r => .split subject
      (fun x => distribute f (l x)) (fun y => distribute f (r y))

theorem eliminated (w : W) (f : A → Cases W B) (tree : Cases W A) :
    eval w (distribute f tree) = eval w (f (eval w tree)) := by
  induction tree with
  | leaf => rfl
  | split subject _ _ il ir =>
    cases h : subject w <;> simp [eval, distribute, h, il, ir]

def inject (s : W → Sum L R) : Cases W (Sum L R) :=
  .split s (fun x => .leaf (.inl x)) (fun y => .leaf (.inr y))

theorem sum_eta (w : W) (s : W → Sum L R) : eval w (inject s) = s w := by
  cases h : s w <;> simp [inject, eval, h]

def flip : Sum L R → Cases W (Sum R L)
  | .inl x => .leaf (.inr x)
  | .inr y => .leaf (.inl y)

theorem twice (tree : Cases W (Sum L R)) :
    distribute flip (distribute flip tree) = tree := by
  induction tree with
  | leaf a => cases a <;> rfl
  | split subject _ _ il ir => simp [distribute, il, ir]

theorem once (w : W) (tree : Cases W (Sum A A)) :
    eval w (distribute flip tree) ≠ eval w tree := by
  rw [eliminated]
  cases eval w tree <;> simp [flip, eval]

/-- A product can be contracted when both projection bases denote the
    same value. This comparison takes place within one operand. -/
theorem product_eta (f g : W → A × B) (same : ∀ w, f w = g w) :
    (fun w => ((f w).1, (g w).2)) = f := by
  funext w
  rw [← same w]

def Renaming := Nat → Option Nat

def put (env : Renaming) (x : Nat) (prior : Option Nat) : Renaming :=
  fun y => if y = x then prior else env y

theorem restored (env : Renaming) (x fresh : Nat) :
    put (put env x (some fresh)) x (env x) = env := by
  funext y
  by_cases h : y = x <;> simp [put, h]

inductive Name where
  | free (x : Nat)
  | bound (level : Nat)
  deriving DecidableEq

def atom (env : Renaming) (x : Nat) :=
  match env x with
  | some i => Name.bound i
  | none => Name.free x

inductive Form (X : Type) where
  | var (name : X)
  | combine (tag : Nat) (a b : Form X)
  | bind (tag : Nat) (x : X) (body : Form X)
  deriving DecidableEq

/-- Each binder gets a position. Sibling branches are distinct subtrees. -/
def normal (env : Renaming) (depth : Nat) : Form Nat → Form Name
  | .var x => .var (atom env x)
  | .combine t a b => .combine t (normal env depth a) (normal env depth b)
  | .bind t x body => .bind t (.bound depth) (normal (put env x (some depth)) (depth + 1) body)

/-- Compare at the next fresh runtime name. A successful first comparison
    returns its counter to its sibling, with the original scopes. -/
def compare (a b : Renaming) (fresh : Nat) : Form Nat → Form Nat → Bool × Nat
  | .var x, .var y => (decide (atom a x = atom b y), fresh)
  | .combine t l r, .combine u x y =>
    if t = u then
      let (same, next) := compare a b fresh l x
      if same then compare a b next r y else (false, next)
    else (false, fresh)
  | .bind t x l, .bind u y r =>
    if t = u then compare (put a x (some fresh)) (put b y (some fresh)) (fresh + 1) l r
    else (false, fresh)
  | _, _ => (false, fresh)

def Below (env : Renaming) (fresh : Nat) := ∀ x i, env x = some i → i < fresh

structure Related (a b c d : Renaming) (fresh depth : Nat) : Prop where
  agrees : ∀ x y, atom a x = atom b y ↔ atom c x = atom d y
  left : Below a fresh
  right : Below b fresh
  first : Below c depth
  second : Below d depth

variable {a b c d : Renaming} {fresh depth : Nat}

theorem later (rel : Related a b c d fresh depth) (h : fresh ≤ next) :
    Related a b c d next depth :=
  { rel with left := fun x i e => Nat.lt_of_lt_of_le (rel.left x i e) h
             right := fun x i e => Nat.lt_of_lt_of_le (rel.right x i e) h }

theorem bound (h : Below a fresh) (x : Nat) : Below (put a x (some fresh)) (fresh+1) := by
  intro y i e
  by_cases same : y = x
  · simp [put, same] at e; omega
  · simp [put, same] at e
    exact Nat.lt_succ_of_lt (h y i e)

theorem absent (h : Below a fresh) (x : Nat) : atom a x ≠ .bound fresh := by
  cases e : a x with
  | none => simp [atom, e]
  | some n =>
    have := h x n e
    simp [atom, e, Nat.ne_of_lt this]

theorem extend (rel : Related a b c d fresh depth) (x y : Nat) :
    Related (put a x (some fresh)) (put b y (some fresh))
      (put c x (some depth)) (put d y (some depth)) (fresh+1) (depth+1) := by
  refine ⟨?_, bound rel.left x, bound rel.right y, bound rel.first x, bound rel.second y⟩
  intro m n
  have rename (env : Renaming) (key i z : Nat) : atom (put env key (some i)) z =
      if z = key then .bound i else atom env z := by
    by_cases h : z = key <;> simp [atom, put, h]
  simp only [rename]
  by_cases h : m = x <;> by_cases k : n = y <;>
    simp [h, k, rel.agrees, absent rel.left, absent rel.first,
      Ne.symm (absent rel.right n), Ne.symm (absent rel.second n)]

theorem alpha (left right : Form Nat) (rel : Related a b c d fresh depth) :
    fresh ≤ (compare a b fresh left right).2 ∧
    ((compare a b fresh left right).1 = true ↔ normal c depth left = normal d depth right) := by
  induction left generalizing right a b c d fresh depth with
  | var x =>
    cases right <;> simp [compare, normal, rel.agrees]
  | bind t x l ih =>
    cases right with
    | bind u y r =>
      by_cases tags : t = u
      · obtain ⟨h, ok⟩ := ih r (extend rel x y)
        simp [compare, normal, tags, ok, Nat.le_of_succ_le h]
      · simp [compare, normal, tags]
    | _ => simp [compare, normal]
  | combine t l r il ir =>
    cases right with
    | combine u x y =>
      by_cases tags : t = u
      · obtain ⟨h, ok⟩ := il x rel
        obtain ⟨hr, same⟩ := ir y (later rel h)
        cases hit : compare a b fresh l x with
        | mk yes n =>
          cases yes <;> simp [hit] at h ok hr same <;>
            simp [compare, normal, tags, hit, h, ok, same]
          exact Nat.le_trans h hr
      · simp [compare, normal, tags]
    | _ => simp [compare, normal]

def empty : Renaming := fun _ => none

theorem canonical (l r : Form Nat) :
    (compare empty empty 0 l r).1 = true ↔ normal empty 0 l = normal empty 0 r := by
  have h : Below empty 0 := by simp [Below, empty]
  exact (alpha l r ⟨by simp, h, h, h, h⟩).2

theorem alpha_classes (head : Arm (Form Nat)) (tail : List (Arm (Form Nat)))
    (done : group (E := Unit) (fun l r => .ok (compare empty empty 0 l r).1)
      (head :: tail) [] = .ok gs) :
    gs.length = 1 ↔ ∀ v ∈ head :: tail, normal empty 0 v.value = normal empty 0 head.value := by
  have eq : (fun l r => Except.ok (ε := Unit) (compare empty empty 0 l r).1)
      = same (normal empty 0) := by
    funext l r
    unfold same
    exact congrArg Except.ok (Bool.eq_iff_iff.mpr (by simp [canonical]))
  rw [eq] at done
  exact pass _ _ _ done

end Kio.Equiv.Residual

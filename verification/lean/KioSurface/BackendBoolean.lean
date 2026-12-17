import KioSurface.Backend

namespace Kio.Backend.Boolean

variable {σ E B A : Type}

abbrev Handler (σ E A : Type) := Factory σ E (Run σ E A)

def branch (test : Run σ E Bool) (yes no : Run σ E A) : Run σ E A :=
  seqRun test fun b => match b with
    | true => yes
    | false => no

def source (read : B → Run σ E Bool) (c : Factory σ E B) (l r : Handler σ E A) :=
  seqRun (produce c) fun v =>
    seqRun (produce l) fun yes =>
      seqRun (produce r) fun no =>
        seqRun (read v) fun b => if b then yes else no

/-- A ready expression can be put in its use site. A computed one is
    bound before entering either arm. Even reading the truth value may
    fail here. Its effect must follow both factory evaluations. -/
def recovered (read : B → Run σ E Bool) (c : Factory σ E B) (l r : Handler σ E A) :=
  prepare c fun v =>
    prepare l fun yes =>
      prepare r fun no =>
        branch (read v) yes no

theorem order (read : B → Run σ E Bool) (c : Factory σ E B) (l r : Handler σ E A) :
    recovered read c l r = source read c l r := by
  simp only [recovered, source, prepare_correct, branch]
  congr 1; funext v; congr 1; funext y; congr 1; funext n; congr 1; funext b
  cases b <;> rfl

/-- For conjunction the true arm calls the right thunk. For disjunction
    the false arm does so. The other arm must return the original value. -/
def short (on : Bool) (read : B → Run σ E Bool) (left : Factory σ E B)
    (right : Handler σ E B) :=
  prepare left fun v =>
    prepare right fun run =>
      if on then branch (read v) run (ret v)
      else branch (read v) (ret v) run

def original (on : Bool) (read : B → Run σ E Bool) (left : Factory σ E B)
    (right : Handler σ E B) :=
  seqRun (produce left) fun v =>
    seqRun (produce right) fun run =>
      seqRun (read v) fun b => if b == on then run else ret v

theorem retains (on : Bool) (read : B → Run σ E Bool) (left : Factory σ E B)
    (right : Handler σ E B) :
    short on read left right = original on read left right := by
  simp only [short, original, prepare_correct]
  congr 1; funext v; congr 1; funext run
  cases on <;> simp only [Bool.false_eq_true, ↓reduceIte, branch] <;>
    congr 1 <;> funext b <;> cases b <;> rfl

/-- Constant folding has a stronger premise than staging. It omits the
    literal construction and read but must still prepare both handlers. -/
theorem literal (c : Factory σ E B) (read : B → Run σ E Bool)
    (made : produce c = ret v) (value : read v = ret b) (l r : Handler σ E A) :
    source read c l r =
      prepare l (fun yes => prepare r fun no => if b then yes else no) := by
  have skip {X : Type} (x : X) (f : X → Run σ E A) : seqRun (ret x) f = f x := by
    funext s
    simp [seqRun, ret]
  simp only [source, made, skip, value, prepare_correct]

/-- A repeated bound reference reads the saved primitive value. Even
    syntactically identical computations go through the other case. -/
inductive Arm where
  | low | high | saved | other

inductive Operator where
  | neg | conj | disj | ordinary

def classify : Arm → Arm → Operator
  | .low, .high => .neg
  | _, .saved | _, .low => .conj
  | .saved, _ | .high, _ => .disj
  | _, _ => .ordinary

def arm (b : Bool) (run : Run σ E Bool) : Arm → Run σ E Bool
  | .low => ret false
  | .high => ret true
  | .saved => ret b
  | .other => run

def native (op : Operator) (b : Bool) (yes no : Run σ E Bool) : Run σ E Bool :=
  match op with
  | .neg => ret (!b)
  | .conj => if b then yes else ret false
  | .disj => if b then ret true else no
  | .ordinary => if b then yes else no

/-- The test can fail or change state. The other two computations are
    independent and can differ even if their source text is identical. -/
theorem operators (c l r : Run σ E Bool) (t f : Arm) :
    (seqRun c fun b => native (classify t f) b (arm b l t) (arm b r f)) =
    (seqRun c fun b => if b then arm b l t else arm b r f) := by
  congr 1
  funext b
  cases b <;> cases t <;> cases f <;> rfl

end Kio.Backend.Boolean

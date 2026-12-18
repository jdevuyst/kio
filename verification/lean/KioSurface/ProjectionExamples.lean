import KioSurface.PackageCalls
import KioSurface.BackendPackets
import KioSurface.BackendMachine

open Kio.Backend.Typed Kio.Backend.Typed.Erasure

#print axioms published
#print axioms result

namespace ProjectionExamples

/- Vary which parameter types each slot. With one shared parameter even a
   reference to the wrong export can pass every declaration check. -/
def domain : List Nat → Shape
  | [] => .unit
  | [x] => .param x
  | x :: y :: xs => .pair (.param x) (domain (y :: xs))

def select {g : Shape} : (xs : List Nat) → Nat → Expr g (domain xs) →
    Option ((a : Shape) × Expr g a)
  | [], _, _ => none
  | [x], 0, e => some ⟨.param x, e⟩
  | [_], _ + 1, _ => none
  | x :: _ :: _, 0, e => some ⟨.param x, .left e⟩
  | _ :: y :: xs, i + 1, e => select (y :: xs) i (.right e)

def readSlot : Nat → Nat → Code → Option Code
  | 0, _, _ => none
  | 1, 0, e => some e
  | 1, _ + 1, _ => none
  | _ + 2, 0, e => some (.fst e)
  | n + 2, i + 1, e => readSlot (n + 1) i (.snd e)

def check (xs : List Nat) (pick : Nat) (args : List Nat) (ret slot : Nat) : Bool :=
  match select xs pick .env, readSlot xs.length slot .env with
  | some ⟨_, term⟩, some body => verify term (.arrow (domain args) (.param ret)) body
  | _, _ => false

open Kio.Backend

/-- These declarations use every bound parameter in the value domain. -/
def entry (xs : List Nat) (pick stages : Nat) (args : List Nat) (ret slot : Nat) :=
  decide (stages = xs.eraseDups.length) && check xs pick args ret slot

theorem reaches {xs args : List Nat} {pick stages ret slot : Nat}
    (ok : entry xs pick stages args ret slot = true) (body arg : Machine.Code) (out : Machine.Stop) :
    check xs pick args ret slot = true ∧
      (Machine.Runs (Machine.Staging.call stages xs.eraseDups.length body arg) out ↔
        Machine.Runs (.app (.lam body) arg) out) := by
  obtain ⟨rfl, valid⟩ := Bool.and_eq_true_iff.mp ok |>.imp_left of_decide_eq_true
  exact ⟨valid, Machine.Staging.paired _⟩

#print axioms reaches
#print axioms Kio.Backend.Machine.Staging.mismatch

open Kio.Backend.Typed.Packets

/- Count right projections. Consecutive arguments can have the same type,
   so the result type alone cannot distinguish their positions. -/
private def hops : Code → Nat
  | .fst c => hops c
  | .snd c => hops c + 1
  | _ => 0

private theorem origin {xs : List Nat} {i : Nat} {g a : Shape} {e : Expr g (domain xs)}
    {t : Expr g a} (found : select xs i e = some ⟨a, t⟩) :
    xs[i]?.map Shape.param = some a ∧ hops (lower t) = hops (lower e) + i := by
  induction xs, i, e using select.induct with
  | case1 | case3 => contradiction
  | case2 | case4 =>
    simp only [select, Option.some.injEq] at found
    cases found
    exact ⟨rfl, rfl⟩
  | case5 x y xs i e ih =>
    obtain ⟨a, b⟩ := ih found
    refine ⟨a, ?_⟩
    rw [b]
    change hops (lower e) + 1 + i = _
    omega

private theorem observe {n i : Nat} {p c : Code} (got : readSlot n i p = some c) :
    c = selector p i n ∧ hops c = hops p + i := by
  induction n, i, p using readSlot.induct with
  | case1 | case3 => contradiction
  | case2 | case4 => cases got; exact ⟨rfl, rfl⟩
  | case5 n i p ih =>
    obtain ⟨a, b⟩ := ih got
    refine ⟨a, ?_⟩
    rw [b, hops]
    omega

private theorem item (s : Subst) {xs : List Nat} {i ret : Nat} (has : xs[i]? = some ret) :
    Packets.slot (subst s (domain xs)) i xs.length = some (s ret) := by
  induction i generalizing xs with
  | zero =>
    match xs with
    | [] => contradiction
    | [_] | _ :: _ :: _ => cases has; simp [domain, subst, Packets.slot]
  | succ i ih =>
    match xs with
    | [] | [_] => contradiction
    | _ :: y :: ys => exact ih (xs := y :: ys) has

theorem selected {xs args : List Nat} {pick stages ret pos : Nat}
    (ok : entry xs pick stages args ret pos = true) :
    domain args = domain xs ∧ xs[pick]? = some ret ∧ pos = pick ∧
      readSlot xs.length pos .env = some (selector .env pick xs.length) := by
  have valid := (Bool.and_eq_true_iff.mp ok).2
  unfold check at valid
  split at valid
  next a term code typed executable =>
    have ⟨resultTy, index⟩ := origin typed
    have ⟨codeAt, index'⟩ := observe executable
    simp only [verify, Bool.and_eq_true, decide_eq_true_eq, Shape.arrow.injEq] at valid
    rw [valid.2] at index'
    rw [← valid.1.2] at resultTy
    simp only [Option.map_eq_some_iff, Shape.param.injEq] at resultTy
    obtain ⟨_, has, rfl⟩ := resultTy
    have : pos = pick := Nat.add_left_cancel (index'.symm.trans index)
    exact ⟨valid.1.1, has, this, by rw [executable, codeAt, this]⟩
  next => contradiction

/-- The observed program returns the requested argument, even when
    specialization makes its value a product in the final slot. -/
theorem invoked {xs args : List Nat} {pick stages ret pos : Nat}
    (ok : entry xs pick stages args ret pos = true)
    (h : Host V) (r : Params ρ V) (s : Subst)
    (x : Value ρ (subst s (domain xs))) (v : Raw V)
    (valid : Represents h r (subst s (domain xs)) x v) :
    ∃ code y w, readSlot xs.length pos .env = some code ∧
      Selects (subst s (domain xs)) x pick xs.length (s ret) y ∧
      Runs h code v w ∧ Represents h r (s ret) y w ∧
      ∀ other, Runs h code v other → other = w := by
  obtain ⟨_, has, _, read⟩ := selected ok
  obtain ⟨y, w, src, run, rel⟩ := projection x valid .env (item s has)
  exact ⟨_, y, w, read, src, run, rel, fun _ other => unique other run⟩

#print axioms invoked

private theorem parameters (xs ys : List Nat) (same : domain xs = domain ys) : xs = ys := by
  induction xs generalizing ys with
  | nil => cases ys with
    | nil => rfl
    | cons y ys => cases ys <;> simp [domain] at same
  | cons x xs ih =>
    cases ys with
    | nil => cases xs <;> simp [domain] at same
    | cons y ys =>
      cases xs <;> cases ys <;> simp only [domain] at same
      · cases same; rfl
      · contradiction
      · contradiction
      · obtain ⟨head, tail⟩ := Shape.pair.inj same
        obtain rfl := Shape.param.inj head
        exact congrArg (x :: ·) (ih _ tail)

theorem formed {xs args : List Nat} {pick stages ret pos : Nat}
    (ok : entry xs pick stages args ret pos = true)
    (layout : Formation.Layout T) (dst : Formation.NativeOps Q T) :
    Formation.accepts layout dst ((args.map Shape.param).map layout.rep)
      (.load pos) (layout.rep (.param ret)) := by
  obtain ⟨types, has, rfl, _⟩ := selected ok
  rw [parameters _ _ types]
  simp [Formation.accepts, List.getElem?_map, has]

#print axioms formed
#print axioms Formation.formed
#print axioms Formation.planned
#print axioms Formation.complete
#print axioms Formation.inverse
#print axioms Formation.assign
#print axioms Formation.linked
#print axioms PackageCalls.twice
#print axioms PackageCalls.bindings
#print axioms PackageCalls.forward
#print axioms PackageCalls.entered
#print axioms PackageCalls.rules
#print axioms PackageCalls.invoke

def accept (xs : List Nat) (pick : Nat) (host name line : String) : Bool := Id.run do
  let h :: f :: values := line.splitOn " " | return false
  unless h == host && f == name do return false
  let some (slot :: stages :: decl) := values.mapM String.toNat? | return false
  -- Plain JavaScript publishes a callable without a separate type declaration.
  if host == "js" then
    return decl.isEmpty && entry xs pick stages xs xs[pick]! slot
  let ret :: args := decl | return false
  return entry xs pick stages args ret slot

end ProjectionExamples

open ProjectionExamples

def main (argv : List String) : IO Unit := do
  let [path] := argv | throw (IO.userError "expected projection observations")
  let model := path == "--model-only"
  let rows ← if model then pure #[] else IO.FS.lines path
  let mut pos := 0
  for n in [2:5] do
    for i in [:n] do
      for (xs, variant) in [List.range n, (List.range n).reverse, List.replicate n 0].zipIdx do
        let name := s!"choose{n}{i}{variant}"
        let stages := if variant == 2 then 1 else n
        unless entry xs i stages xs xs[i]! i do throw (IO.userError s!"bad model for {name}")
        if entry xs i (stages-1) xs xs[i]! i || entry xs i (stages+1) xs xs[i]! i then
          throw (IO.userError s!"unnoticed stage count for {name}")
        for j in [:n] do
          if (xs[i]! != xs[j]! && check xs i xs xs[j]! i) ||
              (i != j && check xs i xs xs[i]! j) then
            throw (IO.userError s!"unnoticed change to {name} at {j}")
        unless model do
          for host in ["js", "ts", "python", "java", "go", "rust", "rust-shared", "swift", "haskell"] do
            let some line := rows[pos]? | throw (IO.userError s!"missing {host} {name}")
            unless accept xs i host name line do throw (IO.userError s!"wrong {host} {name} in {line}")
            pos := pos + 1
  unless pos == rows.size do throw (IO.userError "unexpected extra projection")

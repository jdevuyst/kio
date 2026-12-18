import KioSurface.BackendPackets
import KioSurface.BackendStages

namespace Kio.Backend.Recovery

open Typed.Packets Typed.Erasure Stages

/-- A leaf can be any computation, including one producing a pair.
    Only recognized calls of the intrinsic carry structure. -/
inductive Input where
  | leaf (id : Nat)
  | pair (x y : Input)
  | wrap (packet : Input)
  deriving Repr, DecidableEq

def components : Input → Option (Input × Input)
  | .leaf _ => none
  | .wrap inner => components inner
  | .pair x y => some (x, y)

/-- Take precisely the requested number of pair boundaries. -/
def expose : Nat → Input → Option (Input × List Input)
  | 0, x => some (x, [])
  | n + 1, x => do
    let (a, b) ← components x
    let (y, ys) ← expose n b
    return (a, y :: ys)

/-- A whole argument can be a product too. -/
def pack (first : Input) : List Input → Input
  | [] => first
  | next :: rest => .pair first (pack next rest)

theorem exactCut (x : Input) (xs : List Input) :
    expose xs.length (pack x xs) = some (x, xs) := by
  induction xs generalizing x with
  | nil => rfl
  | cons y ys ih => simp [pack, expose, components, ih]

def wrappers : Nat → Input → Input
  | 0, p => p
  | n+1, p => .wrap (wrappers n p)

theorem wrapped (n k : Nat) (p : Input) :
    expose (n+1) (wrappers k p) = expose (n+1) p := by
  have hc : components (wrappers k p) = components p := by
    induction k with
    | zero => rfl
    | succ _ ih => exact ih
  simp [expose, hc]

variable {σ E V R : Type}
abbrev Effects (σ E V : Type) := Nat → Run σ E (Raw V)

def eval (f : Effects σ E V) : Input → Run σ E (Raw V)
  | .leaf i => f i
  | .wrap x => eval f x
  | .pair x y => seqRun (eval f x) fun a => seqRun (eval f y) fun b => ret (.pair a b)

theorem boundary (f : Effects σ E V) (p : Input) (ok : components p = some (x, y)) :
    eval f p = eval f (.pair x y) := by
  induction p with
  | leaf => contradiction
  | pair a b => simp [components] at ok; rw [ok.1, ok.2]
  | wrap _ ih => exact ih ok

theorem preserves (n : Nat) (p : Input) (ok : expose n p = some (x, xs)) :
    xs.length = n ∧ ∀ {σ E V} (f : Effects σ E V), eval f p = eval f (pack x xs) := by
  induction n generalizing p x xs with
  | zero =>
    simp [expose] at ok
    simp [ok.1, ok.2, pack]
  | succ n ih =>
    cases hc : components p with
    | none => simp [expose, hc] at ok
    | some ab =>
      obtain ⟨a, b⟩ := ab
      cases he : expose n b with
      | none => simp [expose, hc, he] at ok
      | some rest =>
        obtain ⟨y, ys⟩ := rest
        have h := ih _ he
        simp [expose, hc, he] at ok
        rw [← ok.1, ← ok.2]
        refine ⟨by simp [h.1], ?_⟩
        intro σ E V f
        rw [boundary f _ hc]
        simp [pack, eval, h.2 f]

theorem order (f : Effects σ E V) (x : Input) (xs : List Input) :
    eval f (pack x xs) = seqRun (operands ((x :: xs).map (eval f))) (fun vs => ret (packet vs)) := by
  induction xs generalizing x with
  | nil => simp [pack, operands, bind_assoc, left, packet, right]
  | cons y ys ih =>
    simp only [pack, eval, ih, List.map_cons, operands, bind_assoc, left, packet]

/-- Project a computed packet once. A failed projection denotes a
    malformed input, distinguished from an exception evaluating it. -/
def project (f : Effects σ E V) (n : Nat) (p : Input) :=
  seqRun (eval f p) (fun v => ret (binders (n+1) v))

def prepared (f : Effects σ E V) (n : Nat) (p : Input) :=
  match expose n p with
  | none => project f n p
  | some (x, xs) => seqRun (stage ((x :: xs).map (eval f)) []) (fun vs => ret (some vs))

theorem operandsCount (args : List (Run σ E (Raw V))) (a b : List (Raw V) → Run σ E R)
    (same : ∀ vs, vs.length = args.length → a vs = b vs) :
    seqRun (operands args) a = seqRun (operands args) b := by
  induction args generalizing a b with
  | nil => simpa [operands, left] using same [] rfl
  | cons x xs ih =>
    simp only [operands, bind_assoc, left]
    congr 1
    funext v
    apply ih
    intro vs hv
    exact same _ (by simp [hv])

theorem recovered (f : Effects σ E V) (n : Nat) (p : Input) :
    prepared f n p = project f n p := by
  unfold prepared
  split
  · rfl
  · rename_i x xs h
    obtain ⟨size, eq⟩ := preserves n p h
    unfold project
    rw [eq f, order, staged]
    simp only [bind_assoc, left, List.reverse_nil, List.nil_append]
    apply operandsCount
    intro vs hv
    have hlen : vs.length = n + 1 := by simpa [size] using hv
    rw [← hlen, recover]

theorem consumed (f : Effects σ E V) (n : Nat) (p : Input)
    (k : Option (List (Raw V)) → Run σ E R) :
    seqRun (prepared f n p) k = seqRun (eval f p) (fun v => k (binders (n+1) v)) := by
  simp [recovered, project, bind_assoc, left]

inductive Arg where
  | ty
  | value (p : Input)

def values : List Arg → Option (List Input)
  | [] => some []
  | .value p :: rest => (values rest).map (p :: ·)
  | .ty :: _ => none

def readTypes : List Arg → Nat × List Arg
  | .ty :: rest => let (n, vs) := readTypes rest; (n + 1, vs)
  | rest => (0, rest)

def select (joins : Nat) : List Input → Option (List Input)
  | [p] => (expose joins p).map fun (x, xs) => x :: xs
  | xs => if xs.length = joins + 1 then some xs else none

def classify (types joins : Nat) (args : List Arg) : Option (Nat × List Input) := do
  let (n, rest) := readTypes args
  if n != 0 && n != types then none
  else
    let xs ← values rest
    return (n, ← select joins xs)

private theorem inputs (ps : List Input) (n : Nat) :
    readTypes (List.replicate n .ty ++ ps.map Arg.value) = (n, ps.map Arg.value) := by
  induction n with
  | zero => cases ps <;> rfl
  | succ _ ih => simp [List.replicate_succ, readTypes, ih]

private theorem readValues (ps : List Input) : values (ps.map Arg.value) = some ps := by
  induction ps <;> simp [values, *]

private theorem origin (args : List Arg) :
    args = List.replicate (readTypes args).1 .ty ++ (readTypes args).2 := by
  induction args with
  | nil => rfl
  | cons a rest ih =>
    cases a with
    | ty => simpa [readTypes, List.replicate_succ] using congrArg (Arg.ty :: ·) ih
    | value => rfl

private theorem onlyValues (args : List Arg) (ps : List Input) (ok : values args = some ps) :
    args = ps.map Arg.value := by
  induction args generalizing ps with
  | nil => simp [values] at ok; simp [← ok]
  | cons a rest ih =>
    cases a with
    | ty => contradiction
    | value x =>
      cases h : values rest with
      | none => simp [values, h] at ok
      | some ys =>
        simp [values, h] at ok
        rw [← ok, ih ys h]; rfl

private theorem size (n : Nat) (ps : List Input) (ok : select n ps = some xs) :
    xs.length = n + 1 := by
  cases ps with
  | nil => simp [select] at ok
  | cons p more =>
    cases more with
    | nil =>
      cases h : expose n p with
      | none => simp [select, h] at ok
      | some v =>
        obtain ⟨y, ys⟩ := v
        have count := (preserves n p h).1
        simp [select, h] at ok
        simp [← ok, count]
    | cons q qs =>
      simp only [select] at ok
      split at ok
      · cases ok; assumption
      · contradiction

theorem accepted (ok : classify types joins args = some (n, xs)) :
    (n = 0 ∨ n = types) ∧ xs.length = joins + 1 ∧
    ∃ ps, args = List.replicate n .ty ++ ps.map Arg.value ∧ select joins ps = some xs := by
  have fromArgs := origin args
  generalize eq : readTypes args = pair at fromArgs
  obtain ⟨count, tail⟩ := pair
  simp only [classify, eq] at ok
  split at ok
  · contradiction
  · rename_i allowed
    cases hv : values tail with
    | none => simp [hv] at ok
    | some ps =>
      cases hs : select joins ps with
      | none => simp [hv, hs] at ok
      | some us =>
        simp [hv, hs] at ok
        obtain ⟨rfl, rfl⟩ := ok
        refine ⟨?_, size joins ps hs, ps, ?_, hs⟩
        · simp at allowed; omega
        · rw [onlyValues tail ps hv] at fromArgs
          exact fromArgs

theorem typed (types joins : Nat) (ps : List Input) :
    classify types joins (List.replicate types .ty ++ ps.map Arg.value) =
      (select joins ps).map fun xs => (types, xs) := by
  simp only [classify, inputs, readValues]
  cases h : select joins ps <;> simp [h]

theorem direct (types : Nat) (x : Input) (xs : List Input) :
    classify types xs.length (List.replicate types .ty ++ (x :: xs).map Arg.value) =
      some (types, x :: xs) := by
  rw [typed]
  cases xs with
  | nil => rfl
  | cons _ _ => simp [select]

theorem grouped (types : Nat) (x : Input) (xs : List Input) :
    classify types xs.length (List.replicate types .ty ++ [pack x xs].map Arg.value) =
      some (types, x :: xs) := by
  rw [typed types xs.length [pack x xs]]
  simp [select, exactCut]

/-- A directly visible spine can go straight to the handlers. Otherwise
    the compiler binds the entire argument before taking any projections. -/
def recoveredCall (f : Effects σ E V) (types joins : Nat) (p : Input) :=
  match classify types joins (List.replicate types .ty ++ [p].map Arg.value) with
  | none => project f joins p
  | some (_, xs) => seqRun (stage (xs.map (eval f)) []) (fun vs => ret (some vs))

theorem complete (f : Effects σ E V) (types joins : Nat) (p : Input)
    (k : Option (List (Raw V)) → Run σ E R) :
    seqRun (recoveredCall f types joins p) k =
      seqRun (eval f p) (fun v => k (binders (joins+1) v)) := by
  rw [← consumed]
  unfold recoveredCall
  rw [typed types joins [p]]
  cases h : expose joins p with
  | none => simp [select, prepared, h]
  | some v => cases v; simp [select, prepared, h]


/-- A function parameter is either a type parameter or a named value.
    The path test reads a single, unqualified name. -/
def continuation (path : Input → Option String) (immediate : Input → Bool)
    (params : List (Option String)) (callee : List String) (args : List Arg) :
    Option (String × Input × Input) := do
  let [some name] := params | none
  if callee ≠ ["__either__"] then none else
    let (_, [test, left, right]) ← classify 3 2 args | none
    if path test = some name ∧ immediate left ∧ immediate right then
      some (name, left, right)
    else none

theorem exactly (path : Input → Option String) (immediate : Input → Bool)
    (params : List (Option String)) (callee : List String) (args : List Arg) :
    continuation path immediate params callee args = some (name, a, b) ↔
    params = [some name] ∧ callee = ["__either__"] ∧
    immediate a = true ∧ immediate b = true ∧
    ∃ n ps test, (n = 0 ∨ n = 3) ∧
      args = List.replicate n .ty ++ ps.map Arg.value ∧
      select 2 ps = some [test, a, b] ∧ path test = some name := by
  constructor
  · intro ok
    match params with
    | [] | none :: _ | _ :: _ :: _ => simp [continuation] at ok
    | [some x] =>
      by_cases right : callee = ["__either__"]
      · subst callee
        cases found : classify 3 2 args with
        | none => simp [continuation, found] at ok
        | some pair =>
          obtain ⟨n, xs⟩ := pair
          obtain ⟨len, shape, ps, eq, sel⟩ := accepted found
          match xs with
          | [v, l, r] =>
            simp [continuation, found] at ok
            obtain ⟨⟨h, ha, hb⟩, rfl, rfl, rfl⟩ := ok
            exact ⟨rfl, rfl, ha, hb, n, ps, v, len, eq, sel, h⟩
          | [] | [_] | [_,_] | _ :: _ :: _ :: _ :: _ => simp at shape
      · simp [continuation, right] at ok
  · rintro ⟨rfl, rfl, ha, hb, n, ps, v, len, rfl, sel, h⟩
    have found : classify 3 2 (List.replicate n .ty ++ ps.map Arg.value) =
        some (n, [v, a, b]) := by
      simp only [classify, inputs, readValues]
      rcases len with rfl | rfl <;> simp [sel]
    simp [continuation, found, ha, hb, h]

/- Project a scan onto one live node. A call is a sequence of reads
   starting with its callee. A let reads its initializer before masking.
   A recognized continuation reads only its two handlers. -/
inductive Walk where
  | skip
  | read (name : String)
  | both (a b : Walk)
  | mask (params : List String) (body : Walk)
  | inner (key : Nat) (name : String) (body : Walk)

def freeName (x : String) : Walk → Bool
  | .skip => false
  | .read y => x == y
  | .both a b => freeName x a || freeName x b
  | .mask ps t => !(ps.contains x) && freeName x t
  | .inner _ y t => x != y && freeName x t

abbrev Scope := String → Option Nat

def observed (k : Nat) (s : Scope) : Walk → Bool
  | .skip => false
  | .read y => s y == some k
  | .both a b => observed k s a || observed k s b
  | .mask ps t => observed k (fun x => if x ∈ ps then none else s x) t
  | .inner id y t => observed k (fun x => if x = y then some id else s x) t

def distinct (k : Nat) : Walk → Prop
  | .skip | .read _ => True
  | .both a b => distinct k a ∧ distinct k b
  | .mask _ t => distinct k t
  | .inner id _ t => id ≠ k ∧ distinct k t

theorem lexical (fresh : distinct k body) (s : Scope) :
    observed k s body = true ↔ ∃ x, s x = some k ∧ freeName x body = true := by
  induction body generalizing s with
  | skip | read => simp [observed, freeName]
  | both a b ia ib =>
    simp only [distinct] at fresh
    simp only [observed, freeName, Bool.or_eq_true, ia fresh.1, ib fresh.2,
      and_or_left, exists_or]
  | mask ps t ih =>
    simp only [distinct] at fresh
    simp only [observed, ih fresh, freeName, Bool.and_eq_true]
    apply exists_congr
    intro x
    by_cases h : x ∈ ps <;> simp [h]
  | inner id y t ih =>
    simp only [distinct] at fresh
    simp only [observed, ih fresh.2, freeName, Bool.and_eq_true, bne_iff_ne]
    apply exists_congr
    intro x
    by_cases h : x = y <;> simp [h, fresh.1]

/-- Both entry from an enclosing scan and a fresh scan give the same
    answer for the new candidate, even if it shadows an older binder. -/
theorem local_capture (name : String) (fresh : distinct k body) (s : Scope)
    (notActive : ∀ x, s x ≠ some k) :
    observed k (fun x => if x = name then some k else s x) body = freeName name body := by
  apply Bool.eq_iff_iff.mpr
  rw [lexical fresh]
  constructor
  · rintro ⟨x, atX, used⟩
    split at atX
    · subst x; exact used
    · exact False.elim (notActive x atX)
  · intro used
    exact ⟨name, by simp, used⟩

end Kio.Backend.Recovery

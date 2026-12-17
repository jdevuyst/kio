namespace Kio.Surface.Loop

variable {Q F V E A : Type}

/-- A straight-line segment ends by transferring to a member, saving
    a continuation first, or delivering a value to the caller. -/
inductive Exit (Q F V : Type) where
  | jump (q : Q)
  | push (q : Q) (f : F)
  | give (v : V)

structure Program (Q F V E : Type) where
  segment : Q → E × Exit Q F V
  resume : F → V → Q

inductive Source (Q F V : Type) where
  | member (q : Q) (rest : List F)
  | resume (f : F) (v : V) (rest : List F)

def source (p : Program Q F V E) (s : Source Q F V) : E × Sum (Source Q F V) V :=
  let (q, rest) := match s with
    | .member q k => (q, k)
    | .resume f v k => (p.resume f v, k)
  let (ev, op) := p.segment q
  (ev, match op with
    | .jump u => .inl (.member u rest)
    | .push u f => .inl (.member u (f :: rest))
    | .give v => match rest with
      | [] => .inr v
      | f :: k => .inl (.resume f v k))

/-- An invocation nested inside the present step keeps a frame live.
    Returning a packet ends that step even if the packet holds code. -/
inductive Native (A : Type) where
  | yield (x : A)
  | enter (body : Unit → Native A)

def finish : Native A → A
  | .yield a => a
  | .enter b => finish (b ())

def depth : Native A → Nat
  | .yield _ => 0
  | .enter b => 1 + depth (b ())

inductive Packet (Q V : Type) where
  | start (q : Q) (k : V → Native (Sum (Packet Q V) V))
  | later (thunk : Unit → Q × (V → Native (Sum (Packet Q V) V)))

abbrev Handler (Q V : Type) := V → Native (Sum (Packet Q V) V)

def schedule (p : Program Q F V E) (f : F) (k : Handler Q V) : Handler Q V :=
  fun v => .yield (.inl (.later fun _ => (p.resume f v, k)))

def transfer (p : Program Q F V E) (k : Handler Q V) :
    Exit Q F V → Native (Sum (Packet Q V) V)
  | .jump u => .yield (.inl (.start u k))
  | .push u f => .yield (.inl (.start u (schedule p f k)))
  | .give v => .enter fun _ => k v

def turn (p : Program Q F V E) (s : Packet Q V) : E × Native (Sum (Packet Q V) V) :=
  let (q, k) := match s with
    | .start q k => (q, k)
    | .later thunk => thunk ()
  let (ev, op) := p.segment q
  (ev, transfer p k op)

def save (p : Program Q F V E) : List F → Handler Q V
  | [] => fun v => .yield (.inr v)
  | f :: fs => schedule p f (save p fs)

def lower (p : Program Q F V E) : Source Q F V → Packet Q V
  | .member q fs => .start q (save p fs)
  | .resume f v fs => .later fun _ => (p.resume f v, save p fs)

def kind : Packet Q V → Nat
  | .start .. => 0
  | .later .. => 1

theorem one (p : Program Q F V E) (s : Source Q F V) :
    let result := turn p (lower p s)
    (result.1, finish result.2) = Prod.map id (Sum.map (lower p) id) (source p s) ∧
    kind (lower p s) + depth result.2 ≤ 2 := by
  cases s with
  | member q fs =>
    cases h : p.segment q with | mk ev op =>
      cases fs <;> cases op <;>
        simp [turn, lower, source, h, transfer, save, schedule, finish, depth, kind]
  | resume f v fs =>
    cases h : p.segment (p.resume f v) with | mk ev op =>
      cases fs <;> cases op <;>
        simp [turn, lower, source, h, transfer, save, schedule, finish, depth, kind]

/-- Limit observation to a finite number of loop turns. The result
    retains the exact suspended state when observation stops. -/
def observe (p : Program Q F V E) : Nat → Source Q F V → List E × Sum (Source Q F V) V
  | 0, s => ([], .inl s)
  | n+1, s =>
    let (event, next) := source p s
    match next with
    | .inr v => ([event], .inr v)
    | .inl t =>
      let (events, out) := observe p n t
      (event :: events, out)

/-- On an iterative driver each step returns before the next starts.
    Track the largest pending generated invocation depth over all steps. -/
def drive (p : Program Q F V E) : Nat → Packet Q V → List E × Sum (Packet Q V) V × Nat
  | 0, s => ([], .inl s, 0)
  | n+1, s =>
    let (event, calls) := turn p s
    let used := kind s + depth calls
    match finish calls with
    | .inr v => ([event], .inr v, used)
    | .inl t =>
      let (events, out, peak) := drive p n t
      (event :: events, out, max used peak)

theorem prefixSafe (p : Program Q F V E) (n : Nat) (s : Source Q F V) :
    ∃ peak ≤ 2, drive p n (lower p s) =
      ((observe p n s).1, Sum.map (lower p) id (observe p n s).2, peak) := by
  induction n generalizing s with
  | zero => exact ⟨0, by decide, rfl⟩
  | succ n ih =>
    have ⟨matchStep, bound⟩ := one p s
    cases hs : source p s with
    | mk e next =>
      cases ht : turn p (lower p s) with
      | mk x c =>
        cases next with
        | inr v =>
          simp [hs, ht] at matchStep bound
          exact ⟨kind (lower p s) + depth c, bound, by simp [observe, drive, hs, ht, matchStep]⟩
        | inl t =>
          simp [hs, ht] at matchStep bound
          obtain ⟨peak, h, eq⟩ := ih t
          exact ⟨max (kind (lower p s) + depth c) peak,
            by omega, by simp [observe, drive, hs, ht, matchStep, eq]⟩

/-- A host can run several drivers in succession, or wait for a nested
    invocation. Only the latter retains the waiting caller's frames. -/
inductive Activity (Q F V : Type) where
  | run (limit : Nat) (s : Source Q F V)
  | after (first second : Activity Q F V)
  | wait (nested : Activity Q F V)

def waits : Activity Q F V → Nat
  | .run .. => 0
  | .after a b => max (waits a) (waits b)
  | .wait a => 1 + waits a

def peak (p : Program Q F V E) (base : Nat) : Activity Q F V → Nat
  | .run n s => base + (drive p n (lower p s)).2.2
  | .after a b => max (peak p base a) (peak p base b)
  | .wait a => peak p (base + 1) a

theorem nesting (p : Program Q F V E) (a : Activity Q F V) (base : Nat) :
    base + waits a ≤ peak p base a ∧ peak p base a ≤ base + waits a + 2 := by
  induction a generalizing base with
  | run n s =>
    obtain ⟨_, bound, h⟩ := prefixSafe p n s
    simp only [waits, peak, h]
    omega
  | after a b ih jh =>
    have := ih base
    have := jh base
    simp only [waits, peak]
    omega
  | wait a ih =>
    have := ih (base + 1)
    simp only [waits, peak]
    omega

end Kio.Surface.Loop

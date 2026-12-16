namespace Kio.Backend

/- State includes the host heap. Events can record complete calls, callback
   identities and return values. A raised exception keeps its trace and heap. -/
structure Outcome (σ E A : Type) where
  trace : List E
  heap : σ
  answer : Except E A

abbrev Run (σ E A : Type) := σ → Outcome σ E A
variable {σ E A B C R : Type}

def ret (x : A) : Run σ E A := fun s => ⟨[], s, .ok x⟩

def seqRun (f : Run σ E A) (k : A → Run σ E B) : Run σ E B := fun s =>
  match f s with
  | ⟨t, s', .error e⟩ => ⟨t, s', .error e⟩
  | ⟨t, s', .ok a⟩ =>
    let out := k a s'
    ⟨t ++ out.trace, out.heap, out.answer⟩

/- Source argument evaluation builds a list by cons. Emitted temporaries
   extend an accumulator in reverse order. No commutativity of effects. -/
def operands : List (Run σ E A) → Run σ E (List A)
  | [] => ret []
  | a :: rest => seqRun a fun v => seqRun (operands rest) fun vs => ret (v :: vs)

def stage : List (Run σ E A) → List A → Run σ E (List A)
  | [], acc => ret acc.reverse
  | a :: rest, acc => seqRun a fun v => stage rest (v :: acc)

theorem staged (xs : List (Run σ E A)) (acc : List A) :
    stage xs acc = seqRun (operands xs) (fun vs => ret (acc.reverse ++ vs)) := by
  induction xs generalizing acc with
  | nil => funext s; simp [stage, operands, seqRun, ret]
  | cons x xs ih =>
    funext s
    simp only [stage, operands, ih, seqRun]
    cases x s with
    | mk t h ans =>
      cases ans with
      | error => rfl
      | ok a =>
        cases hh : operands xs h with
        | mk t' h' ans' =>
          cases ans' <;> simp [ret, hh]

def application (f : Run σ E (List A → Run σ E B)) (args : List (Run σ E A)) :=
  seqRun f fun fn => seqRun (operands args) fn

def emitted (f : Run σ E (List A → Run σ E B)) (args : List (Run σ E A)) :=
  seqRun f fun fn => seqRun (stage args []) fn

theorem call_order (f : Run σ E (List A → Run σ E B)) (args : List (Run σ E A)) :
    emitted f args = application f args := by
  have h : stage args [] = operands args := by
    rw [staged]
    funext s
    simp only [seqRun]
    cases operands args s with
    | mk t h ans => cases ans <;> simp [ret]
  rw [emitted, h, application]

/- A factory certified to be a value can move into an arm. Every other
   producer runs before dispatch. The chosen invocation can itself be a
   complete nested elimination. -/
inductive Factory (σ E A : Type)
  | ready (f : A)
  | compute (f : Run σ E A)

def produce : Factory σ E A → Run σ E A
  | .ready f => ret f
  | .compute p => p

def prepare (f : Factory σ E A) (k : A → Run σ E B) : Run σ E B :=
  match f with
  | .ready v => k v
  | .compute p => seqRun p k

theorem prepare_correct (f : Factory σ E A) (k : A → Run σ E B) :
    prepare f k = seqRun (produce f) k := by
  cases f with
  | ready v => funext s; simp [prepare, produce, ret, seqRun]
  | compute => rfl

def strictEither (v : Run σ E (Sum A B)) (l : Factory σ E (A → Run σ E R))
    (r : Factory σ E (B → Run σ E R)) :=
  seqRun v fun x => seqRun (produce l) fun a => seqRun (produce r) fun b => Sum.elim a b x

def dispatch (v : Run σ E (Sum A B)) (l : Factory σ E (A → Run σ E R))
    (r : Factory σ E (B → Run σ E R)) :=
  seqRun v fun x => prepare l fun a => prepare r fun b =>
    match x with
    | .inl p => a p
    | .inr q => b q

theorem either_order (v : Run σ E (Sum A B)) (l : Factory σ E (A → Run σ E R))
    (r : Factory σ E (B → Run σ E R)) :
    dispatch v l r = strictEither v l r := by
  unfold dispatch strictEither
  congr 1
  funext x
  cases x <;> simp only [prepare_correct, Sum.elim]

/- A is a common carrier, e.g. a tagged union of the different payloads.
   In particular the terminal payload may itself be a sum. -/
inductive Spine (A : Type)
  | stop (payload : A)
  | next (tail : Spine A)

def nested : List (A → R) → Spine A → Option R
  | [], _ => none
  | f :: _, .stop a => some (f a)
  | _ :: fs, .next s => nested fs s

def decode : Spine A → Nat × A
  | .stop a => (0, a)
  | .next tail => let p := decode tail; (p.1 + 1, p.2)

def indexed (arms : List (A → R)) (s : Spine A) : Option R :=
  let (i, a) := decode s
  arms[i]?.map (fun f => f a)

theorem chain (arms : List (A → R)) (s : Spine A) :
    indexed arms s = nested arms s := by
  induction s generalizing arms with
  | stop => cases arms <;> rfl
  | next t ih =>
    cases arms with
    | nil => simp [indexed, nested]
    | cons f fs => simpa [indexed, nested, decode] using ih fs

/- Injecting at a valid index never hits a missing case. -/
def inject : Nat → A → Spine A
  | 0, a => .stop a
  | i+1, a => .next (inject i a)

theorem selected (arms : List (A → R)) (i : Nat) (a : A) (h : i < arms.length) :
    indexed arms (inject i a) = some (arms[i] a) := by
  have hd : decode (inject i a) = (i, a) := by
    induction i with
    | zero => rfl
    | succ i ih => simp [inject, decode, ih (Nat.lt_of_succ_lt h)]
  simp [indexed, hd, h]

/- One visibility scope and one native collision class. Nat denotes the
   canonical lookup key, after case conversion and target escaping. -/
abbrev Entries := List (Nat × Nat)

def resolve (key : Nat) : Entries → Option Nat
  | [] => none
  | (k, owner) :: rest => if key = k then some owner else resolve key rest

def claim (env : Entries) (owner : Nat) : List Nat → Option Entries
  | [] => none
  | key :: more =>
    if (resolve key env).isSome then claim env owner more
    else some ((key, owner) :: env)

def Extends (before after : Entries) : Prop :=
  ∀ k n, resolve k before = some n → resolve k after = some n

theorem reservation (env : Entries) (owner : Nat) (keys : List Nat)
    (out : Entries) (ok : claim env owner keys = some out) :
    Extends env out ∧ ∃ k ∈ keys, resolve k env = none ∧ resolve k out = some owner := by
  induction keys with
  | nil => simp [claim] at ok
  | cons k rest ih =>
    cases hk : resolve k env with
    | none =>
      simp [claim, hk] at ok
      subst out
      refine ⟨?_, k, List.mem_cons_self .., hk, by simp [resolve]⟩
      intro q n h
      have different : q ≠ k := by
        intro eq
        subst q
        rw [hk] at h
        contradiction
      simp [resolve, different, h]
    | some v =>
      simp [claim, hk] at ok
      obtain ⟨old, key, seen, fresh, lookup⟩ := ih ok
      exact ⟨old, key, List.mem_cons_of_mem k seen, fresh, lookup⟩

def extend : Entries → List (Nat × List Nat) → Option Entries
  | env, [] => some env
  | env, (n, ks) :: more => (claim env n ks).bind fun next => extend next more

theorem history (incoming : List (Nat × List Nat)) (env out : Entries)
    (ok : extend env incoming = some out) : Extends env out := by
  induction incoming generalizing env with
  | nil =>
    simp [extend] at ok
    subst out
    exact fun _ _ h => h
  | cons request rest ih =>
    obtain ⟨id, ks⟩ := request
    cases h : claim env id ks with
    | none => simp [extend, h] at ok
    | some next =>
      simp [extend, h] at ok
      exact fun k n old => ih next ok k n ((reservation env id ks next h).1 k n old)

variable {V W : Type}

/- Every host supplies different constructors and a one-level view.
   The counter is the number of *remaining tests*, one less than the
   number of arms. The final value need not be a sum at all. -/
structure Encoding (V : Type) where
  left : V → V
  right : V → V
  view : V → Sum V V
  onLeft : ∀ v, view (left v) = .inl v
  onRight : ∀ v, view (right v) = .inr v

def encode (c : Encoding V) : Nat → Nat → V → V
  | 0, _, v => v
  | _+1, 0, v => c.left v
  | n+1, i+1, v => c.right (encode c n i v)

def peel (c : Encoding V) : Nat → V → Spine V
  | 0, v => .stop v
  | n+1, v =>
    match c.view v with
    | .inl a => .stop a
    | .inr b => .next (peel c n b)

theorem roundtrip (c : Encoding V) (n i : Nat) (v : V) (h : i ≤ n) :
    peel c n (encode c n i v) = inject i v := by
  induction n generalizing i with
  | zero =>
    have hi := Nat.eq_zero_of_le_zero h
    subst i
    rfl
  | succ n ih =>
    cases i with
    | zero => simp [encode, peel, c.onLeft, inject]
    | succ i => simp [encode, peel, c.onRight, ih i (Nat.le_of_succ_le_succ h), inject]

theorem dispatch_payload (c : Encoding V) (arms : List (V → R))
    (n i : Nat) (size : arms.length = n + 1) (v : V) (h : i < arms.length) :
    indexed arms (peel c n (encode c n i v)) = some (arms[i] v) ∧
    nested arms (peel c n (encode c n i v)) = some (arms[i] v) := by
  have le : i ≤ n := Nat.le_of_lt_succ (show i < n + 1 by rw [← size]; exact h)
  rw [roundtrip c n i v le, ← chain, selected arms i v h]
  exact ⟨rfl, rfl⟩

/- The result is related to the declared return type, even when the
   target carries both arguments in the same erased representation. -/
abbrev Rep (A V : Type) := A → V → Prop
def Implements (ra : Rep A V) (rb : Rep B W) (f : A → B) (g : V → W) : Prop :=
  ∀ a v, ra a v → rb (f a) (g v)

def pair (ra : Rep A V) (rb : Rep B W) : Rep (A × B) (V × W) :=
  fun ab vw => ra ab.1 vw.1 ∧ rb ab.2 vw.2

def erasedLeft (p : V × V) : V := p.1

theorem keep_left (ra : Rep A V) (rb : Rep B V) :
    Implements (pair ra rb) ra Prod.fst erasedLeft := by
  exact fun _ _ related => related.1

theorem callback (ra : Rep A V) (rb : Rep B W) :
    Implements (pair (Implements ra rb) ra) rb
      (fun p => p.1 p.2) (fun p => p.1 p.2) := by
  exact fun _ _ input => input.1 _ _ input.2

/- A closure captures an environment when exported. The receiving package
   uses its local table only to locate the callback. -/
structure Closure (H A R : Type) where
  saved : H
  body : H → A → R

def invoke {H : Type} (guest : H) (fn : Closure H A R) (x : A) : R :=
  let _ := guest
  fn.body fn.saved x

def forward {H : Type} (hosts : List H) (fn : Closure H A R) : Closure H A R :=
  match hosts with
  | [] => fn
  | h :: rest => forward rest ⟨h, fun receiver => invoke receiver fn⟩

theorem retained {H : Type} (hosts : List H) (guest : H) (fn : Closure H A R) (x : A) :
    invoke guest (forward hosts fn) x = fn.body fn.saved x := by
  induction hosts generalizing guest fn with
  | nil => rfl
  | cons h rest ih =>
    rw [forward, ih]
    rfl

/- Slots are addresses of observable fields, codes represent exact slot
   identities. An opaque object contributes its identity, never its content.
   A frame is kept on only the instance being called. -/
abbrev Heap := Nat → Nat
abbrev Frame := List (Nat × Nat)
abbrev Stack := List Frame

def observe (h : Heap) (fields : List Nat) : Frame :=
  fields.map (fun k => (k, h k))

def agrees (h : Heap) (stack : Stack) : Bool :=
  stack.all fun frame => frame.all fun kv => h kv.1 == kv.2

theorem observation (before now : Heap) (fields : List Nat) (outer : Stack) :
    agrees now (observe before fields :: outer) = true ↔
    (∀ k ∈ fields, now k = before k) ∧ agrees now outer = true := by
  simp [agrees, observe, List.all_eq_true]

inductive Reply (E A : Type) where
  | invalid
  | returned (value : A)
  | raised (e : E)

def finish (h : Heap) (stack : Stack) (valid : A → Bool) (result : Except E A) :
    Reply E A × Stack :=
  let reply := match result with
    | .error e => Reply.raised e
    | .ok a => if agrees h stack && valid a then .returned a else .invalid
  (reply, stack.tail)

theorem return_guard (h : Heap) (frame : Frame) (outer : Stack)
    (valid : A → Bool) (a : A) :
    (finish (E := E) h (frame :: outer) valid (.ok a)).1 = .returned a ↔
    agrees h (frame :: outer) = true ∧ valid a = true := by
  simp [finish]

theorem cleanup (h : Heap) (frame : Frame) (outer : Stack)
    (valid : A → Bool) (result : Except E A) :
    (finish h (frame :: outer) valid result).2 = outer := by
  rfl

theorem unwind (h : Heap) (frame : Frame) (outer : Stack)
    (valid : A → Bool) (e : E) :
    finish h (frame :: outer) valid (.error e) = (.raised e, outer) := by
  rfl

def leave (h : Heap) (count : Nat) (stack : Stack) : Stack :=
  match count with
  | 0 => stack
  | n+1 => leave h n (finish h stack (fun _ : Unit => true)
      (.error () : Except Unit Unit)).2

theorem nested_unwind (h : Heap) (inner outer : Stack) :
    leave h inner.length (inner ++ outer) = outer := by
  induction inner with
  | nil => rfl
  | cons frame rest ih => simpa [leave, finish] using ih

def checked (outer : Stack) (fields : List Nat) (valid : A → Bool)
    (admit : Bool) (run : Run Heap E A) (h : Heap) : List E × Heap × Reply E A × Stack :=
  if agrees h outer && admit then
    let out := run h
    (out.trace, out.heap, finish out.heap (observe h fields :: outer) valid out.answer)
  else ([], h, .invalid, outer)

theorem reentry (outer : Stack) (fields : List Nat) (valid : A → Bool)
    (admit : Bool) (run : Run Heap E A) (h : Heap)
    (bad : agrees h outer = false ∨ admit = false) :
    checked outer fields valid admit run h = ([], h, .invalid, outer) := by
  rcases bad with h' | h' <;> simp [checked, h']

theorem preservation (outer : Stack) (fields : List Nat) (valid : A → Bool)
    (run : Run Heap E A) (h : Heap) (entry : agrees h outer = true)
    (good : ∀ a, (run h).answer = .ok a →
      (∀ k ∈ fields, (run h).heap k = h k) ∧
      agrees (run h).heap outer = true ∧ valid a = true) :
    checked outer fields valid true run h =
      ((run h).trace, (run h).heap, (match (run h).answer with
         | .ok a => .returned a
         | .error e => .raised e), outer) := by
  cases hres : (run h).answer with
  | error => simp [checked, entry, hres, finish]
  | ok a =>
    obtain ⟨slots, old, value⟩ := good a hres
    have unchanged := (observation h (run h).heap fields outer).mpr ⟨slots, old⟩
    simp [checked, entry, hres, finish, unchanged, value]

end Kio.Backend

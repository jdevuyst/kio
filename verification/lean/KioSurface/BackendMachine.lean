import KioPrime.Fundamental
import KioPrime.Host

namespace Kio.Backend.Machine

open Kio.Prime

/-- The execution projection keeps type stages and drops type syntax.
    A host slot can be specialized without calling it. -/
inductive Code where
  | var (i : Nat) | unit | pair (x y : Code)
  | lam (b : Code) | delay (b : Code) | app (f a : Code)
  | force (f : Code) | bind (r b : Code)
  deriving DecidableEq, Repr

def lower : Term → Code
  | .var i => .var i
  | .unit => .unit
  | .pair l r => .pair (lower l) (lower r)
  | .lam _ b => .lam (lower b)
  | .tlam _ b => .delay (lower b)
  | .app f a => .app (lower f) (lower a)
  | .tapp f _ => .force (lower f)
  | .letE r b => .bind (lower r) (lower b)

def under (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | i+1 => f i + 1

def rename (f : Nat → Nat) : Code → Code
  | .var i => .var (f i)
  | .unit => .unit
  | .pair l r => .pair (rename f l) (rename f r)
  | .lam b => .lam (rename (under f) b)
  | .delay b => .delay (rename f b)
  | .app a b => .app (rename f a) (rename f b)
  | .force a => .force (rename f a)
  | .bind a b => .bind (rename f a) (rename (under f) b)

def push (s : Nat → Code) : Nat → Code
  | 0 => .var 0
  | i+1 => rename Nat.succ (s i)

def subst (s : Nat → Code) : Code → Code
  | .var i => s i
  | .unit => .unit
  | .pair l r => .pair (subst s l) (subst s r)
  | .lam b => .lam (subst (push s) b)
  | .delay b => .delay (subst s b)
  | .app a b => .app (subst s a) (subst s b)
  | .force a => .force (subst s a)
  | .bind a b => .bind (subst s a) (subst (push s) b)

def enter (b x : Code) := subst (fun | 0 => x | i+1 => .var i) b

theorem rename_slots (t : Term) (f : Nat → Nat) :
    lower (t.renameValue f) = rename f (lower t) := by
  induction t generalizing f <;> simp [Term.renameValue, lower, rename, *] <;> rfl

theorem specialize (t : Term) (n : Nat) (a : Ty) :
    lower (t.substituteType n a) = lower t := by
  induction t generalizing n a <;> simp [Term.substituteType, lower, *]

theorem lift (t : Term) (n : Nat) : lower (t.liftType n) = lower t := by
  induction t generalizing n <;> simp [Term.liftType, lower, *]

theorem substitution (t : Term) (s : Nat → Term) :
    lower (t.substituteValues s) = subst (fun i => lower (s i)) (lower t) := by
  induction t generalizing s <;>
    simp [Term.substituteValues, lower, subst, lift, *] <;>
    congr 2 <;> funext i <;> cases i <;> first | rfl | exact rename_slots _ _

theorem bind_value (t x : Term) :
    lower (t.substituteValue x) = enter (lower t) (lower x) := by
  unfold Term.substituteValue enter
  rw [substitution]
  congr 1
  funext i
  cases i <;> rfl

inductive Event where
  | value
  | step (c : Code)
  | ask (host argument : Code) (resume : Code → Code)
  | fault

def liftEvent (wrap : Code → Code) (ready : Event) : Event → Event
  | .value => ready
  | .step c => .step (wrap c)
  | .ask h a k => .ask h a (fun v => wrap (k v))
  | .fault => .fault

def supplied : Code → Bool
  | .var _ => true
  | .force f => supplied f
  | _ => false

def invoke (f a : Code) : Event :=
  if supplied f then .ask f a id else
  match f with
  | .lam b => .step (enter b a)
  | _ => .fault

def openStage (f : Code) : Event :=
  if supplied f then .value else
  match f with
  | .delay b => .step b
  | _ => .fault

def tick : Code → Event
  | .var _ | .unit | .lam _ | .delay _ => .value
  | .pair l r => liftEvent (.pair · r) (liftEvent (.pair l ·) .value (tick r)) (tick l)
  | .app f a => liftEvent (.app · a) (liftEvent (.app f ·) (invoke f a) (tick a)) (tick f)
  | .force f => liftEvent .force (openStage f) (tick f)
  | .bind r b => liftEvent (.bind · b) (.step (enter b r)) (tick r)

theorem reference (r : Host.Reference h) :
    supplied (lower h) = true ∧ tick (lower h) = .value := by
  induction r with
  | item => exact ⟨rfl, rfl⟩
  | specialize _ ih => simp [lower, supplied, tick, ih, liftEvent, openStage]

theorem value (r : Host.Value v) : tick (lower v) = .value := by
  induction r with
  | supplied ref => exact (reference ref).2
  | pair _ _ l r => simp [lower, tick, l, r, liftEvent]
  | _ => rfl

theorem redex (r : Host.Redex e e') : tick (lower e) = .step (lower e') := by
  cases r with
  | beta h => simp [lower, tick, value h, liftEvent, invoke, supplied, bind_value]
  | typeBeta => simp [lower, tick, liftEvent, openStage, supplied, specialize]
  | bind h => simp [lower, tick, value h, liftEvent, bind_value]

theorem move (hc : Host.Context c) (r : Host.Redex e e') :
    tick (lower (c e)) = .step (lower (c e')) := by
  induction hc with
  | hole => exact redex r
  | pairRight h _ ih | argument h _ ih => simp [lower, tick, value h, liftEvent, ih]
  | _ => simp_all [lower, tick, liftEvent]

theorem request (hc : Host.Context c) (h : Host.Reference f) (a : Host.Value x) :
    ∃ k, tick (lower (c (.app f x))) = .ask (lower f) (lower x) k ∧
      ∀ r, k (lower r) = lower (c r) := by
  induction hc with
  | hole =>
    refine ⟨id, ?_, fun _ => rfl⟩
    simp [lower, tick, (reference h).2, value a, liftEvent, invoke, (reference h).1]
  | pairRight v _ ih | argument v _ ih =>
    obtain ⟨k, step, plug⟩ := ih
    simp [lower, tick, value v, step, liftEvent, plug]
  | pairLeft _ ih | callee _ ih | specialize _ ih | rhs _ ih =>
    obtain ⟨k, step, plug⟩ := ih
    simp [lower, tick, step, liftEvent, plug]

/-- Run up to the next return, request or fault. -/
inductive Stop where
  | done (v : Code)
  | ask (host argument : Code) (resume : Code → Code)
  | fault

inductive Runs : Code → Stop → Prop where
  | done : tick v = .value → Runs v (.done v)
  | ask : tick v = .ask h a k → Runs v (.ask h a k)
  | fault : tick v = .fault → Runs v .fault
  | step : tick v = .step w → Runs w z → Runs v z

theorem unique (r : Runs v z) (s : Runs v other) : z = other := by
  induction r generalizing other <;> cases s <;> simp_all
  solve_by_elim

theorem propagate (hc : Host.Context c) (h : CompatibleStep q r) :
    CompatibleStep (c q) (c r) := by
  induction hc with
  | hole => exact h
  | pairLeft _ ih => exact .pairLeft ih
  | pairRight _ _ ih => exact .pairRight ih
  | callee _ ih => exact .appCallee ih
  | argument _ _ ih => exact .appArgument ih
  | specialize _ ih => exact .tappCallee ih
  | rhs _ ih => exact .letRhs ih

/-- The source and machine agree on the *next* observation. The type of
    the reply comes from the application derivation at the actual hole. -/
inductive Agrees (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (t : Ty) :
    Term → Stop → Prop where
  | done : Host.Value v → HasType atoms ks ctx v t → Agrees atoms ks ctx t v (.done (lower v))
  | ask : Host.Context c → Host.Reference f → Host.Value x →
      HasType atoms ks ctx (.app f x) b →
      (∀ r, HasType atoms ks ctx r b →
        k (lower r) = lower (c r) ∧ HasType atoms ks ctx (c r) t) →
      Agrees atoms ks ctx t (c (.app f x)) (.ask (lower f) (lower x) k)
  | step : Host.Context c → Host.Redex q r → Agrees atoms ks ctx t (c r) z →
      Agrees atoms ks ctx t (c q) z

theorem advance (typed : HasType atoms ks ctx e t) :
    ∃ z, Runs (lower e) z ∧ Agrees atoms ks ctx t e z := by
  induction Normalization.strongNormalization typed with
  | intro e _ ih =>
    rcases Host.safety typed with v | ⟨c, q, hc, rfl, h⟩
    · exact ⟨_, .done (value v), .done v typed⟩
    rcases h with ⟨r, red, next⟩ | ⟨call, b, site, plug⟩
    · obtain ⟨z, run, agrees⟩ := ih _ (propagate hc red.compatible) next
      exact ⟨z, .step (move hc red) run, .step hc red agrees⟩
    · cases call with
      | invoke ref arg =>
        obtain ⟨k, eq, cont⟩ := request hc ref arg
        exact ⟨_, .ask eq, .ask hc ref arg site (fun r h => ⟨cont r, plug r h⟩)⟩

theorem observed (typed : HasType atoms ks ctx e t) (r : Runs (lower e) z) :
    Agrees atoms ks ctx t e z := by
  obtain ⟨_, s, a⟩ := advance typed
  exact unique s r ▸ a

theorem result (h : Agrees atoms ks ctx t e (.done out)) :
    ∃ v, Host.Value v ∧ HasType atoms ks ctx v t ∧ lower v = out := by
  generalize eq : Stop.done out = z at h
  induction h with
  | done v typed => cases eq; exact ⟨_, v, typed, rfl⟩
  | ask => contradiction
  | step _ _ _ ih => exact ih eq

theorem safe (typed : HasType atoms ks ctx e t) : ¬ Runs (lower e) .fault := by
  intro r
  have h := observed typed r
  clear typed r
  generalize eq : Stop.fault = z at h
  induction h with
  | done | ask => contradiction
  | step _ _ _ ih => exact ih eq

theorem resume (h : Agrees atoms ks ctx t e (.ask host arg k)) :
    ∃ f x b, lower f = host ∧ lower x = arg ∧ Host.Reference f ∧ Host.Value x ∧
      HasType atoms ks ctx (.app f x) b ∧
      ∀ r, HasType atoms ks ctx r b →
        ∃ next, lower next = k (lower r) ∧ HasType atoms ks ctx next t ∧
          ∃ z, Runs (k (lower r)) z ∧ Agrees atoms ks ctx t next z := by
  generalize eq : Stop.ask host arg k = z at h
  induction h with
  | done => contradiction
  | ask hc ref v site plug =>
    cases eq
    refine ⟨_, _, _, rfl, rfl, ref, v, site, ?_⟩
    intro r typed
    obtain ⟨same, next⟩ := plug r typed
    exact ⟨_, same.symm, next, same.symm ▸ advance next⟩
  | step _ _ _ ih => exact ih eq

/-- A declaration and code are checked separately against a single
    resolved definition. -/
def verify (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (body : Term)
    (decl : Ty) (code : Code) : Bool :=
  decide (infer atoms ks ctx body = some decl) && decide (lower body = code)

def Implements (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (t : Ty) (code : Code) :=
  ∃ e, HasType atoms ks ctx e t ∧ lower e = code

theorem checked (ok : verify atoms ks ctx body decl code = true) :
    Implements atoms ks ctx decl code := by
  simp [verify] at ok
  exact ⟨body, infer_sound body ok.1, ok.2⟩

theorem instantiate (impl : Implements atoms ks ctx (.all k b) f) (a : HasKind atoms ks arg k) :
    Implements atoms ks ctx (substAt 0 arg b) (.force f) := by
  obtain ⟨_, ht, rfl⟩ := impl
  exact ⟨_, .tapp ht a (subst_sound _ _ _), rfl⟩

theorem apply (impl : Implements atoms ks ctx (.binary .arrow a b) f)
    (input : Implements atoms ks ctx a x) : Implements atoms ks ctx b (.app f x) := by
  obtain ⟨_, hf, rfl⟩ := impl
  obtain ⟨_, hx, rfl⟩ := input
  exact ⟨_, .app hf hx, rfl⟩

/-- Any number of host returns. A request delivers a callable at its
    actual arrow type and an argument at its domain. Its continuation
    accepts any implementation of the declared response type. -/
inductive Protocol (atoms : AtomKinds) (ks : List Kind) (ctx : List Ty) (t : Ty) :
    Nat → Code → Prop where
  | zero : Protocol atoms ks ctx t 0 e
  | done : Runs e (.done out) → Implements atoms ks ctx t out → Protocol atoms ks ctx t (n+1) e
  | ask : Runs e (.ask f x k) → Implements atoms ks ctx (.binary .arrow a b) f →
      Implements atoms ks ctx a x →
      (∀ v, Implements atoms ks ctx b v → Protocol atoms ks ctx t n (k v)) →
      Protocol atoms ks ctx t (n+1) e

theorem protocol (h : Implements atoms ks ctx t e) (n : Nat) : Protocol atoms ks ctx t n e := by
  induction n generalizing e with
  | zero => exact .zero
  | succ n ih =>
    obtain ⟨body, ht, rfl⟩ := h
    obtain ⟨z, run, same⟩ := advance ht
    cases z with
    | fault => exact (safe ht run).elim
    | done out =>
      obtain ⟨_, _, typed, rfl⟩ := result same
      exact .done run ⟨_, typed, rfl⟩
    | ask f x k =>
      obtain ⟨_, _, b, rfl, rfl, _, _, site, next⟩ := resume same
      cases site with
      | app fn arg =>
        refine .ask run ⟨_, fn, rfl⟩ ⟨_, arg, rfl⟩ ?_
        rintro _ ⟨r, reply, rfl⟩
        obtain ⟨_, eq, typed, _⟩ := next r reply
        exact ih ⟨_, typed, eq⟩

namespace Staging

/-- The body is a value abstraction after all leading type stages.
    For these projections none of the type stages itself calls the host. -/
def closeOver : Nat → Code → Code
  | 0, body => .lam body
  | n+1, body => .delay (closeOver n body)

def advanceBy : Nat → Code → Code
  | 0, f => f
  | n+1, f => .force (advanceBy n f)

def call (suppliedCount expected : Nat) (body x : Code) :=
  Code.app (advanceBy suppliedCount (closeOver expected body)) x

theorem consume (m n : Nat) (body : Code) :
    tick (advanceBy (m+1) (closeOver (n+1) body)) =
      .step (advanceBy m (closeOver n body)) := by
  induction m with
  | zero => rfl
  | succ m ih =>
    rw [advanceBy, tick, ih]
    rfl

theorem next (m n : Nat) (body x : Code) :
    tick (call (m+1) (n+1) body x) = .step (call m n body x) := by
  rw [call, tick, consume]
  rfl

/-- With paired stages, the argument runs after all the type applications.
    The first return, request or fault is unchanged. -/
theorem paired (n : Nat) : Runs (call n n body x) out ↔ Runs (.app (.lam body) x) out := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [← ih]
    constructor
    · intro run
      cases run <;> simp_all only [next, reduceCtorEq, Event.step.injEq]
    · exact fun r => .step (next n n body x) r

private theorem excess (m : Nat) (body : Code) :
    tick (advanceBy (m+1) (closeOver 0 body)) = .fault := by
  induction m with
  | zero => rfl
  | succ m ih => rw [advanceBy, tick, ih]; rfl

/-- A missing stage attempts a value call on a suspended computation.
    An extra one tries to force a value abstraction. -/
theorem mismatch {m n : Nat} (value : tick x = .value) (wrong : m ≠ n) :
    Runs (call m n body x) .fault := by
  induction m generalizing n with
  | zero =>
    cases n with
    | zero => contradiction
    | succ n =>
      apply Runs.fault
      simp only [call, advanceBy, closeOver, tick, value, liftEvent, invoke, supplied]
      rfl
  | succ m ih =>
    cases n with
    | zero => exact .fault (by rw [call, tick, excess]; rfl)
    | succ n => exact .step (next m n body x) (ih (by omega))

end Staging

namespace Witness

def hosts : List Ty := [.binary .arrow .unit .unit, .binary .arrow .unit .unit]

def staged : Term :=
  .tlam .star (.tlam .star (.letE (.app (.var 0) .unit) (.lam .unit .unit)))

def ordered : Term :=
  .app (.tapp (.tapp staged .unit) .unit) (.letE (.app (.var 1) .unit) .unit)

def entry : Code :=
  .app (.force (.force (.delay (.delay
    (.bind (.app (.var 0) .unit) (.lam .unit)))))) (.bind (.app (.var 1) .unit) .unit)

theorem linked : verify (fun _ => none) [] hosts ordered .unit entry = true := by decide

def trace : Nat → Code → Option (List Nat)
  | 0, _ => none
  | n+1, c =>
    match tick c with
    | .value => if c = .unit then some [] else none
    | .step c' => trace n c'
    | .ask (.var i) .unit k => (trace n (k .unit)).map (i :: ·)
    | _ => none

theorem order : trace 8 entry = some [0, 1] := by decide

theorem typed (n : Nat) : Protocol (fun _ => none) [] hosts .unit n entry :=
  protocol (checked linked) n

end Witness
end Kio.Backend.Machine

import KioSurface.BackendMachine

namespace Kio.Backend.Closures
open Machine

private theorem rename_twice (b : Code) (f g : Nat → Nat) :
    rename g (rename f b) = rename (fun i => g (f i)) b := by
  have under2 (f g : Nat → Nat) :
      (fun i => under g (under f i)) = under (fun i => g (f i)) := by
    funext i
    cases i <;> rfl
  induction b generalizing f g <;> simp only [rename, *]

private theorem commute (b : Code) (h : ∀ i, t (f i) = rename g (s i)) :
    subst t (rename f b) = rename g (subst s b) := by
  have lifted (t s : Nat → Code) (f g : Nat → Nat) (h : ∀ i, t (f i) = rename g (s i)) :
      ∀ i, push t (under f i) = rename (under g) (push s i) := by
    intro i
    cases i with
    | zero => rfl
    | succ i => simp only [under, push, h, rename_twice]
  induction b generalizing f g s t <;>
    simp only [rename, subst, h] <;> congr 1 <;>
    first | solve_by_elim | apply_assumption; exact lifted _ _ _ _ h

private theorem compose (b : Code) (h : ∀ i, subst t (s i) = v i) :
    subst t (subst s b) = subst v b := by
  have lifted (t s v : Nat → Code) (h : ∀ i, subst t (s i) = v i) :
      ∀ i, subst (push t) (push s i) = push v i := by
    intro i
    cases i with
    | zero => rfl
    | succ i =>
      rw [push, push, ← h]
      exact commute _ (fun _ => rfl)
  induction b generalizing t s v <;>
    simp only [subst] <;> first | exact h _ | rfl | congr 1 <;> solve_by_elim

private theorem undo (b : Code) (h : ∀ i, s (f i) = Code.var i) :
    subst s (rename f b) = b := by
  have lifted (s : Nat → Code) (f : Nat → Nat) (h : ∀ i, s (f i) = Code.var i) :
      ∀ i, push s (under f i) = Code.var i := by
    intro i
    cases i with
    | zero => rfl
    | succ i => simp only [under, push, h, rename]
  induction b generalizing s f <;>
    simp only [rename, subst] <;> first | exact h _ | rfl | congr 1 <;> solve_by_elim

def extend (x : α) (env : Nat → α) : Nat → α
  | 0 => x
  | i+1 => env i

theorem enter_saved (b x : Code) (env : Nat → Code) :
    enter (subst (push env) b) x = subst (extend x env) b := by
  apply compose
  intro i
  cases i with
  | zero => rfl
  | succ => exact undo _ (fun _ => rfl)

/-- Each instance supplies its own host values. A closure may carry
    values from other instances, including earlier closures. Type stages
    capture an environment but do not introduce another value slot. -/
inductive Value where
  | host (slot advances : Nat)
  | unit
  | pair (x y : Value)
  | closure (body : Code) (saved : Nat → Value)
  | poly (body : Code) (saved : Nat → Value)

inductive Work where
  | loaded (v : Value)
  | pair (l r : Work)
  | call (f x : Work)
  | advance (f : Work)
  | bind (r : Work) (b : Code) (saved : Nat → Value)

def prepare (env : Nat → Value) : Code → Work
  | .var i => .loaded (env i)
  | .unit => .loaded .unit
  | .pair l r => .pair (prepare env l) (prepare env r)
  | .lam b => .loaded (.closure b env)
  | .delay b => .loaded (.poly b env)
  | .app f x => .call (prepare env f) (prepare env x)
  | .force f => .advance (prepare env f)
  | .bind r b => .bind (prepare env r) b env

def ref (i : Nat) : Nat → Code
  | 0 => .var i
  | n+1 => .force (ref i n)

def quoteV : Value → Code
  | .host i n => ref i n
  | .unit => .unit
  | .pair l r => .pair (quoteV l) (quoteV r)
  | .closure b saved => .lam (subst (push (fun i => quoteV (saved i))) b)
  | .poly b saved => .delay (subst (fun i => quoteV (saved i)) b)

def readback : Work → Code
  | .loaded v => quoteV v
  | .pair l r => .pair (readback l) (readback r)
  | .call f x => .app (readback f) (readback x)
  | .advance f => .force (readback f)
  | .bind r b saved => .bind (readback r) (subst (push (fun i => quoteV (saved i))) b)

theorem lexical (env : Nat → Value) (body : Code) :
    readback (prepare env body) = subst (fun i => quoteV (env i)) body := by
  induction body <;> simp only [prepare, readback, quoteV, subst, *]

theorem bind_saved (env : Nat → Value) (body : Code) (x : Value) :
    readback (prepare (extend x env) body) =
      enter (subst (push (fun i => quoteV (env i))) body) (quoteV x) := by
  rw [lexical, enter_saved]
  congr 1
  funext i
  cases i <;> rfl

theorem ready_ref (i n : Nat) :
    supplied (ref i n) = true ∧ tick (ref i n) = .value := by
  induction n with
  | zero => exact ⟨rfl, rfl⟩
  | succ n ih => simp [ref, supplied, tick, ih, liftEvent, openStage]

theorem ready (v : Value) : tick (quoteV v) = .value := by
  induction v with
  | host i n => exact (ready_ref i n).2
  | pair _ _ l r => simp only [quoteV, tick, l, r, liftEvent]
  | _ => rfl

inductive Action where
  | returned (v : Value)
  | next (w : Work)
  | request (slot advances : Nat) (x : Value) (restart : Value → Work)
  | fault

def waitFor (frame : Work → Work) (k : Value → Action) : Action → Action
  | .returned v => k v
  | .next w => .next (frame w)
  | .request i n x restart => .request i n x (fun v => frame (restart v))
  | .fault => .fault

def call : Value → Value → Action
  | .host i n, v => .request i n v Work.loaded
  | .closure b saved, v => .next (prepare (extend v saved) b)
  | _, _ => .fault

def advanceStage : Value → Action
  | .host i n => .returned (.host i (n+1))
  | .poly b saved => .next (prepare saved b)
  | _ => .fault

def inspect : Work → Action
  | .loaded v => .returned v
  | .pair l r => waitFor (.pair · r) (fun x =>
      waitFor (.pair (.loaded x) ·) (fun y => .returned (.pair x y)) (inspect r)) (inspect l)
  | .call f a => waitFor (.call · a) (fun x =>
      waitFor (.call (.loaded x) ·) (call x) (inspect a)) (inspect f)
  | .advance f => waitFor .advance advanceStage (inspect f)
  | .bind r b env => waitFor (.bind · b env)
      (fun x => .next (prepare (extend x env) b)) (inspect r)

inductive Same (whole : Code) : Action → Event → Prop where
  | returned : quoteV v = whole → Same whole (.returned v) .value
  | next : Same whole (.next w) (.step (readback w))
  | request : (∀ v, readback (restart v) = k (quoteV v)) →
      Same whole (.request i n x restart) (.ask (ref i n) (quoteV x) k)
  | fault : Same whole .fault .fault

theorem frame (h : Same localCode localAction localEvent)
    (maps : ∀ w, readback (outer w) = plug (readback w))
    (value : ∀ v, quoteV v = localCode → Same whole (cont v) rest) :
    Same whole (waitFor outer cont localAction) (liftEvent plug rest localEvent) := by
  cases h with
  | returned ok => exact value _ ok
  | next => simp only [waitFor, liftEvent, ← maps]; exact .next
  | request ok => exact .request fun v => by rw [maps, ok]
  | fault => exact .fault

theorem invoke_saved (v x : Value) :
    Same whole (call v x) (invoke (quoteV v) (quoteV x)) := by
  cases v with
  | host i n =>
    simp only [quoteV, invoke, (ready_ref i n).1, ite_true, call]
    exact .request fun _ => rfl
  | closure b env =>
    simp only [quoteV, invoke, supplied, Bool.false_eq_true, ite_false, call, ← bind_saved]
    exact .next
  | _ => exact .fault

theorem advance_saved (v : Value) :
    Same (.force (quoteV v)) (advanceStage v) (openStage (quoteV v)) := by
  cases v with
  | host i n =>
    simp only [quoteV, openStage, (ready_ref i n).1, ite_true, advanceStage]
    exact .returned rfl
  | poly b env =>
    simp only [quoteV, openStage, supplied, Bool.false_eq_true, ite_false, advanceStage, ← lexical]
    exact .next
  | _ => exact .fault

theorem step (w : Work) : Same (readback w) (inspect w) (tick (readback w)) := by
  induction w with
  | loaded v => rw [readback, ready]; exact .returned rfl
  | pair l r left right =>
    rw [inspect, readback, tick]
    apply frame left (fun _ => rfl)
    intro x hx
    apply frame right (fun u => by simp only [readback, hx])
    intro y hy
    exact .returned (by rw [quoteV, hx, hy])
  | call f a fn arg =>
    rw [inspect, readback, tick]
    apply frame fn (fun _ => rfl)
    intro x hx
    apply frame arg (fun u => by simp only [readback, hx])
    intro y hy
    rw [← hx, ← hy]
    exact invoke_saved _ _
  | advance _ fn =>
    rw [inspect, readback, tick]
    apply frame fn (fun _ => rfl)
    intro x hx
    rw [← hx]
    exact advance_saved _
  | bind r b env rhs =>
    rw [inspect, readback, tick]
    apply frame rhs (fun _ => rfl)
    intro x hx
    rw [← hx, ← bind_saved]
    exact .next

/-- Stop as soon as the host can observe anything. -/
inductive Deliver : Work → Action → Prop where
  | done : inspect w = .returned v → Deliver w (.returned v)
  | ask : inspect w = .request i n x k → Deliver w (.request i n x k)
  | fault : inspect w = .fault → Deliver w .fault
  | next : inspect w = .next u → Deliver u z → Deliver w z

theorem unique (h : Deliver w z) (other : Deliver w a) : z = a := by
  induction h generalizing a <;> cases other <;> simp_all
  solve_by_elim

inductive Reflects : Action → Stop → Prop where
  | done : Reflects (.returned v) (.done (quoteV v))
  | ask : (∀ v, readback (back v) = k (quoteV v)) →
      Reflects (.request i n x back) (.ask (ref i n) (quoteV x) k)
  | fault : Reflects .fault .fault

theorem simulate (run : Runs (readback w) z) : ∃ a, Deliver w a ∧ Reflects a z := by
  generalize eq : readback w = c at run
  induction run generalizing w with
  | done h =>
    have s := step w
    rw [eq, h] at s
    generalize e : inspect w = a at s
    cases s with
    | returned r => rw [← r]; exact ⟨_, .done e, .done⟩
  | ask h =>
    have s := step w
    rw [eq, h] at s
    generalize e : inspect w = a at s
    cases s with
    | request r => exact ⟨_, .ask e, .ask r⟩
  | fault h =>
    have s := step w
    rw [eq, h] at s
    generalize e : inspect w = a at s
    cases s
    exact ⟨_, .fault e, .fault⟩
  | step h _ ih =>
    have s := step w
    rw [eq, h] at s
    generalize e : inspect w = a at s
    cases s
    obtain ⟨_, next, ok⟩ := ih rfl
    exact ⟨_, .next e next, ok⟩

inductive Trace (atoms : Prime.AtomKinds) (ks : List Prime.Kind) (ctx : List Prime.Ty)
    (t : Prime.Ty) : Nat → Work → Prop where
  | zero : Trace atoms ks ctx t 0 w
  | done : Deliver w (.returned v) → Implements atoms ks ctx t (quoteV v) →
      Trace atoms ks ctx t (n+1) w
  | ask : Deliver w (.request i d x k) → Implements atoms ks ctx (.binary .arrow a b) (ref i d) →
      Implements atoms ks ctx a (quoteV x) →
      (∀ v, Implements atoms ks ctx b (quoteV v) → Trace atoms ks ctx t n (k v)) →
      Trace atoms ks ctx t (n+1) w

theorem follows (p : Protocol atoms ks ctx t n (readback w)) : Trace atoms ks ctx t n w := by
  generalize eq : readback w = c at p
  induction p generalizing w with
  | zero => exact .zero
  | done run v =>
    obtain ⟨_, h, s⟩ := simulate (eq.symm ▸ run)
    cases s
    exact .done h v
  | ask run f x _ ih =>
    obtain ⟨_, h, s⟩ := simulate (eq.symm ▸ run)
    cases s with
    | ask plug =>
      exact .ask h f x (fun v ok => ih _ ok (plug v))

theorem checked_trace (h : Implements atoms ks ctx t (readback w)) (n : Nat) :
    Trace atoms ks ctx t n w :=
  follows (protocol h n)

open Prime

/-- A check on open code suffices. Each loaded slot is an implementation
    of the corresponding import in the combined host context. -/
theorem installed {terms : Nat → Term} {env : Nat → Value} (ok : verify a ks imports body t c = true)
    (real : ∀ i u, imports[i]? = some u → HasType a ks ctx (terms i) u)
    (loaded : ∀ i, quoteV (env i) = lower (terms i)) (n : Nat) :
    Trace a ks ctx t n (prepare env c) := by
  simp only [verify, Bool.and_eq_true, decide_eq_true_eq] at ok
  apply checked_trace
  refine ⟨_, (infer_sound _ ok.1).substituteValues terms real, ?_⟩
  rw [lexical, ← ok.2, substitution, funext loaded]

namespace Relay

/- The touched slot is the receiver's. The saved argument can be an
   earlier relay. The two bind instructions retain the pending returns. -/
def send : Code :=
  .bind (.app (.var 1) .unit) (.bind (.app (.var 1) .unit) (.app (.var 3) .unit))

def source (i : Nat) := Value.closure (.app (.var 1) .unit) (fun _ => .host i 0)

def delivery (i : Nat) := Value.closure send (fun _ => .host i 0)

def relay (i : Nat) (f : Value) :=
  Value.closure (.app (.var 1) (.var 2)) (extend (delivery i) (fun _ => f))

def through (i : Nat) (f : Value) := Work.call (.loaded (delivery i)) (.loaded f)

def use (f : Value) := Work.call (.loaded f) (.loaded .unit)

inductive Observes : Work → List Nat → Value → Prop where
  | done : inspect w = .returned v → Observes w [] v
  | ask : inspect w = .request i 0 .unit k →
      Observes (k .unit) xs v → Observes w (i :: xs) v
  | next : inspect w = .next u → Observes u xs v → Observes w xs v

theorem sequence (first : Observes w xs v)
    (rest : Observes (prepare (extend v saved) b) ys u) :
    Observes (.bind w b saved) (xs ++ ys) u := by
  induction first with
  | done h => exact .next (by rw [inspect, h]; rfl) rest
  | ask h _ ih =>
    rw [List.cons_append]
    apply Observes.ask
    · rw [inspect, h, waitFor]
    · exact ih rest
  | next h _ ih =>
    apply Observes.next
    · rw [inspect, h, waitFor]
    · exact ih rest

theorem touch (i : Nat) :
    Observes (.call (.loaded (.host i 0)) (.loaded .unit)) [i] .unit :=
  .ask (k := Work.loaded) rfl (.done rfl)

theorem captured (i : Nat) : Observes (use (source i)) [i] .unit :=
  .next rfl (touch i)

theorem forwarded (h : Observes (use f) xs .unit) (i : Nat) :
    Observes (through i f) (i :: (xs ++ [i])) .unit := by
  apply Observes.next
  · rfl
  · change Observes (.bind _ _ _) ([i] ++ (xs ++ [i])) _
    apply sequence (touch i)
    apply sequence h
    exact touch i

theorem saved (h : Observes (use f) xs .unit) (i : Nat) :
    Observes (use (relay i f)) (i :: (xs ++ [i])) .unit :=
  .next rfl (forwarded h i)

def capture (i : Nat) : List Nat → Value
  | [] => source i
  | j :: js => relay j (capture i js)

theorem chain (i : Nat) (js : List Nat) :
    Observes (use (capture i js)) (js ++ i :: js.reverse) .unit := by
  induction js with
  | nil => exact captured i
  | cons j js ih => simpa [capture, List.reverse_cons] using saved ih j


theorem client (outer origin : Nat) (saved : List Nat) :
    Observes (through outer (capture origin saved))
      ((outer :: saved) ++ origin :: (outer :: saved).reverse) .unit := by
  simpa [List.reverse_cons] using forwarded (chain origin saved) outer

-- Host A captured the callback. B retained it. A and C each relayed
-- that result before the final call through B.
theorem nested : Observes (through 1 (capture 0 [2,0,1])) [1,2,0,1,0,1,0,2,1] .unit :=
  client 1 0 [2,0,1]

end Relay
end Kio.Backend.Closures

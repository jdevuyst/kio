import KioSurface.Optimization

namespace Kio.Backend.Purity

/- The weak query asks whether obtaining a value can call a host.
   The strong query also rules out invoking a host through the result
   when all supplied arguments satisfy that stronger condition. -/
inductive Expr where
  | ref (i : Nat)
  | literal
  | fn (body : Expr)
  | call (callee arg : Expr)
  | bind (init body : Expr)
  | seq (init body : Expr)
  | pair (x y : Expr)
  | project (first : Bool) (target : Expr)
  | inject (left : Bool) (arg : Expr)
  | cases (target left right : Expr)
  | cond (test yes no : Expr)
  | unknown

abbrev Env (α : Type) := Nat → α

def push (v : α) (env : Env α) : Env α
  | 0 => v
  | i+1 => env i

def analyze (strong : Bool) (scope : Env Bool) : Expr → Bool
  | .ref i => !strong || scope i
  | .literal => true
  | .fn b => !strong || analyze true (push true scope) b
  | .call f x => analyze true scope f && analyze true scope x
  | .bind x b => analyze strong scope x && analyze strong (push strong scope) b
  | .seq x y | .pair x y => analyze strong scope x && analyze strong scope y
  | .project _ x | .inject _ x => analyze strong scope x
  | .cases x l r => analyze strong scope x && analyze strong (push strong scope) l &&
      analyze strong (push strong scope) r
  | .cond x l r => analyze strong scope x && analyze strong scope l && analyze strong scope r
  | .unknown => false

/- Free executable references of a checked closure. A missing index
   records an unsupported operation, which no declaration can justify. -/
private def outer : Option Nat → Option (Option Nat)
  | none => some none
  | some 0 => none
  | some (i+1) => some (some i)

def refs : Expr → List (Option Nat)
  | .ref i => [some i]
  | .literal => []
  | .fn b => (refs b).filterMap outer
  | .bind x b => refs x ++ (refs b).filterMap outer
  | .seq x y | .pair x y | .call x y => refs x ++ refs y
  | .project _ x | .inject _ x => refs x
  | .cases x l r => refs x ++ (refs l).filterMap outer ++ (refs r).filterMap outer
  | .cond x l r => refs x ++ refs l ++ refs r
  | .unknown => [none]

def admitted (scope : Env Bool) (xs : List (Option Nat)) :=
  xs.all fun i => i.any scope

private theorem under (scope : Env Bool) (xs : List (Option Nat)) :
    admitted scope (xs.filterMap outer) = admitted (push true scope) xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    unfold admitted at *
    cases x with
    | none => simp [outer]
    | some i => cases i <;> simp only [List.filterMap_cons, outer, List.all_cons, ih] <;> rfl

theorem free (scope : Env Bool) (t : Expr) :
    analyze true scope t = admitted scope (refs t) := by
  have join (g : Env Bool) (xs ys : List (Option Nat)) :
      admitted g (xs ++ ys) = (admitted g xs && admitted g ys) := List.all_append
  induction t generalizing scope <;>
    simp only [refs, under, analyze, Bool.not_true, Bool.false_or, *] <;>
    simp [admitted]

inductive Value where
  | host
  | data
  | closure (body : Expr) (env : Env Value)
  | pair (x y : Value)
  | tagged (left : Bool) (payload : Value)

inductive Clean : Value → Prop where
  | data : Clean .data
  | closure (scope : Env Bool) (checked : analyze true (push true scope) b = true)
      (free : ∀ i, scope i = true → Clean (env i)) : Clean (.closure b env)
  | pair : Clean x → Clean y → Clean (.pair x y)
  | tagged : Clean v → Clean (.tagged s v)

/-- Stop at the first request, even if the host would never answer.
    Lack of fuel or an ill-shaped operand supplies no outcome. -/
inductive Result where
  | stop
  | request
  | done (v : Value)

def next (r : Result) (k : Value → Result) : Result :=
  match r with
  | .stop => .stop
  | .request => .request
  | .done x => k x

def selected (side : Bool) (l r : α) := if side then l else r

def run : Nat → Env Value → Expr → Result
  | 0, _, _ => .stop
  | n+1, env, t =>
    let sub := run n env
    match t with
    | .ref i => .done (env i)
    | .literal => .done .data
    | .fn b => .done (.closure b env)
    | .call f x => next (sub f) fun h => next (sub x) fun v =>
        match h with
        | .host => .request
        | .closure b captured => run n (push v captured) b
        | _ => .stop
    | .bind x b => next (sub x) fun v => run n (push v env) b
    | .seq x b => next (sub x) fun _ => sub b
    | .pair x y => next (sub x) fun a => next (sub y) fun b => .done (.pair a b)
    | .project first x => next (sub x) fun
        | .pair a b => .done (selected first a b)
        | _ => .stop
    | .inject left x => next (sub x) fun v => .done (.tagged left v)
    | .cases x l r => next (sub x) fun
        | .tagged side v => run n (push v env) (selected side l r)
        | _ => .stop
    | .cond x l r => next (sub x) fun
        | .tagged side _ => sub (selected side l r)
        | _ => .stop
    | .unknown => .request

def Good (strong : Bool) (v : Value) := strong = true → Clean v
def Fits (scope : Env Bool) (env : Env Value) := ∀ i, Good (scope i) (env i)

inductive Quiet (strong : Bool) : Result → Prop where
  | stop : Quiet strong .stop
  | done : Good strong v → Quiet strong (.done v)

theorem Fits.enter (valid : Fits scope env) (ok : Good s v) :
    Fits (push s scope) (push v env) := by
  intro i
  cases i with
  | zero => exact ok
  | succ j => exact valid j

/-- Link a declaration using its executable references. A checked
    declaration can use its parameter as a function. -/
theorem declared (valid : Fits scope env)
    (checked : admitted scope (refs (.fn b)) = true) :
    Fits (push true scope) (push (.closure b env) env) := by
  rw [← free] at checked
  exact valid.enter fun _ => .closure scope checked valid

theorem untrusted (valid : Fits scope env) (v : Value) :
    Fits (push false scope) (push v env) :=
  valid.enter fun h => nomatch h

theorem Quiet.thenDo (h : Quiet s r) (after : ∀ v, Good s v → Quiet m (k v)) :
    Quiet m (next r k) := by
  cases h with
  | stop => exact .stop
  | done g => exact after _ g

theorem Quiet.weaken (h : Quiet true r) : Quiet s r := by
  cases h with
  | stop => exact .stop
  | done g => exact .done fun _ => g rfl

private theorem choose {α : Type} {P : α → Prop} {l r : α} (side : Bool) (hl : P l) (hr : P r) : P (selected side l r) := by
  cases side
  · exact hr
  · exact hl

theorem quiet (n : Nat) (valid : Fits scope env) (ok : analyze s scope t = true) :
    Quiet s (run n env t) := by
  induction n generalizing scope env s t with
  | zero => exact .stop
  | succ n ih =>
    cases t <;> simp only [analyze, Bool.and_eq_true, run] at ok ⊢
    case ref i =>
      apply Quiet.done
      intro yes
      exact valid i (by simpa [yes] using ok)
    case literal => exact .done fun _ => .data
    case fn b =>
      apply Quiet.done
      intro yes
      exact .closure scope (by simpa [yes] using ok) valid
    case call f x =>
      apply (ih valid ok.1).thenDo
      intro fn safe
      apply (ih valid ok.2).thenDo
      intro v input
      cases safe rfl with
      | closure free checked bound =>
        have valid' : Fits free _ := bound
        exact (ih (valid'.enter input) checked).weaken
      | _ => exact .stop
    case bind x b =>
      exact (ih valid ok.1).thenDo fun _ v => ih (valid.enter v) ok.2
    case seq x b =>
      exact (ih valid ok.1).thenDo fun _ _ => ih valid ok.2
    case pair x y =>
      exact (ih valid ok.1).thenDo fun _ a =>
        (ih valid ok.2).thenDo fun _ b => .done fun h => .pair (a h) (b h)
    case project first x =>
      apply (ih valid ok).thenDo
      intro v safe
      cases v with
      | pair a b =>
        apply Quiet.done
        intro h
        cases safe h with
        | pair ha hb => exact choose first ha hb
      | _ => exact .stop
    case inject left x =>
      exact (ih valid ok).thenDo fun _ safe => .done fun h => .tagged (safe h)
    case cases x l r =>
      apply (ih valid ok.1.1).thenDo
      intro v safe
      cases v with
      | tagged side v =>
        refine ih (valid.enter ?_) (choose (P := fun b => analyze s (push s scope) b = true) side ok.1.2 ok.2)
        intro h
        cases safe h with
        | tagged payload => exact payload
      | _ => exact .stop
    case cond x l r =>
      apply (ih valid ok.1.1).thenDo
      intro v _
      cases v with
      | tagged side _ =>
        exact ih valid (choose (P := fun b => analyze s scope b = true) side ok.1.2 ok.2)
      | _ => exact .stop
    case unknown => contradiction

/- A total, well-typed producer either reaches a value locally or reaches
   its first host operation. In the latter case nothing is assumed about
   how that operation or the rest of the producer behaves. -/
variable {σ E A B R : Type}

inductive Evaluates (env : Env Value) (e : Expr) (view : Value → A) : Run σ E A → Prop where
  | localValue (found : run n env e = .done v) : Evaluates env e view (ret (view v))
  | pending (called : run n env e = .request) : Evaluates env e view action

theorem inert {action : Run σ E A} (valid : Fits scope env) (runOp : Evaluates env e view action)
    (ok : analyze false scope e = true) : ∃ x, action = ret x := by
  cases runOp with
  | localValue found => exact ⟨_, rfl⟩
  | @pending n _ called =>
    have impossible := quiet n valid ok
    rw [called] at impossible
    cases impossible

def operand {action : Run σ E A} (valid : Fits scope env) (runOp : Evaluates env e view action) :
    Optimization.Operand σ E A :=
  ⟨action, analyze false scope e, inert valid runOp⟩

def Staged (op : Optimization.Operand σ E A) (f : Factory σ E A) :=
  match f with
  | .ready x => op.pure = true ∧ op.run = ret x
  | .compute act => op.pure = false ∧ op.run = act

theorem stage (op : Optimization.Operand σ E A) : ∃ f, Staged op f := by
  cases h : op.pure with
  | true =>
    obtain ⟨x, same⟩ := op.sound h
    exact ⟨.ready x, h, same⟩
  | false => exact ⟨.compute op.run, h, rfl⟩

private theorem Staged.producer {op : Optimization.Operand σ E A} (ok : Staged op f) :
    produce f = op.run := by
  cases f <;> exact ok.2.symm

theorem ordered (input : Run σ E (Sum A B))
    {left : Optimization.Operand σ E (A → Run σ E R)}
    {right : Optimization.Operand σ E (B → Run σ E R)}
    (l : Staged left first) (r : Staged right second) :
    dispatch input first second =
      seqRun input fun x => seqRun left.run fun a => seqRun right.run fun b => Sum.elim a b x := by
  rw [either_order, strictEither, l.producer, r.producer]

end Kio.Backend.Purity

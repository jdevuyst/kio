import KioPrime.Payloads

namespace Kio.Prime.Normalization.Instantiation
open Component Linkage Candidate

variable {M P Q : Type} {ar : M → Nat}

/-- The depth counts binders belonging to the payload itself. Its
    public slots and the caller's local variables have different origins. -/
def replace (arg : Nat → P → Tree ar Q) (localIndex : Nat → Nat → Nat)
    (d : Nat) : Tree ar P → Tree ar Q
  | .param i => arg d i
  | .bound i => .bound (localIndex d i)
  | .constant f => .constant f
  | .arrow a b => .arrow (replace arg localIndex d a) (replace arg localIndex d b)
  | .product a b => .product (replace arg localIndex d a) (replace arg localIndex d b)
  | .sum a b => .sum (replace arg localIndex d a) (replace arg localIndex d b)
  | .apply a b => .apply (replace arg localIndex d a) (replace arg localIndex d b)
  | .proper a => .proper (replace arg localIndex d a)
  | .all a => .all (replace arg localIndex (d+1) a)
  | .hide n a => .hide n (replace arg localIndex (d+n) a)
  | .member m as => .member m fun i => replace arg localIndex d (as i)

def withinScope (allowed : Nat → Nat → Prop) (d : Nat) : Tree ar P → Prop
  | .param _ | .constant _ => True
  | .bound j => allowed d j
  | .arrow a b | .product a b | .sum a b | .apply a b => withinScope allowed d a ∧ withinScope allowed d b
  | .proper a => withinScope allowed d a
  | .all a => withinScope allowed (d+1) a
  | .hide n a => withinScope allowed (d+n) a
  | .member _ as => ∀ i, withinScope allowed d (as i)

private theorem across (x : Index ar → Candidate) (p : P → Family) (q : Q → Family)
    (ρ τ : Env) (arg : Nat → P → Tree ar Q) (localIndex : Nat → Nat → Nat)
    (allowed : Nat → Nat → Prop)
    (slot : ∀ xs i, evaluate x q (stack τ xs) (arg xs.length i) = p i)
    (localVar : ∀ xs i, allowed xs.length i → stack τ xs (localIndex xs.length i) = stack ρ xs i)
    (t : Tree ar P) (xs : List Family) (ok : withinScope allowed xs.length t) :
    evaluate x q (stack τ xs) (replace arg localIndex xs.length t) =
      evaluate x p (stack ρ xs) t := by
  induction t generalizing xs with
  | param i => exact slot xs i
  | bound i => exact localVar xs i ok
  | constant => rfl
  | arrow _ _ l r | product _ _ l r | sum _ _ l r | apply _ _ l r =>
    simp only [withinScope] at ok
    simp only [evaluate, replace, l xs ok.1, r xs ok.2]
  | proper _ ih => simp only [evaluate, replace, ih xs ok]
  | member m args ih =>
    simp only [withinScope] at ok
    simp only [evaluate, replace, fun i => ih i xs (ok i)]
  | all b ih =>
    simp only [evaluate, replace]
    funext _
    apply congrArg forallC
    funext v
    have h := ih (xs ++ [v]) (by simpa [withinScope] using ok)
    simpa [stack] using congrFun h []
  | hide n b ih =>
    simp only [evaluate, replace, hidden]
    funext _
    apply congrArg forallC
    funext r
    congr 1
    apply same_handler
    intro vs size
    have h := ih (xs ++ vs) (by simpa [size, withinScope] using ok)
    simpa [stack, size] using congrFun h []

private theorem past (ρ : Env) (xs : List Family) (i : Nat) :
    stack ρ xs (i + xs.length) = ρ i := by
  induction xs using fromRight with
  | nil => rfl
  | snoc xs y ih => simpa [stack, Expr.cons, Nat.add_assoc] using ih

def lift (n : Nat) (t : Tree ar P) :=
  replace (fun _ => Tree.param) (fun d i => if i < d then i else i+n) 0 t

theorem lifted (x : Index ar → Candidate) (p : P → Family)
    (ρ : Env) (ys : List Family) (t : Tree ar P) :
    evaluate x p (stack ρ ys) (lift ys.length t) = evaluate x p ρ t := by
  apply across x p p ρ (stack ρ ys) _ _ (fun _ _ => True) (fun _ _ => rfl) _ t []
  · suffices ∀ d, withinScope (fun _ _ => True) d t from this _
    induction t <;> simp_all [withinScope]
  · intro xs i _
    split
    · exact recent _ _ _ (by assumption)
    · rename_i h
      obtain ⟨j, rfl⟩ : ∃ j, i = j + xs.length := ⟨i - xs.length, by omega⟩
      rw [Nat.add_right_comm, past, past, past]

def supply (args : P → Tree ar Q) (body : Tree ar P) :=
  replace (fun d i => lift d (args i)) (fun _ i => i) 0 body

theorem applied (x : Index ar → Candidate) (p : Q → Family) (ρ : Env)
    (args : P → Tree ar Q) (body : Tree ar P) (closed : withinScope (fun d i => i < d) 0 body) :
    evaluate x p ρ (supply args body) =
      evaluate x (fun i => evaluate x p ρ (args i)) (fun _ => trivial) body :=
  across x _ p (fun _ => trivial) ρ _ _ (fun d i => i < d)
    (fun xs i => lifted _ _ _ xs (args i)) (fun xs _ h => recent _ _ xs h) body [] closed

variable {b : Body ar} {x : Index ar → Candidate}

/-- Resolve a nominal use without assuming that instantiation commutes
    with interpretation. The slots may contain partially applied heads. -/
theorem instance_eq (eq : Equation b x) (p : Q → Family) (ρ : Env)
    (m : M) (args : Params ar m → Tree ar Q)
    (closed : withinScope (fun d i => i < d) 0 (b m)) :
    evaluate x p ρ (.member m args) [] = evaluate x p ρ (supply args (b m)) [] := by
  rw [applied x p ρ args _ closed, eq]
  rfl

theorem project (eq : Equation b x) (p : Q → Family) (ρ : Env)
    (m : M) (args : Params ar m → Tree ar Q)
    (closed : withinScope (fun d i => i < d) 0 (b m))
    (h : Checked Γ e (evaluate x p ρ (.member m args) [])) :
    Checked Γ (.app Primitive.unit e) (evaluate x p ρ (supply args (b m)) []) :=
  .get (instance_eq eq p ρ m args closed) h

theorem pack (eq : Equation b x) (p : Q → Family) (ρ : Env)
    (m : M) (args : Params ar m → Tree ar Q) (ws : List Family)
    {t : Tree ar (Params ar m)} (body : b m = .hide ws.length t) (closed : withinScope (fun d i => i < d) 0 (b m))
    (h : Checked Γ e (evaluate x p (stack ρ ws)
      (replace (fun d i => lift d (args i)) (fun _ i => i) ws.length t) [])) :
    Checked Γ (wrap ws.length e) (evaluate x p ρ (.member m args) []) := by
  rw [instance_eq eq p ρ m args closed, body, supply, replace, Nat.zero_add]
  exact .hide (p := fun vs => evaluate x p (stack ρ vs)
    (replace (fun d i => lift d (args i)) (fun _ i => i) ws.length t) []) ws rfl h

/-- A caller can supply an explicit type with free indices and partially
    applied atoms. Keep the indices visible until the payload is opened. -/
def argument (a : Env) : Ty → Tree ar P
  | .unit => .constant trivial
  | .bottom => .constant (fun _ => meet id)
  | .atom i => .constant (a i)
  | .bound i => .bound i
  | .binary .apply f t => .apply (argument a f) (argument a t)
  | .binary .arrow s t => .arrow (argument a s) (argument a t)
  | .binary .product s t => .product (argument a s) (argument a t)
  | .binary .sum s t => .sum (argument a s) (argument a t)
  | .all _ t => .all (argument a t)

theorem meaning (x : Index ar → Candidate) (p : P → Family) (a ρ : Env) (t : Ty) :
    evaluate x p ρ (argument a t) = interpret a ρ t := by
  induction t generalizing ρ with
  | unit | bottom | atom | bound => rfl
  | binary op _ _ l r => cases op <;> simp only [argument, evaluate, interpret, l, r]
  | all _ _ ih => simp only [argument, evaluate, interpret, ih]

theorem explicitArgs (eq : Equation b x) (p : P → Family) (a ρ : Env)
    (m : M) (args : Params ar m → Ty)
    (closed : withinScope (fun d i => i < d) 0 (b m)) :
    x ⟨m, fun i => interpret a ρ (args i)⟩ =
      evaluate x p ρ (supply (fun i => argument a (args i)) (b m)) [] := by
  rw [applied x p ρ _ _ closed, eq]
  simp only [meaning]

private theorem fieldScope (a : Env) (f : Payloads.Field ar pick P n r) :
    withinScope (fun d i => i < d) n (Payloads.equation a f) := by
  induction f with
  | unit | bottom | param | external => exact True.intro
  | bound j => exact j.isLt
  | arrow _ _ l r | sum _ _ l r | product _ _ l r | apply _ _ l r => exact ⟨l, r⟩
  | all _ _ ih => exact ih
  | member _ _ _ _ ih => exact ih

theorem closedRow (a : Env) (rows : Payloads.Table ar pick) (m : M) :
    withinScope (fun d i => i < d) 0 (Payloads.bodies rows a m) := by
  have h := fieldScope a (rows m).field
  unfold Payloads.bodies
  dsimp only
  split
  · rename_i e
    have len : (rows m).witnesses.length = 0 := by simp [List.isEmpty_iff.mp e]
    rw (occs := .pos [1]) [← len]
    exact h
  · simpa only [withinScope, Nat.zero_add] using h

/-- For the proper slots of an explicit row, substituting the written
    arguments gives the type of the value produced by its accessor. -/
theorem rowView (a ρ : Env) (rows : Payloads.Table ar pick)
    (eq : Equation (Payloads.bodies rows a) x) (m : M) (args : Params ar m → Ty) :
    let env := atoms pick a x
    interpret env ρ (view (Payloads.payload (rows m) args)) [] =
      evaluate x (fun _ : Empty => trivial) ρ
        (supply (fun i => .proper (argument env (args i))) (Payloads.bodies rows a m)) [] := by
  dsimp only
  rw [← layout eq (Payloads.describes rows m args a) ρ,
      applied x _ ρ _ _ (closedRow a rows m), eq, Payloads.instanceType, Component.applied,
      List.append_nil]
  simp only [interpret, atoms, (rows m).found, evaluate, meaning]
  congr 2
  funext i tail
  simpa only [List.getElem_ofFn, Fin.eta] using
    arguments_exact (List.ofFn args) List.length_ofFn i (atoms pick a x) ρ tail

end Kio.Prime.Normalization.Instantiation

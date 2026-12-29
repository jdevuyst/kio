namespace Kio.Surface.Reuse

/-- A type has both a semantic identity and a presentation. Reflected
    values carry a third observation, the identities of their bindings. -/
structure Presented where
  ty : Nat
  spelling : Nat

structure Reflected extends Presented where
  bindings : Nat

inductive Arg where
  | proof
  | natural
  | type (view : Reflected)
  | slot (index : Nat) (view : Reflected)
  | bound (name : Nat) (view : Reflected)
  | capture (view : Reflected) (term : Nat)

inductive Field where
  | proof
  | natural
  | type (ty : Presented)
  | slot (index : Nat) (ty : Presented)
  | bound (name : Nat) (ty : Presented)
  | capture (ty : Presented)

inductive Guard where
  | type (refs : Nat)
  | capture (refs term : Nat)

def field : Arg → Field
  | .proof => .proof
  | .natural => .natural
  | .type t => .type t.toPresented
  | .slot i t => .slot i t.toPresented
  | .bound n t => .bound n t.toPresented
  | .capture t _ => .capture t.toPresented

def guard : Arg → Option Guard
  | .proof | .natural => none
  | .type t | .slot _ t | .bound _ t => some (.type t.bindings)
  | .capture t n => some (.capture t.bindings n)

/-- A match on fields includes equality of the semantic bucket and the
    presentation check. A second, shorter vector records exact snapshots. -/
private theorem split (x y : Arg) (xs ys : List Arg) (head : field x = field y)
    (refs : (x :: xs).filterMap guard = (y :: ys).filterMap guard) :
    x = y ∧ xs.filterMap guard = ys.filterMap guard := by
  cases x <;> cases y <;> simp [field] at head
  all_goals
    simp [List.filterMap_cons, guard] at refs
    simp only [Arg.type.injEq, Arg.slot.injEq, Arg.bound.injEq, Arg.capture.injEq] <;> try grind [Reflected]

theorem guarded (xs ys : List Arg) (fields : xs.map field = ys.map field)
    (refs : xs.filterMap guard = ys.filterMap guard) : xs = ys := by
  induction xs generalizing ys with
  | nil => simpa using fields.symm
  | cons x xs ih =>
    cases ys with
    | nil => simp at fields
    | cons y ys =>
      simp only [List.map_cons, List.cons.injEq] at fields
      rcases fields with ⟨head, tail⟩
      obtain ⟨rfl, rest⟩ := split x y xs ys head refs
      rw [ih ys tail rest]

/-- The effects of preparing a leaf depend on the caller replaying it.
    The resolved identities used here precede printing and requalification. -/
inductive Source where
  | slot (index : Nat)
  | localName (name : Nat)
  | raw (term : Nat)
  | ty (view : Nat)
  | signature (view : Nat)

structure Caller where
  argument : Nat → Nat
  qualify : Nat → Nat
  renderType : Nat → Nat
  renderSig : Nat → Nat
  span : Nat

inductive Result where
  | argument (value : Nat)
  | localName (name : Nat)
  | raw (term span : Nat)
  | ty (view : Nat)
  | signature (view : Nat)
  | node (tag : Nat) (children : List Result)

def read (c : Caller) : Source → Result
  | .slot i => .argument (c.argument i)
  | .localName n => .localName n
  | .raw t => .raw (c.qualify t) c.span
  | .ty t => .ty (c.renderType t)
  | .signature t => .signature (c.renderSig t)

/-- Ordered children include type and signature preparations. A call has
    a callee, zero or more type arguments, and one final value packet. -/
inductive Recipe where
  | leaf (source : Source)
  | node (tag : Nat) (children : List Recipe)

mutual
  def fresh (c : Caller) : Recipe → Result
    | .leaf x => read c x
    | .node tag xs => .node tag (freshList c xs)
  def freshList (c : Caller) : List Recipe → List Result
    | [] => []
    | x :: xs => fresh c x :: freshList c xs
end

inductive Work where
  | visit (tree : Recipe)
  | finish (tag base : Nat)

abbrev Stack := List Result

/-- Pending work is ordered next first. The output stack appends on the
    right, so the suffix beginning at base is in preparation order. -/
inductive Run (c : Caller) : List Work → Stack → Stack → Prop where
  | done : Run c [] s s
  | leaf : Run c k (s ++ [read c x]) z → Run c (.visit (.leaf x) :: k) s z
  | node : Run c (xs.map Work.visit ++ .finish tag s.length :: k) s z →
      Run c (.visit (.node tag xs) :: k) s z
  | finish : Run c k (s.take n ++ [.node tag (s.drop n)]) z →
      Run c (.finish tag n :: k) s z

mutual
  theorem prepare (c : Caller) (t : Recipe) (k : List Work) (s z : Stack)
      (next : Run c k (s ++ [fresh c t]) z) : Run c (.visit t :: k) s z := by
    cases t with
    | leaf x => exact .leaf next
    | node tag xs =>
      apply Run.node
      apply prepareList
      apply Run.finish
      simpa [fresh] using next
  theorem prepareList (c : Caller) (xs : List Recipe) (k : List Work) (s z : Stack)
      (next : Run c k (s ++ freshList c xs) z) :
      Run c (xs.map Work.visit ++ k) s z := by
    cases xs with
    | nil => simpa [freshList] using next
    | cons x xs =>
      apply prepare
      apply prepareList
      simpa [freshList] using next
end

theorem unique (p : Run c k s a) (q : Run c k s b) : a = b := by
  induction p <;> cases q <;> first | rfl | solve_by_elim

theorem replay (c : Caller) (t : Recipe) (z : Stack) :
    Run c [.visit t] [] z ↔ z = [fresh c t] := by
  have p : Run c [.visit t] [] [fresh c t] := prepare c t [] [] _ .done
  exact ⟨fun q => unique q p, fun h => h.symm ▸ p⟩

/-- The worklist sees the outermost type application first. A type
    stays pending until the function to which it applies is ready. -/
inductive Callee where
  | base (term : Recipe)
  | app (fn : Callee) (arg : Nat)

def peel : Callee → List Work → List Work
  | .base t, k => .visit t :: k
  | .app fn t, k => peel fn (.visit (.leaf (.ty t)) :: k)

def operands : Callee → List Recipe
  | .base t => [t]
  | .app fn t => operands fn ++ [.leaf (.ty t)]

theorem callee_order (f : Callee) (k : List Work) :
    peel f k = (operands f).map Work.visit ++ k := by
  induction f generalizing k <;> simp_all [peel, operands]

theorem call (c : Caller) (f : Callee) (packet : Recipe) (tag : Nat)
    (s z : Stack) (k : List Work)
    (next : Run c k (s ++ [.node tag (freshList c (operands f ++ [packet]))]) z) :
    Run c (peel f (.visit packet :: .finish tag s.length :: k)) s z := by
  rw [callee_order]
  have tail : Run c (.finish tag s.length :: k)
      (s ++ freshList c (operands f ++ [packet])) z := by
    apply Run.finish
    simpa using next
  simpa using prepareList c (operands f ++ [packet]) _ _ _ tail

/-- Shared evaluation sees a fixed declaration, import mapping and
    residual export identities. Each caller supplies its own replay state. -/
structure Request where
  declaration : Nat
  imports : List (Nat × Nat)
  exports : List (Nat × Nat)
  args : List Arg

def agrees (x y : Request) : Prop :=
  x.declaration = y.declaration ∧ x.imports = y.imports ∧ x.exports = y.exports ∧
  x.args.map field = y.args.map field ∧ x.args.filterMap guard = y.args.filterMap guard

structure Rejection where
  message : String
  target : Option (Nat × List Bool)

theorem reuse (compute : Request → Except Rejection Recipe) (a b : Request) (h : agrees a b) :
    compute a = compute b := by
  cases a
  cases b
  obtain ⟨decl, imports, exports, fields, refs⟩ := h
  have args := guarded _ _ fields refs
  simp only at decl imports exports args
  subst_vars
  rfl

theorem caller_replay (compute : Request → Except Rejection Recipe) (a b : Request)
    (h : agrees a b) (cached : compute a = .ok t) (c : Caller) (z : Stack) :
    Run c [.visit t] [] z ↔ ∃ u, compute b = .ok u ∧ z = [fresh c u] := by
  rw [replay, ← reuse compute a b h, cached]
  simp

end Kio.Surface.Reuse

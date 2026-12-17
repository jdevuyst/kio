namespace Kio.Surface.Blocks

/-- The resolved descriptor determines how a neutral block is projected.
    A variable stands for a complete pattern and its binder information. -/
inductive Item (X P : Type) where
  | expr (x : X)
  | bind (pattern : P) (x : X)
  | openHidden (pattern : P) (x : X)
  | action (pattern : P) (x : X) (annotated : Bool)

inductive Packet (X : Type) where
  | unit
  | one (x : X)
  | tuple (x y : X) (rest : List X)

def pack : List X → Packet X
  | [] => .unit
  | [x] => .one x
  | x :: y :: rest => .tuple x y rest

def unpack : Packet X → List X
  | .unit => []
  | .one x => [x]
  | .tuple x y rest => x :: y :: rest

def value : Item X P → Option X
  | .expr x => some x
  | _ => none

def product (items : List (Item X P)) := (items.mapM value).map pack

theorem lossless (xs : List X) : unpack (pack xs) = xs := by
  cases xs with
  | nil => rfl
  | cons _ rest => cases rest <;> rfl

theorem independent (items : List (Item X P)) (packet : Packet X) :
    product items = some packet ↔ items = (unpack packet).map Item.expr := by
  have back (xs : List X) : items.mapM value = some xs ↔ items = xs.map Item.expr := by
    induction items generalizing xs with
    | nil => cases xs <;> simp
    | cons item rest ih =>
      cases item <;> cases xs <;> simp [List.mapM_cons, value, Option.bind_eq_some_iff, ih]
      exact and_comm
  constructor
  · intro ok
    obtain ⟨xs, mem, rfl⟩ := Option.map_eq_some_iff.mp ok
    rw [lossless, ← back]
    exact mem
  · intro same
    simp only [product, (back _).mpr same, Option.map_some]
    cases packet <;> rfl

/-- Each instruction encloses the remainder of the block. A source let
    evaluates its initializer before the step with an inferred payload. -/
inductive Code (X P : Type) where
  | finish (x : X)
  | unit
  | discard (x : X) (body : Code X P)
  | localBind (p : P) (x : X) (body : Code X P)
  | openWith (p : P) (x : X) (body : Code X P)
  | stepUnit (x : X) (body : Code X P)
  | step (p : P) (x : X) (body : Code X P)
  | sourceLet (p : P) (x : X) (body : Code X P)

def wrap (seq : Bool) (item : Item X P) (body : Code X P) :=
  match item with
  | .expr x => if seq then Code.stepUnit x body else .discard x body
  | .bind p x => .localBind p x body
  | .openHidden p x => .openWith p x body
  | .action p x true => .step p x body
  | .action p x false => .sourceLet p x body

def permitted (seq : Bool) : Item X P → Bool
  | .action .. => seq
  | _ => true

def project (seq : Bool) (items : List (Item X P)) : Option (Code X P) :=
  match items.reverse with
  | [] => if seq then none else some .unit
  | .expr x :: earlier =>
    if earlier.all (permitted seq) then
      some (earlier.foldl (fun body item => wrap seq item body) (.finish x))
    else none
  | _ => none

theorem trailing (seq : Bool) (xs : List (Item X P)) (x : X) :
    project seq (xs ++ [.expr x]) =
      if xs.all (permitted seq) then some (xs.foldr (wrap seq) (.finish x)) else none := by
  simp [project, List.foldl_reverse]

theorem empty (seq : Bool) :
    project (X := X) (P := P) seq [] = if seq then none else some .unit := rfl

theorem bindingLast (seq : Bool) (xs : List (Item X P)) (item : Item X P)
    (binding : value item = none) : project seq (xs ++ [item]) = none := by
  cases item <;> simp_all [value, project]

theorem denyAction (xs ys : List (Item X P)) (p : P) (x result : X) (known : Bool) :
    project false ((xs ++ [.action p x known] ++ ys) ++ [.expr result]) = none := by
  rw [trailing]
  simp [permitted]

/-- Answers can carry state, a trace and failure. Both the step and an
    existential opener control whether and how often their continuation runs. -/
structure Ops (X P E V R : Type) where
  eval : E → X → (V → R) → R
  extend : E → P → V → E
  step : V → (V → R) → R
  applyHidden : V → (V → R) → R
  done : V → R
  unit : R

def execute (m : Ops X P E V R) (e : E) : Code X P → R
  | .finish x => m.eval e x m.done
  | .unit => m.unit
  | .discard x body => m.eval e x fun _ => execute m e body
  | .localBind p x body => m.eval e x fun v => execute m (m.extend e p v) body
  | .openWith p x body => m.eval e x fun f =>
      m.applyHidden f fun v => execute m (m.extend e p v) body
  | .stepUnit x body => m.eval e x fun v => m.step v fun _ => execute m e body
  | .step p x body => m.eval e x fun v => m.step v fun y => execute m (m.extend e p y) body
  | .sourceLet p x body => m.eval e x fun saved =>
      m.step saved fun y => execute m (m.extend e p y) body

def source (m : Ops X P E V R) (seq : Bool) (endExpr : X) (e : E) : List (Item X P) → R
  | [] => m.eval e endExpr m.done
  | .expr x :: rest =>
      let next := fun _ : V => source m seq endExpr e rest
      m.eval e x fun v => if seq then m.step v next else next v
  | .bind p x :: rest => m.eval e x fun v => source m seq endExpr (m.extend e p v) rest
  | .openHidden p x :: rest =>
      m.eval e x fun f => m.applyHidden f fun v => source m seq endExpr (m.extend e p v) rest
  | .action p x _ :: rest =>
      m.eval e x fun v => m.step v fun y => source m seq endExpr (m.extend e p y) rest

theorem order (m : Ops X P E V R) (seq : Bool) (xs : List (Item X P)) (x : X) (e : E) :
    execute m e (xs.foldr (wrap seq) (.finish x)) = source m seq x e xs := by
  induction xs generalizing e with
  | nil => rfl
  | cons item rest ih =>
    cases item with
    | action p y known => cases known <;> simp [wrap, execute, source, ih]
    | _ => cases seq <;> simp [wrap, execute, source, ih]

theorem correct (m : Ops X P E V R) (seq : Bool) (xs : List (Item X P)) (x : X) (e : E) :
    (project seq (xs ++ [.expr x])).map (execute m e) =
      if xs.all (permitted seq) then some (source m seq x e xs) else none := by
  rw [trailing]
  split <;> simp [order]

end Kio.Surface.Blocks

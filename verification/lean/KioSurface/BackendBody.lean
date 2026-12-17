import KioSurface.BackendStages

namespace Kio.Backend.Body

variable {A B C D S H E P Q : Type}

/-- Relate successful returns by value and failures by their observed
    exception. Both paths preserve the complete trace and final state. -/
def Replies (r : A → B → Prop) : Except E A → Except E B → Prop
  | .ok a, .ok b => r a b
  | .error a, .error b => a = b
  | _, _ => False

def Agree (heap : S → H → Prop) (r : A → B → Prop) (f : Run S E A) (g : Run H E B) : Prop :=
  ∀ s h, heap s h → (f s).trace = (g h).trace ∧ heap (f s).heap (g h).heap ∧
    Replies r (f s).answer (g h).answer

theorem pureValue (heap : S → H → Prop) {r : A → B → Prop} (p : r a b) :
    Agree heap r (ret (E := E) a) (ret b) := fun _ _ h => ⟨rfl, h, p⟩

theorem sequence {heap : S → H → Prop} {r : A → B → Prop} {q : C → D → Prop}
    {f : Run S E A} {g : Run H E B} {k : A → Run S E C} {l : B → Run H E D}
    (x : Agree heap r f g) (y : ∀ a b, r a b → Agree heap q (k a) (l b)) :
    Agree heap q (seqRun f k) (seqRun g l) := by
  intro s h init
  have hx := x s h init
  cases ff : f s with | mk xs s' v =>
    cases gg : g h with | mk ys h' w =>
      simp only [ff, gg] at hx
      obtain ⟨rfl, state, val⟩ := hx
      cases v <;> cases w <;> simp only [Replies] at val
      · exact ⟨by simp [seqRun, ff, gg], by simpa [seqRun, ff, gg] using state,
          by simpa [seqRun, ff, gg, Replies] using val⟩
      all_goals first | contradiction | simpa [seqRun, ff, gg] using y _ _ val s' h' state

abbrev Env (A : Type) := Nat → A

def push (v : A) (e : Env A) : Env A
  | 0 => v
  | n+1 => e n

def Aligned (r : A → B → Prop) (e : Env A) (d : Env B) := ∀ i, r (e i) (d i)

theorem extend {r : A → B → Prop} (ed : Aligned r e d) (xy : r x y) :
    Aligned r (push x e) (push y d)
  | 0 => xy
  | n+1 => ed n

mutual
  inductive Expr (P : Type) where
    | read (i : Nat)
    | delay (body : Expr P)
    | bind (value body : Expr P)
    | seq (value body : Expr P)
    | choose (target left right : Expr P)
    | apply (op : P) (args : Inputs P)
  inductive Inputs (P : Type) where
    | nil
    | cons (head : Expr P) (tail : Inputs P)
end

mutual
  inductive Code (Q : Type) where
    | load (i : Nat)
    | save (body : Code Q)
    | localBind (value body : Code Q)
    | discard (value body : Code Q)
    | branch (target left right : Code Q)
    | invoke (writes : Writes Q) (op : Q)
  inductive Writes (Q : Type) where
    | done
    | store (value : Code Q) (next : Writes Q)
end

structure Ops (P X S E A : Type) where
  close : X → Env A → A
  split : A → Bool × A
  op : P → List A → Run S E A

abbrev Source (P S E A : Type) := Ops P (Expr P) S E A
abbrev Native (Q H E B : Type) := Ops Q (Code Q) H E B

mutual
  def eval (m : Source P S E A) (e : Env A) : Expr P → Run S E A
    | .read i => ret (e i)
    | .delay body => ret (m.close body e)
    | .bind x b => seqRun (eval m e x) fun v => eval m (push v e) b
    | .seq x b => seqRun (eval m e x) fun _ => eval m e b
    | .choose x l r => seqRun (eval m e x) fun v =>
        let (tag, payload) := m.split v
        if tag then eval m (push payload e) l else eval m (push payload e) r
    | .apply p xs => seqRun (readAll m e xs) (m.op p)
  def readAll (m : Source P S E A) (e : Env A) : Inputs P → Run S E (List A)
    | .nil => ret []
    | .cons x rest => seqRun (eval m e x) fun v =>
        seqRun (readAll m e rest) fun vs => ret (v :: vs)
end

mutual
  def execute (m : Native Q H E B) (e : Env B) : Code Q → Run H E B
    | .load i => ret (e i)
    | .save body => ret (m.close body e)
    | .localBind x b => seqRun (execute m e x) fun v => execute m (push v e) b
    | .discard x b => seqRun (execute m e x) fun _ => execute m e b
    | .branch x l r => seqRun (execute m e x) fun v =>
        let (tag, payload) := m.split v
        if tag then execute m (push payload e) l else execute m (push payload e) r
    | .invoke xs q => seqRun (fill m e xs []) (m.op q)
  def fill (m : Native Q H E B) (e : Env B) : Writes Q → List B → Run H E (List B)
    | .done, saved => ret saved.reverse
    | .store x rest, saved => seqRun (execute m e x) fun v => fill m e rest (v :: saved)
end

mutual
  def emit (tag : P → Q) : Expr P → Code Q
    | .read i => .load i
    | .delay b => .save (emit tag b)
    | .bind x b => .localBind (emit tag x) (emit tag b)
    | .seq x b => .discard (emit tag x) (emit tag b)
    | .choose x l r => .branch (emit tag x) (emit tag l) (emit tag r)
    | .apply p xs => .invoke (plan tag xs) (tag p)
  def plan (tag : P → Q) : Inputs P → Writes Q
    | .nil => .done
    | .cons x rest => .store (emit tag x) (plan tag rest)
end

inductive Related (r : A → B → Prop) : List A → List B → Prop where
  | nil : Related r [] []
  | cons : r x y → Related r xs ys → Related r (x :: xs) (y :: ys)

theorem Related.append {r : A → B → Prop} (x : Related r xs ys) (y : Related r as bs) :
    Related r (xs ++ as) (ys ++ bs) := by
  induction x with
  | nil => exact y
  | cons head _ ih => exact .cons head ih

structure Local (s : Source P S E A) (n : Native Q H E B) (tag : P → Q)
    (heap : S → H → Prop) (r : A → B → Prop) : Prop where
  op : ∀ p xs ys, Related r xs ys → Agree heap r (s.op p xs) (n.op (tag p) ys)
  split : ∀ a b, r a b →
    (s.split a).1 = (n.split b).1 ∧ r (s.split a).2 (n.split b).2
  save : ∀ t c e d, Aligned r e d →
    (∀ x y, r x y → Agree heap r (eval s (push x e) t) (execute n (push y d) c)) →
    r (s.close t e) (n.close c d)

variable {s : Source P S E A} {n : Native Q H E B} {tag : P → Q}
    {heap : S → H → Prop} {r : A → B → Prop}

mutual
  theorem body (ok : Local s n tag heap r) (t : Expr P) {e d} (align : Aligned r e d) :
      Agree heap r (eval s e t) (execute n d (emit tag t)) := by
    cases t with
    | read i => simpa [eval, execute, emit] using pureValue (E := E) heap (align i)
    | delay b =>
      simp only [eval, emit, execute]
      exact pureValue heap (ok.save _ _ _ _ align fun _ _ xy => body ok b (extend align xy))
    | bind x b =>
      simp only [eval, emit, execute]
      exact sequence (body ok x align) fun _ _ xy => body ok b (extend align xy)
    | seq x b =>
      simp only [eval, emit, execute]
      exact sequence (body ok x align) fun _ _ _ => body ok b align
    | choose x l u =>
      simp only [eval, emit, execute]
      apply sequence (body ok x align)
      intro a b h
      have ⟨same, rel⟩ := ok.split a b h
      rw [same]
      split
      · exact body ok l (extend align rel)
      · exact body ok u (extend align rel)
    | apply p xs =>
      simp only [eval, emit, execute]
      have args := collected ok xs align [] [] .nil
      simp only [List.nil_append, Stages.right] at args
      exact sequence args (ok.op p)
  theorem collected (ok : Local s n tag heap r) (xs : Inputs P) {e d} (align : Aligned r e d)
      (prefixValues : List A) (saved : List B) (prior : Related r prefixValues saved.reverse) :
      Agree heap (Related r)
        (seqRun (readAll s e xs) fun args => ret (prefixValues ++ args))
        (fill n d (plan tag xs) saved) := by
    cases xs with
    | nil =>
      simp only [readAll, plan, fill, Stages.left, List.append_nil]
      exact pureValue heap prior
    | cons x rest =>
      simp only [readAll, plan, fill, Stages.bind_assoc, Stages.left]
      apply sequence (body ok x align)
      intro a b rel
      have next : Related r (prefixValues ++ [a]) (b :: saved).reverse := by
        rw [List.reverse_cons]
        exact prior.append (.cons rel .nil)
      simpa only [List.append_assoc, List.cons_append, List.nil_append] using
        collected ok rest align _ _ next
end

end Kio.Backend.Body

import KioSurface.BackendPackage

namespace Kio.Backend.Signatures

open Body
open Typed (Shape)
open Typed.Erasure (Subst subst)

variable {A B P Q S H E : Type}

abbrev Layout := List Shape
abbrev Operations (P : Type) := P → Layout → Shape → Prop

mutual
  inductive Checks (ops : Operations P) : Layout → Expr P → Shape → Prop where
    | arg : Γ[i]? = some t → Checks ops Γ (.read i) t
    | closure : Checks ops (x :: Γ) b y → Checks ops Γ (.delay b) (.arrow x y)
    | localVar : Checks ops Γ a x → Checks ops (x :: Γ) b y → Checks ops Γ (.bind a b) y
    | discard : Checks ops Γ a x → Checks ops Γ b y → Checks ops Γ (.seq a b) y
    | branch : Checks ops Γ a (.choice x y) → Checks ops (x :: Γ) l z →
        Checks ops (y :: Γ) u z → Checks ops Γ (.choose a l u) z
    | call : ops p ts t → Arguments ops Γ args ts → Checks ops Γ (.apply p args) t
  inductive Arguments (ops : Operations P) : Layout → Inputs P → Layout → Prop where
    | nil : Arguments ops Γ .nil []
    | cons : Checks ops Γ a t → Arguments ops Γ args ts →
        Arguments ops Γ (.cons a args) (t :: ts)
end

abbrev Relation (A B : Type) := Shape → A → B → Prop

def Matches (r : Relation A B) (ts : Layout) (e : Env A) (f : Env B) :=
  ∀ i t, ts[i]? = some t → r t (e i) (f i)

theorem enter {r : Relation A B} (h : Matches r ts e f) (xy : r t x y) :
    Matches r (t :: ts) (push x e) (push y f) := by
  intro i u mem
  cases i with
  | zero => simp at mem; subst u; exact xy
  | succ j => exact h j u (by simpa using mem)

inductive Packet (r : Relation A B) : Layout → List A → List B → Prop where
  | nil : Packet r [] [] []
  | cons : r t x y → Packet r ts xs ys → Packet r (t :: ts) (x :: xs) (y :: ys)

theorem append {r : Relation A B} (l : Packet r ts xs ys) (h : r t x y) :
    Packet r (ts ++ [t]) (xs ++ [x]) (ys ++ [y]) := by
  induction l with
  | nil => exact .cons h .nil
  | cons head _ ih => exact .cons head ih

structure Rules (s : Source P S E A) (n : Native Q H E B) (tag : P → Q)
    (ops : Operations P) (heap : S → H → Prop) (r : Relation A B) : Prop where
  op : ∀ p ts t, ops p ts t → ∀ xs ys, Packet r ts xs ys →
    Agree heap (r t) (s.op p xs) (n.op (tag p) ys)
  split : ∀ x y a b, r (.choice x y) a b →
    (s.split a).1 = (n.split b).1 ∧
    r (if (s.split a).1 then x else y) (s.split a).2 (n.split b).2
  save : ∀ ts x y t e f, Checks ops (x :: ts) t y → Matches r ts e f →
    (∀ a b, r x a b → Agree heap (r y) (eval s (push a e) t) (execute n (push b f) (emit tag t))) →
    r (.arrow x y) (s.close t e) (n.close (emit tag t) f)

variable {s : Source P S E A} {n : Native Q H E B} {tag : P → Q}
    {heap : S → H → Prop} {r : Relation A B} {ops : Operations P}

mutual
  theorem sound (ok : Rules s n tag ops heap r) (typing : Checks ops Γ a t)
      (env : Matches r Γ e f) :
      Agree heap (r t) (eval s e a) (execute n f (emit tag a)) := by
    cases typing with
    | arg atSlot => exact pureValue heap (env _ _ atSlot)
    | closure bodyOK =>
      simp only [eval, emit, execute]
      exact pureValue heap (ok.save _ _ _ _ _ _ bodyOK env fun _ _ xy =>
        sound ok bodyOK (enter env xy))
    | localVar init bodyOK =>
      simp only [eval, emit, execute]
      exact sequence (sound ok init env) fun _ _ xy => sound ok bodyOK (enter env xy)
    | discard first later =>
      simp only [eval, emit, execute]
      exact sequence (sound ok first env) fun _ _ _ => sound ok later env
    | branch target left right =>
      simp only [eval, emit, execute]
      apply sequence (sound ok target env)
      intro x y aligned
      have ⟨eq, payload⟩ := ok.split _ _ _ _ aligned
      rw [← eq]
      split <;> rename_i h <;> simp only [h, ↓reduceIte] at payload
      · exact sound ok left (enter env payload)
      · exact sound ok right (enter env payload)
    | call uses args =>
      simp only [eval, emit, execute]
      have inputs := collect ok args env (Packet.nil (r := r)) (saved := [])
      simp only [List.nil_append, Stages.right] at inputs
      exact sequence inputs (ok.op _ _ _ uses)
  theorem collect (ok : Rules s n tag ops heap r) (args : Arguments ops Γ xs ts)
      (env : Matches r Γ e f) (prior : Packet r done earlier saved.reverse) :
      Agree heap (Packet r (done ++ ts))
        (seqRun (readAll s e xs) fun vs => ret (earlier ++ vs))
        (fill n f (plan tag xs) saved) := by
    cases args with
    | nil =>
      simp only [readAll, plan, fill, Stages.left, List.append_nil]
      exact pureValue heap prior
    | cons head tail =>
      simp only [readAll, plan, fill, Stages.bind_assoc, Stages.left]
      apply sequence (sound ok head env)
      intro x y related
      have next := append prior related
      rw [← List.reverse_cons] at next
      simpa only [List.append_assoc, List.cons_append, List.nil_append] using
        collect ok tail env next
end

structure Export (P : Type) where
  parameters : Layout
  result : Shape
  value : Expr P

abbrev Signature := Layout × Shape

def declare (d : Export P) : Signature := (d.parameters, d.result)
def compileBody (tag : P → Q) (d : Export P) : Code Q := emit tag d.value

def specialize (σ : Subst) (sig : Signature) : Signature :=
  (sig.1.map (subst σ), subst σ sig.2)

def instanceOf (σ : Subst) (r : Relation A B) : Relation A B := fun t => r (subst σ t)

theorem arguments (σ : Subst) (r : Relation A B)
    (caller : Matches r (ts.map (subst σ)) e f) : Matches (instanceOf σ r) ts e f := by
  intro i t hit
  exact caller i _ (by simp [hit])

open Package (readKey render)

/-- The public signature specifies both the incoming environment and
    the successful result. A failed call still has to match its trace,
    state and exception. Native operations need rules only for packets
    at their actual types. -/
theorem published (table : Nat → Option (Export P)) (tag : P → Q)
    (consistent : References.Coherent names) (keyOf : (key, owner) ∈ names)
    (entry : table owner = some d)
    (typed : Checks ops d.parameters d.value d.result)
    (left : names.Perm ds) (right : names.Perm bs) :
    let sig := (d.parameters, d.result)
    let code := emit tag d.value
    readKey key (render table declare ds) = some sig ∧
    readKey key (render table (compileBody tag) bs) = some code ∧
    ∀ (σ : Subst) (s : Source P S E A) (n : Native Q H E B)
      (heap : S → H → Prop) (r : Relation A B),
      Rules s n tag ops heap (instanceOf σ r) →
      ∀ e f, Matches r (specialize σ sig).1 e f →
        Agree heap (r (specialize σ sig).2) (eval s e d.value) (execute n f code) := by
  obtain ⟨decl, impl⟩ := Package.pair declare (compileBody tag) table consistent keyOf entry left right
  refine ⟨decl, impl, ?_⟩
  intro σ source native state rel ok e f inputs
  exact sound (r := instanceOf σ rel) ok typed (arguments σ rel inputs)

/- The environments below follow the order of the public parameters.
   Entering a closure places its new parameter before the saved ones. -/
inductive Action where
  | call
  | add
  | print

inductive accepts : Operations Action where
  | invoke : accepts .call [.arrow x y, x] y
  | add : accepts .add [.param 0, .param 0] (.param 0)
  | print : accepts .print [.param 0] .unit

def invoke (f x : Expr Action) : Expr Action := .apply .call (.cons f (.cons x .nil))

def via : Export Action :=
  ⟨[.arrow (.param 0) (.param 1), .param 0], .param 1, invoke (.read 0) (.read 1)⟩

def twice : Export Action :=
  ⟨[.arrow (.param 0) (.param 0), .param 0], .param 0,
    invoke (.read 0) (invoke (.read 0) (.read 1))⟩

def make : Export Action :=
  ⟨[.param 0], .arrow (.param 0) (.param 0),
    .delay (.apply .add (.cons (.read 0) (.cons (.read 1) .nil)))⟩

theorem applyVia : Checks accepts via.parameters via.value via.result :=
  .call (accepts.invoke (x := .param 0)) (.cons (.arg rfl) (.cons (.arg rfl) .nil))

theorem applyTwice : Checks accepts twice.parameters twice.value twice.result :=
  .call (accepts.invoke (x := .param 0)) (.cons (.arg rfl)
    (.cons (.call (accepts.invoke (x := .param 0)) (.cons (.arg rfl) (.cons (.arg rfl) .nil))) .nil))

theorem makeStep : Checks accepts make.parameters make.value make.result :=
  .closure (.call accepts.add (.cons (.arg rfl) (.cons (.arg rfl) .nil)))

def logValue (i : Nat) : Expr Action := .apply .print (.cons (.read i) .nil)

def logger : Export Action :=
  ⟨[], .arrow (.param 0) (.arrow (.param 0) .unit),
    .delay (.delay (.seq (logValue 1) (logValue 0)))⟩

theorem makeLogger : Checks accepts logger.parameters logger.value logger.result :=
  .closure (.closure (.discard (x := .unit) (.call accepts.print (.cons (.arg rfl) .nil))
    (.call accepts.print (.cons (.arg rfl) .nil))))

theorem wrongReturn : ¬ Checks accepts via.parameters via.value (.param 0) := by
  intro h
  cases h with
  | call fn args =>
    cases fn
    cases args with
    | cons head _ =>
      cases head with
      | arg slot => simp [via] at slot

end Kio.Backend.Signatures

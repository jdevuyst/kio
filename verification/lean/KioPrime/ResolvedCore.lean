import KioPrime.Hidden

namespace Kio.Prime.Normalization
open Expr Candidate Primitive

/-- Resolved primitive spines in the simulation. Both types of projection
    take a genuine step. The nominal equation holds at the level of
    candidates only, after the declaration and its arguments have been fixed. -/
inductive CoreStep : Expr → Expr → Prop where
  | beta : CoreStep (app (lam b) x) (b.openAt x)
  | typeBeta : CoreStep (Normalization.force (delay b)) b
  | seqUnit : CoreStep (app (Primitive.drop e) unit) e
  | fst : CoreStep (app (pack a b) first) a
  | snd : CoreStep (app (pack a b) second) b
  | sum : CoreStep (app (app (inject s e) l) r) (app (s.select l r) e)
  | direct : CoreStep (app unit (app unit v)) v
  | existsProj : CoreStep (app unit (wrap n v)) (wrap n v)
  | branch : CoreStep (app (app (literal s) l) r) (app (s.select l r) unit)
  | logical : CoreStep (short on (literal actual) r)
      (if on = actual then app r unit else literal actual)
  | body : CoreStep e v → CoreStep (lam e) (lam v)
  | left : CoreStep e v → CoreStep (app e x) (app v x)
  | right : CoreStep e v → CoreStep (app f e) (app f v)

theorem CoreStep.contracts (h : CoreStep x y) : Contracts x y := by
  induction h with
  | beta => exact .first .beta
  | typeBeta => exact discard _ _
  | seqUnit => exact discard _ _
  | fst => exact fst_beta _ _
  | snd => exact snd_beta _ _
  | sum => exact dispatch _ _ _ _
  | direct => exact .thenStep .beta (.first .beta)
  | existsProj => exact .first .beta
  | branch => exact dispatch _ _ _ _
  | logical => exact short_beta _ _ _
  | body _ ih => exact ih.map lam Step.body
  | left _ ih => exact ih.apply
  | right _ ih => exact ih.map (app _) Step.right

/-- Semantic typing of the resolved spines. Type arguments choose a
    family member. Free references represent opaque items. -/
inductive Checked : (Nat → Candidate) → Expr → Candidate → Prop where
  | explicit : HasType kinds ks ctx e t →
      (∀ i u, ctx[i]? = some u → Γ i = interpret a ρ u []) →
      Checked Γ (erase e) (interpret a ρ t [])
  | ref : Checked Γ (var i) (Γ i)
  | unit : Checked Γ Primitive.unit top
  | lam : Checked (cons a Γ) body b → Checked Γ (.lam body) (arrow a b)
  | app : Checked Γ f (arrow a b) → Checked Γ x a → Checked Γ (.app f x) b
  | all {f : Family → Candidate} :
      (∀ x, Checked Γ b (f x)) → Checked Γ (delay b) (forallC f)
  | specialize {f : Family → Candidate} :
      Checked Γ e (forallC f) → Checked Γ (Normalization.force e) (f t)
  | pair : Checked Γ x a → Checked Γ y b → Checked Γ (pack x y) (both a b)
  | fst : Checked Γ e (both a b) → Checked Γ (.app e first) a
  | snd : Checked Γ e (both a b) → Checked Γ (.app e second) b
  | inject {s : Sums.Side} : Checked Γ x (s.select a b) → Checked Γ (Primitive.inject s x) (either a b)
  | dispatch : Checked Γ x (either a b) → Checked Γ l (arrow a c) → Checked Γ r (arrow b c) →
      Checked Γ (.app (.app x l) r) c
  | boolLit : Checked Γ (literal s) bool
  | short : Checked Γ x bool → Checked Γ r (arrow top bool) →
      Checked Γ (Primitive.short on x r) bool
  | seq : Checked Γ x top → Checked Γ y b → Checked Γ (.app (Primitive.drop y) x) b
  | box : n = p → Checked Γ x p → Checked Γ (.app Primitive.unit x) n
  | hide {p : List Family → Candidate} (ws : List Family) :
      n = hidden ws.length p → Checked Γ x (p ws) → Checked Γ (wrap ws.length x) n
  | get : n = p → Checked Γ x n → Checked Γ (.app Primitive.unit x) p
  | absurd : Checked Γ x (meet id) → Checked Γ x a

theorem Checked.substitution (h : Checked Γ e t)
    (env : ∀ i, (Γ i).mem (σ i)) : t.mem (e.sub σ) := by
  induction h generalizing σ with
  | explicit typed ctx =>
    exact fundamental typed (fun i u found => ctx i u found ▸ env i)
  | ref => exact env _
  | unit => exact unit_mem
  | lam _ ih =>
    apply introArrow
    intro x hx
    rw [open_push]
    apply ih
    intro i
    cases i with
    | zero => exact hx
    | succ i => exact env i
  | app _ _ f x => exact (f env).2 _ (x env)
  | all _ ih =>
    simp only [delay, sub, delayed_sub]
    exact introDelay trivial fun y => ih y env
  | specialize _ ih => exact Candidate.force (ih env) _
  | pair _ _ l r =>
    simp only [pack, sub, delayed_sub]
    exact introPair (l env) (r env)
  | fst _ ih => exact fst_typed (ih env)
  | snd _ ih => exact snd_typed (ih env)
  | @inject _ _ _ _ s _ ih =>
    cases s <;> simp only [Primitive.inject, sub, delayed_sub, Sums.Side.select]
    · exact injection .left (ih env)
    · exact injection .right (ih env)
  | dispatch _ _ _ x l r => exact eliminate (x env) (l env) (r env)
  | @boolLit _ s =>
    cases s
    · exact literal_mem .left
    · exact literal_mem .right
  | @short _ _ _ on _ _ x r =>
    cases on <;> simp only [Primitive.short, Sums.Side.select, Primitive.drop, sub, delayed_sub]
    · exact short_mem .left (x env) (r env)
    · exact short_mem .right (x env) (r env)
  | seq _ _ x y =>
    simp only [Primitive.drop, sub, delayed_sub]
    exact (ignore (y env)).2 _ (x env)
  | box eq _ ih | get eq _ ih =>
    cases eq
    exact (identity_mem _).2 _ (ih env)
  | hide ws eq _ ih =>
    cases eq
    simp only [wrap, delay, sub, delayed_sub, stages_sub]
    exact wrap_mem ws (ih env)
  | absurd _ ih => exact (ih env).2 _

theorem Checked.mem (h : Checked Γ e t) : t.mem e := by
  simpa using h.substitution (σ := var) (fun _ => variable_mem _ _)

theorem CoreStep.preserves (h : CoreStep x y) {c : Candidate} (hx : c.mem x) :
    c.mem y := by
  have k := h.contracts
  clear h
  unfold Contracts at k
  induction k with
  | single s => exact c.red hx s
  | tail _ s ih => exact ih (c.red hx s)

theorem Checked.normalizes (h : Checked Γ e t) : Acc (fun u v => CoreStep v u) e := by
  have ht := (t.sn h.mem).transGen
  clear h
  induction ht with
  | intro _ _ ih => exact .intro _ fun y hy => ih y (CoreStep.contracts hy)

/-- Tie a resolved positive component to the term proof. All members get
    their equations simultaneously. Boxing and projecting are then
    admissible at every index, including a changed recursive argument. -/
theorem positiveComponent {ι : Type} {rel : ι → ι → Prop}
    (m : Positivity.Interpretation Op (Indexed rel) slots Indexed.Below)
    (members : Member → Positivity.Payload Member Op)
    (ok : ∀ i, Positivity.check slots .pos (members i) = true) :
    ∃ x : Member → Indexed rel, ∀ i j,
      let payload := (Positivity.denote m x (members i)).get j
      let nominal := (x i).get j
      payload = nominal ∧
      ∀ Γ e, (Checked Γ e payload → Checked Γ (app unit e) nominal) ∧
        (Checked Γ e nominal → Checked Γ (app unit e) payload) ∧
        (Checked Γ e nominal → Acc (fun u v => CoreStep v u) e) := by
  obtain ⟨x, eq, _⟩ := Indexed.solve m members ok
  refine ⟨x, fun i j => ?_⟩
  have same := congrArg (fun z => Indexed.get z j) (eq i)
  exact ⟨same, fun _ _ => ⟨.box same.symm, .get same.symm, Checked.normalizes⟩⟩

end Kio.Prime.Normalization

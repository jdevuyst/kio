import KioPrime.RequestOrder

namespace Kio.Prime.Host

open Normalization Normalization.Modules Normalization.Declarations

private def read (slots : Nat → Term) (e : Term) := e.substituteValues slots

private theorem below {a b : Nat → Term} (same : EqualOn n (fun i => a (f i)) (fun i => b (g i))) :
    EqualOn (n+1)
      (fun i => (match Expr.up f i with | 0 => Term.var 0 | j+1 => (a j).renameValue Nat.succ))
      (fun i => (match Expr.up g i with | 0 => Term.var 0 | j+1 => (b j).renameValue Nat.succ)) := by
  intro i h
  cases i with
  | zero => rfl
  | succ i => exact congrArg (fun t => t.renameValue Nat.succ) (same i (by omega))

theorem typedSlots (checked : HasType k ks ctx e t)
    (a b : Nat → Term) (f g : Nat → Nat)
    (same : EqualOn ctx.length (fun i => a (f i)) (fun i => b (g i))) :
    (e.renameValue f).substituteValues a = (e.renameValue g).substituteValues b := by
  induction checked generalizing a b f g with
  | var h => exact same _ (List.getElem?_eq_some_iff.mp h).choose
  | unit => rfl
  | pair _ _ l r | app _ _ l r =>
    simp only [Term.renameValue, Term.substituteValues, l _ _ _ _ same, r _ _ _ _ same]
  | lam _ _ body =>
    simp only [Term.renameValue, Term.substituteValues]
    congr 1
    exact body _ _ _ _ (below same)
  | tlam _ body =>
    simp only [Term.renameValue, Term.substituteValues]
    congr 1
    apply body
    rw [List.length_map]
    intro i h
    exact congrArg (fun t => t.liftType 0) (same i h)
  | letE _ _ rhs body =>
    simp only [Term.renameValue, Term.substituteValues, rhs _ _ _ _ same]
    congr 1
    exact body _ _ _ _ (below same)
  | tapp _ _ _ ih => simp only [Term.renameValue, Term.substituteValues, ih _ _ _ _ same]

private theorem reads : ReadsWithin read := by
  intro _ _ _ _ _ _ _ _ typed same
  exact typedSlots typed _ _ _ _ same

private theorem steps (ds : List Entry) (a : Nat → Term) :
    ds.foldl (Modules.install read) a = ds.foldl Host.install a := by
  induction ds generalizing a with
  | nil => rfl
  | cons d ds ih =>
    have eq : Modules.install read a d = Host.install a d := by
      funext i; cases i <;> rfl
    rw [List.foldl_cons, eq, ih]
    rfl

private theorem join (base : Admitted k ys us) (more : Admitted k (available ys us) vs) :
    Admitted k ys (us ++ vs) := by
  induction base with
  | done => exact more
  | next scope checked _ ih => exact .next scope checked (ih more)

private theorem combine (ys : Layout) (us vs : List UnitPlan) :
    available ys (us ++ vs) = available (available ys us) vs ∧
    assemble ys (us ++ vs) = assemble ys us ++ assemble (available ys us) vs := by
  constructor
  · simp [available]
  · induction us generalizing ys with
    | nil => rfl
    | cons u us ih =>
      simp only [List.cons_append, assemble, ih, List.append_assoc]
      rfl

/-- Insert new definitions at any module boundary. Old consumers
    may also add imports, including references to the new exports. -/
theorem inserted (base : Admitted k ys us)
    (extra : Admitted k (available ys us) vs)
    (fresh : ∀ u ∈ vs, ∀ d ∈ u.code, d.1 ∉ (available ys us).map Prod.fst)
    (rest : Admitted k (available ys us) ws)
    (extend : AddsImports (available (available ys us) vs) ws zs)
    (scope : needs ⊆ available ys (us ++ ws))
    (typed : infer k [] (types needs) e = some t) :
    Admitted k ys (us ++ vs ++ zs) ∧
    needs ⊆ available ys (us ++ vs ++ zs) ∧
    linked ys (us ++ ws) needs e = linked ys (us ++ vs ++ zs) needs e := by
  have orig := combine ys us ws
  rw [orig.1] at scope
  have start : Preserves (available ys us) (realize (assemble ys us))
      (available ys us) (realize (assemble ys us)) := ⟨fun _ h => h, fun _ _ => rfl⟩
  obtain ⟨admit, keep⟩ := chain reads (external read start fresh) rest
  obtain ⟨valid, layout, slots⟩ := chainExtension extend admit
  have endBase := combine ys us vs
  have all := combine ys (us ++ vs) zs
  refine ⟨join (join base extra) (endBase.1.symm ▸ valid), ?_, ?_⟩
  · rw [all.1, endBase.1, layout]
    exact List.Subset.trans scope keep.includes
  · unfold linked
    rw [orig.1, orig.2, all.1, all.2, endBase.1, endBase.2, slots, layout]
    simp only [steps] at keep
    simp only [realize, List.foldl_append]
    exact typedSlots (infer_sound _ typed) _ _ _ _ (projected keep scope)

/-- The client can import more declarations too. The imported ports
    themselves determine how to move the references in the old body. -/
theorem sameRequests (same : linked ys us needs e = linked ys vs needs e)
    (grow : needs ⊆ more) (scope : more ⊆ available ys vs)
    (typed : infer k [] (types needs) e = some t)
    (first : History (linked ys us needs e) replies calls answer) :
    infer k [] (types more) (widen needs more e) = some t ∧
    History (linked ys vs more (widen needs more e)) replies calls answer ∧
    ∀ {others result}, History (linked ys vs more (widen needs more e)) replies others result →
      calls = others ∧ answer = result := by
  obtain ⟨accepted, _, relocated⟩ := consumerExtension grow scope typed
  have later : History (linked ys vs more (widen needs more e)) replies calls answer := by
    rw [same] at first
    unfold linked at first ⊢
    rw [← relocated]
    exact first
  exact ⟨accepted, later, later.determined⟩

end Kio.Prime.Host

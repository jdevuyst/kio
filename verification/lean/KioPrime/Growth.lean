import KioPrime.Modules

namespace Kio.Prime.Normalization.Modules

open Expr Declarations

/-- Values beyond the end of a context are unobservable under every binder. -/
def EqualOn (n : Nat) (a b : Nat → Expr) := ∀ i, i < n → a i = b i

private theorem under (same : EqualOn n a b) : EqualOn (n+1) (push a) (push b) := by
  intro i h
  cases i with
  | zero => rfl
  | succ i => simp [push, cons, same i (by omega)]

theorem confined (checked : HasType k ks ctx e t) (same : EqualOn ctx.length a b) :
    (erase e).sub a = (erase e).sub b := by
  induction checked generalizing a b with
  | var h => exact same _ (List.getElem?_eq_some_iff.mp h).choose
  | unit => rfl
  | pair _ _ l r => simp [erase, pack, sub, l same, r same]; rfl
  | lam _ _ body => simp [erase, sub, body (under same)]
  | tlam _ body =>
    simp only [List.length_map] at body
    simp [erase, delay, sub, body same]
  | app _ _ f x => simp [erase, sub, f same, x same]
  | letE _ _ rhs body => simp [erase, sub, rhs same, body (under same)]
  | tapp _ _ _ f => simp [erase, force, sub, f same, push, cons]

structure Preserves (old : Layout) (a : Nat → Expr) (now : Layout) (b : Nat → Expr) : Prop where
  includes : old ⊆ now
  meaning : ∀ p ∈ old, a (old.idxOf p) = b (now.idxOf p)

theorem fresh (keep : Preserves old a now b) (newKey : p.1 ∉ old.map Prod.fst) (value : Expr) :
    Preserves old a (p :: now) (cons value b) := by
  refine ⟨fun _ h => List.mem_cons_of_mem _ (keep.includes h), ?_⟩
  intro key mem
  have diff : key ≠ p := by
    rintro rfl
    exact newKey (List.mem_map.mpr ⟨_,mem,rfl⟩)
  simp [List.idxOf_cons, Ne.symm diff, cons, keep.meaning key mem]

theorem shared (keep : Preserves old a now b) (p : Port) (value : Expr) :
    Preserves (p :: old) (cons value a) (p :: now) (cons value b) := by
  refine ⟨List.cons_subset_cons _ keep.includes, ?_⟩
  intro key mem
  by_cases eq : key = p
  · subst key; simp [cons]
  simp [List.idxOf_cons, Ne.symm eq, cons, keep.meaning key (by simpa [eq] using mem)]

theorem projected (keep : Preserves old a now b) (scope : needs ⊆ old) :
    EqualOn (types needs).length (fun i => a (locate needs old i))
      (fun i => b (locate needs now i)) := by
  intro i hi
  simp [types] at hi
  simpa [locate, List.getElem?_eq_getElem hi] using
    keep.meaning needs[i] (scope (List.getElem_mem hi))

theorem client (keep : Preserves old a now b) (scope : needs ⊆ old)
    (ok : infer k [] (types needs) e = some t) :
    (erase (e.renameValue (locate needs old))).sub a =
    (erase (e.renameValue (locate needs now))).sub b := by
  rw [erase_rename, erase_rename, sub_rename, sub_rename]
  exact confined (infer_sound _ ok) (projected keep scope)

theorem block (keep : Preserves old a now b) (valid : accepts k ts (ds.map Prod.snd) = true)
    (same : EqualOn ts.length (fun i => a (f i)) (fun i => b (g i))) :
    Preserves (after old ds) (link a (move f ds)) (after now ds) (link b (move g ds)) := by
  induction ds generalizing ts old now a b f g with
  | nil => exact keep
  | cons d ds ih =>
    rcases d with ⟨key,d⟩
    simp only [accepts, List.map_cons, Bool.and_eq_true, decide_eq_true_eq] at valid
    have eq := confined (infer_sound _ valid.1.2) same
    simp only [after, move, link, List.foldl_cons, erase_rename, sub_rename, eq]
    unfold after link at ih
    apply ih (shared keep (key,d.signature) _) valid.2
    intro i hi
    cases i with
    | zero => rfl
    | succ i => exact same i (Nat.lt_of_succ_lt_succ hi)

theorem chain (keep : Preserves old a now b) (ok : Admitted k old us) :
    Admitted k now us ∧
    Preserves (available old us) (link a (assemble old us))
      (available now us) (link b (assemble now us)) := by
  induction ok generalizing now a b with
  | done => exact ⟨.done, keep⟩
  | @next old us u scope accepted _ ih =>
    obtain ⟨tail, preserved⟩ := ih (block keep accepted (projected keep scope))
    refine ⟨.next (fun _ h => keep.includes (scope h)) accepted tail, ?_⟩
    simp only [assemble, link, List.foldl_append]
    exact preserved

/-- Insert a new export before an arbitrary suffix of consumers. The
    consumers retain their own import lists. The value of the new export
    is unconstrained because none of these references can select it. -/
theorem extension (old : Layout) (a : Nat → Expr) (p : Port) (value : Expr)
    (newKey : p.1 ∉ old.map Prod.fst) (ok : Admitted k old us)
    (scope : needs ⊆ available old us) (typed : infer k [] (types needs) e = some t) :
    Admitted k (p :: old) us ∧
    (erase (e.renameValue (locate needs (available old us)))).sub (link a (assemble old us)) =
      (erase (e.renameValue (locate needs (available (p :: old) us)))).sub
        (link (cons value a) (assemble (p :: old) us)) := by
  have initial : Preserves old a old a := ⟨fun _ h => h, fun _ _ => rfl⟩
  obtain ⟨admitted, keep⟩ := chain (fresh initial newKey value) ok
  exact ⟨admitted, client keep scope typed⟩

end Kio.Prime.Normalization.Modules

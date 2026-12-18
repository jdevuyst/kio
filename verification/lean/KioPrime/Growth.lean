import KioPrime.Modules

namespace Kio.Prime.Normalization.Modules

open Expr Declarations

/-- Values beyond the end of a context are unobservable under every binder. -/
def EqualOn (n : Nat) (a b : Nat → α) := ∀ i, i < n → a i = b i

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

structure Preserves (old : Layout) (a : Nat → α) (now : Layout) (b : Nat → α) : Prop where
  includes : old ⊆ now
  meaning : ∀ p ∈ old, a (old.idxOf p) = b (now.idxOf p)

theorem fresh {a b : Nat → α} (keep : Preserves old a now b)
    (newKey : p.1 ∉ old.map Prod.fst) (value : α) :
    Preserves old a (p :: now) (cons value b) := by
  refine ⟨fun _ h => List.mem_cons_of_mem _ (keep.includes h), ?_⟩
  intro key mem
  have diff : key ≠ p := by
    rintro rfl
    exact newKey (List.mem_map.mpr ⟨_,mem,rfl⟩)
  simp [List.idxOf_cons, Ne.symm diff, cons, keep.meaning key mem]

theorem shared {a b : Nat → α} (keep : Preserves old a now b) (p : Port) (value : α) :
    Preserves (p :: old) (cons value a) (p :: now) (cons value b) := by
  refine ⟨List.cons_subset_cons _ keep.includes, ?_⟩
  intro key mem
  by_cases eq : key = p
  · subst key; simp [cons]
  simp [List.idxOf_cons, Ne.symm eq, cons, keep.meaning key (by simpa [eq] using mem)]

theorem projected {a b : Nat → α} (keep : Preserves old a now b) (scope : needs ⊆ old) :
    EqualOn (types needs).length (fun i => a (locate needs old i))
      (fun i => b (locate needs now i)) := by
  intro i hi
  simp [types] at hi
  simpa [locate, List.getElem?_eq_getElem hi] using
    keep.meaning needs[i] (scope (List.getElem_mem hi))

/-- A representation can reuse the module argument if relocating a
    checked body depends only on its resolved imports and locals. -/
def ReadsWithin (read : (Nat → α) → Term → α) :=
  ∀ {k ts e t} {a b : Nat → α} {f g : Nat → Nat},
    HasType k [] ts e t →
    EqualOn ts.length (fun i => a (f i)) (fun i => b (g i)) →
    read a (e.renameValue f) = read b (e.renameValue g)

def install (read : (Nat → α) → Term → α) (env : Nat → α) (d : Entry) :=
  cons (read env d.body) env

private theorem externalBlock {read : (Nat → α) → Term → α} {a b : Nat → α}
    (ds : Code) (f : Nat → Nat) (keep : Preserves ys a now b)
    (free : ∀ d ∈ ds, d.1 ∉ ys.map Prod.fst) :
    Preserves ys a (after now ds) ((move f ds).foldl (install read) b) := by
  induction ds generalizing now b f with
  | nil => exact keep
  | cons d ds ih =>
    obtain ⟨key,e⟩ := d
    simp only [List.forall_mem_cons] at free
    exact ih (up f) (fresh keep (p := (key,e.signature)) free.1 _) free.2

/-- Definitions in unrelated modules must not intercept an external
    operation, even if their signatures are identical. -/
theorem external {a b : Nat → α} (read : (Nat → α) → Term → α)
    (keep : Preserves ys a now b)
    (free : ∀ u ∈ us, ∀ d ∈ u.code, d.1 ∉ ys.map Prod.fst) :
    Preserves ys a (available now us) ((assemble now us).foldl (install read) b) := by
  induction us generalizing now b with
  | nil => exact keep
  | cons u us ih =>
    simp only [List.forall_mem_cons] at free
    rw [assemble, List.foldl_append]
    exact ih (externalBlock u.code (locate u.needs now) keep free.1) free.2

private def erasedBody (env : Nat → Expr) (e : Term) := (erase e).sub env

private theorem readsErased : ReadsWithin erasedBody := by
  intro _ _ _ _ _ _ _ _ h same
  simp only [erasedBody, erase_rename, sub_rename]
  exact confined h same

theorem client {a b : Nat → Expr} (keep : Preserves old a now b) (scope : needs ⊆ old)
    (ok : infer k [] (types needs) e = some t) :
    (erase (e.renameValue (locate needs old))).sub a =
    (erase (e.renameValue (locate needs now))).sub b :=
  readsErased (infer_sound _ ok) (projected keep scope)

theorem block {read : (Nat → α) → Term → α} {a b : Nat → α}
    (uses : ReadsWithin read) (keep : Preserves old a now b)
    (valid : accepts k ts (ds.map Prod.snd) = true)
    (same : EqualOn ts.length (fun i => a (f i)) (fun i => b (g i))) :
    Preserves (after old ds) ((move f ds).foldl (install read) a)
      (after now ds) ((move g ds).foldl (install read) b) := by
  induction ds generalizing ts old now a b f g with
  | nil => exact keep
  | cons d ds ih =>
    rcases d with ⟨key,d⟩
    simp only [accepts, List.map_cons, Bool.and_eq_true, decide_eq_true_eq] at valid
    have eq := uses (infer_sound _ valid.1.2) same
    simp only [after, move, List.foldl_cons, install, eq]
    unfold after at ih
    apply ih (shared keep (key,d.signature) _) valid.2
    intro i hi
    cases i with
    | zero => rfl
    | succ i => exact same i (Nat.lt_of_succ_lt_succ hi)

theorem chain {read : (Nat → α) → Term → α} {a b : Nat → α}
    (uses : ReadsWithin read) (keep : Preserves old a now b) (ok : Admitted k old us) :
    Admitted k now us ∧
    Preserves (available old us) ((assemble old us).foldl (install read) a)
      (available now us) ((assemble now us).foldl (install read) b) := by
  induction ok generalizing now a b with
  | done => exact ⟨.done, keep⟩
  | @next old us u scope accepted _ ih =>
    obtain ⟨tail, preserved⟩ := ih (block uses keep accepted (projected keep scope))
    refine ⟨.next (fun _ h => keep.includes (scope h)) accepted tail, ?_⟩
    simp only [assemble, List.foldl_append]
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
  obtain ⟨admitted, keep⟩ := chain (read := erasedBody) readsErased (fresh initial newKey value) ok
  exact ⟨admitted, client keep scope typed⟩

private theorem acrossBinder (same : ∀ i, i < n → f i = g (h i)) :
    ∀ i, i < n+1 → up f i = up g (up h i) := by
  intro i hi
  cases i with
  | zero => rfl
  | succ i => exact congrArg Nat.succ (same i (Nat.lt_of_succ_lt_succ hi))

private theorem relocate (ok : HasType k ks ts e t)
    (same : ∀ i, i < ts.length → f i = g (h i)) :
    e.renameValue f = (e.renameValue h).renameValue g := by
  induction ok generalizing f g h with
  | var found => exact congrArg Term.var (same _ (List.getElem?_eq_some_iff.mp found).choose)
  | unit => rfl
  | pair _ _ l r | app _ _ l r => simp only [Term.renameValue, l same, r same]
  | lam _ _ body =>
    simp only [Term.renameValue]
    congr 1
    exact body (acrossBinder same)
  | letE _ _ rhs body =>
    simp only [Term.renameValue, rhs same]
    congr 1
    exact body (acrossBinder same)
  | tlam _ body =>
    simp only [List.length_map] at body
    simp only [Term.renameValue, body same]
  | tapp _ _ _ callee => simp only [Term.renameValue, callee same]

def widen (needs more : Layout) (e : Term) := e.renameValue (locate needs more)

private theorem viaImports (ys : Layout) (grow : needs ⊆ more) :
    ∀ i, i < (types needs).length →
      locate needs ys i = locate more ys (locate needs more i) := by
  intro i hi
  simp only [types, List.length_map] at hi
  have seen := List.getElem?_eq_getElem hi
  have kept := origin grow seen
  simp only [locate, seen] at kept ⊢
  simp only [kept]

/-- An accepted import addition can change the positions of existing
    references. Relocating through that new layout reaches exactly the
    same term as going straight to the provider layout. -/
theorem consumerExtension (grow : needs ⊆ more) (scope : more ⊆ ys)
    (checked : infer k [] (types needs) e = some t) :
    infer k [] (types more) (widen needs more e) = some t ∧
    infer k [] (types ys) (e.renameValue (locate needs ys)) = some t ∧
    e.renameValue (locate needs ys) =
      (widen needs more e).renameValue (locate more ys) := by
  have typed := infer_sound _ checked
  exact ⟨infer_complete (typed.renameValue _ (covered grow)),
    infer_complete (typed.renameValue _ (covered (List.Subset.trans grow scope))),
    relocate typed (viaImports ys grow)⟩

/-- Keep declaration identities attached when relocating a whole module. -/
def reindex (f : Nat → Nat) (ds : Code) : Code :=
  (ds.map Prod.fst).zip (move f ds)

private theorem relocateBlock (ds : Code) (ys : Layout)
    (checked : accepts k ts (ds.map Prod.snd) = true)
    (same : ∀ i, i < ts.length → f i = g (h i)) :
    (reindex h ds).map Prod.snd = move h ds ∧
    after ys (reindex h ds) = after ys ds ∧
    move g (reindex h ds) = move f ds := by
  induction ds generalizing ts ys f g h with
  | nil => exact ⟨rfl, rfl, rfl⟩
  | cons d ds ih =>
    rcases d with ⟨key,d⟩
    simp only [List.map_cons, accepts, Bool.and_eq_true, decide_eq_true_eq] at checked
    obtain ⟨bodies, ports, eq⟩ :=
      ih ((key, d.signature) :: ys) checked.2 (acrossBinder same)
    have head := relocate (infer_sound _ checked.1.2) same
    unfold after at ports
    simp only [reindex, List.map_cons, move, List.zip_cons_cons, after, List.foldl_cons, head]
    exact ⟨congrArg (List.cons _) bodies, ports, congrArg (List.cons _) eq⟩

/-- Each module may import more of the declarations available at its
    position. Local references still count the preceding declarations. -/
inductive AddsImports : Layout → List UnitPlan → List UnitPlan → Prop where
  | done : AddsImports ys [] []
  | next : needs ⊆ more → more ⊆ ys → AddsImports (after ys ds) us vs →
      AddsImports ys (⟨needs, ds⟩ :: us) (⟨more, reindex (locate needs more) ds⟩ :: vs)

theorem chainExtension (change : AddsImports ys us vs) (checked : Admitted k ys us) :
    Admitted k ys vs ∧ available ys vs = available ys us ∧ assemble ys vs = assemble ys us := by
  induction change with
  | done => exact ⟨.done, rfl, rfl⟩
  | @next needs more ys ds us vs grow scope _ ih =>
    cases checked with
    | next _ valid rest =>
      obtain ⟨admit, exports, code⟩ := ih rest
      obtain ⟨bodies, ports, eq⟩ :=
        relocateBlock ds ys valid (viaImports ys grow)
      refine ⟨.next scope ?_ ?_, ?_, ?_⟩
      · rw [bodies]
        exact accepted valid (covered grow)
      · rw [ports]
        exact admit
      · unfold available at *
        simpa only [List.foldl_cons, ports] using exports
      · simp only [assemble, ports, eq, code]

end Kio.Prime.Normalization.Modules

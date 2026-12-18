import KioPrime.Imports

namespace Kio.Prime.Normalization.Modules.Providers

open Declarations Expr

/-- One resolved declaration supplies both the visible header and the
    definition installed in the provider block. -/
structure Row where
  name : Header.Path × Nat
  declaration : Header.Declaration
  body : Term

def world (rows : List Row) : Header.World := fun path name =>
  (rows.find? fun r => r.name == (path, name)).map Row.declaration

def Row.slot (decode : Nat → Ty) (r : Row) : Port :=
  (r.declaration.identity, decode r.declaration.signature)

def Row.entry (decode : Nat → Ty) (r : Row) : Entry :=
  ⟨decode r.declaration.signature, r.body⟩

def block (decode : Nat → Ty) (rows : List Row) : UnitPlan :=
  ⟨[], rows.map fun r => (r.declaration.identity, r.entry decode)⟩

private theorem only {key : Row → α} {rows : List Row} {a b : Row}
    (ok : (rows.map key).Nodup) (left : a ∈ rows) (right : b ∈ rows)
    (eq : key a = key b) : a = b := by
  induction rows with
  | nil => contradiction
  | cons r rs ih =>
    simp only [List.map_cons, List.nodup_cons] at ok
    rcases List.mem_cons.mp left with rfl | l
    · rcases List.mem_cons.mp right with rfl | m
      · rfl
      · exact False.elim (ok.1 (eq.symm ▸ List.mem_map_of_mem m))
    · rcases List.mem_cons.mp right with rfl | m
      · exact False.elim (ok.1 (eq ▸ List.mem_map_of_mem l))
      · exact ih ok.2 l m

theorem published {rows : List Row} (unique : (rows.map Row.name).Nodup)
    (member : r ∈ rows) : world rows r.name.1 r.name.2 = some r.declaration := by
  unfold world
  cases found : rows.find? (fun a => a.name == (r.name.1, r.name.2)) with
  | none =>
    have h := List.find?_eq_none.mp found r member
    simp at h
  | some a =>
    have eq := List.find?_some found
    rw [beq_iff_eq] at eq
    rw [only unique (List.mem_of_find?_eq_some found) member eq]
    rfl

theorem grows {rows more : List Row} (unique : (more.map Row.name).Nodup)
    (add : rows ⊆ more) : Header.Grows (world rows) (world more) := by
  intro path name d seen
  unfold world at seen
  cases h : rows.find? (fun a => a.name == (path, name)) with
  | none => simp [h] at seen
  | some a =>
    have eq := List.find?_some h
    rw [beq_iff_eq] at eq
    have kept := published unique (add (List.mem_of_find?_eq_some h))
    rw [eq] at kept
    rw [h] at seen
    exact kept.trans seen

private theorem unchanged (typed : HasType k ks ts e t)
    (keeps : ∀ i, i < ts.length → f i = i) : e.renameValue f = e := by
  have binder {n} {g : Nat → Nat} (h : ∀ i, i < n → g i = i) :
      ∀ i, i < n+1 → up g i = i := by
    intro i hi
    cases i with
    | zero => rfl
    | succ i => exact congrArg Nat.succ (h i (Nat.lt_of_succ_lt_succ hi))
  induction typed generalizing f with
  | var found => exact congrArg Term.var (keeps _ (List.getElem?_eq_some_iff.mp found).choose)
  | unit => rfl
  | pair _ _ l r | app _ _ l r => simp only [Term.renameValue, l keeps, r keeps]
  | lam _ _ body =>
    simp only [Term.renameValue]
    congr 1
    exact body (binder keeps)
  | letE _ _ rhs body =>
    simp only [Term.renameValue, rhs keeps]
    congr 1
    exact body (binder keeps)
  | tlam _ body => simp only [List.length_map] at body; simp only [Term.renameValue, body keeps]
  | tapp _ _ _ callee => simp only [Term.renameValue, callee keeps]

private theorem installed (rows : List Row) (ys : Layout)
    (ok : accepts k (types ys) (rows.map (Row.entry decode)) = true)
    (keeps : ∀ i, i < ys.length → f i = i) :
    after ys (block decode rows).code = rows.reverse.map (Row.slot decode) ++ ys ∧
    move f (block decode rows).code = rows.map (Row.entry decode) := by
  induction rows generalizing ys f with
  | nil => exact ⟨rfl,rfl⟩
  | cons r rows ih =>
    simp only [List.map_cons, accepts, Bool.and_eq_true, decide_eq_true_eq] at ok
    have same := unchanged (infer_sound _ ok.1.2) (f := f) (by simpa [types] using keeps)
    have next := ih (r.slot decode :: ys) ok.2 (f := up f) (by
      intro i hi
      cases i with
      | zero => rfl
      | succ i => exact congrArg Nat.succ (keeps i (Nat.lt_of_succ_lt_succ hi)))
    simp only [block, after, List.map_cons, List.foldl_cons, move, List.reverse_cons,
      List.map_append, List.map_nil, List.append_assoc, List.cons_append, List.nil_append, same]
    exact ⟨next.1, congrArg (List.cons _) next.2⟩

/-- The resolved occurrence reaches this definition after moving it to
    the linker layout, even if a different export has the same type. -/
theorem supplied {rows : List Row} {r : Row}
    (identities : (rows.map fun a => a.declaration.identity).Nodup)
    (member : r ∈ rows)
    (ok : accepts k [] (rows.map (Row.entry decode)) = true)
    (built : importSlots decode (world rows) env c sites = some needs)
    (atSite : sites[i]? = some site)
    (hit : Header.resolve (world rows) env site.1 c site.2 =
      some (.imported r.name.1 r.name.2 r.declaration)) :
    let us := [block decode rows]
    (assemble [] us).reverse[locate needs (available [] us) i]? = some (r.entry decode) := by
  have slot : needs[i]? = some (r.slot decode) := slotAt built atSite hit
  have parts := installed rows [] (k := k) (decode := decode) ok
    (f := locate [] []) (by simp)
  have present : r.slot decode ∈ rows.reverse.map (Row.slot decode) :=
    List.mem_map_of_mem (List.mem_reverse.mpr member)
  have empty : (block decode rows).needs = [] := rfl
  simp only [assemble, available, List.foldl_cons, List.foldl_nil, empty, parts.1, parts.2,
    List.append_nil, locate, slot, ← List.map_reverse]
  have found := List.idxOf_lt_length_iff.mpr present
  have atIndex := List.getElem_idxOf found
  rw [List.getElem_map] at atIndex
  have chosen := only identities (List.mem_reverse.mp (List.getElem_mem _)) member
    (congrArg Prod.fst atIndex)
  rw [List.getElem?_map, List.getElem?_eq_getElem (by simpa using found), chosen]
  rfl

private theorem originOf {w : Header.World}
    (hit : Header.resolve w env locals c u = some (.imported p n d)) :
    w p n = some d := by
  have item (q : Header.Path) (m : Nat)
      (used : (Header.fetch w c q m).map (Header.Resolved.imported q m) = some (Header.Resolved.imported p n d)) :
      w p n = some d := by
    obtain ⟨a, read, same⟩ := Option.map_eq_some_iff.mp used
    cases same
    exact ((Header.imported _ _ _ _ _).mp read).1
  cases u with
  | bare name =>
    cases h : locals name with
    | some i => simp [Header.resolve, h] at hit
    | none =>
      cases k : Header.find name env with
      | none => simp [Header.resolve, h, k] at hit
      | some o =>
        cases o <;> simp only [Header.resolve, h, k] at hit
        all_goals first | exact item _ _ hit | cases hit
  | member alias name =>
    cases k : Header.find alias env with
    | none => simp [Header.resolve, k] at hit
    | some o =>
      cases o <;> simp only [Header.resolve, k] at hit
      all_goals first | exact item _ _ hit | cases hit

/-- Resolve the owner from a successful source lookup. The linker
    places that owner's checked body at the consumer's chosen slot. -/
theorem delivered {rows : List Row}
    (identities : (rows.map fun a => a.declaration.identity).Nodup)
    (ok : accepts k [] (rows.map (Row.entry decode)) = true)
    (built : importSlots decode (world rows) env c sites = some needs)
    (atSite : sites[i]? = some site)
    (hit : Header.resolve (world rows) env site.1 c site.2 = some (.imported p n d)) :
    ∃ r ∈ rows, r.name = (p,n) ∧ r.declaration = d ∧
      (assemble [] [block decode rows]).reverse[
        locate needs (available [] [block decode rows]) i]? = some (r.entry decode) := by
  have selected := originOf hit
  unfold world at selected
  obtain ⟨r, found, rfl⟩ := Option.map_eq_some_iff.mp selected
  have member := List.mem_of_find?_eq_some found
  have eq := List.find?_some found
  rw [beq_iff_eq] at eq
  refine ⟨r, member, eq, rfl, supplied identities member ok built atSite ?_⟩
  rw [eq]
  exact hit

end Kio.Prime.Normalization.Modules.Providers

import KioSurface.BackendSignatures
import KioSurface.BackendFiles

namespace Kio.Backend.Delivery

open Body Files Signatures
open Package (readKey render)
open Typed.Erasure (Subst)

variable {P Q S H E A B : Type}

/-- Each file can contain either or both kinds of entries. Interpret
    names only after resolving the package, scope and public receiver. -/
structure Page (Q : Type) where
  signature : List (Nat × Signature)
  code : List (Nat × Code Q)

abbrev Plan (Q : Type) := List (Nat × Page Q)

def save (print : Nat → Page Q → Bytes) (pages : Plan Q) : Writes :=
  pages.map fun (k,p) => (k, print k p)

def load (parse : Nat → Bytes → Option (Page Q)) (disk : Nat → Option Bytes) (paths : List Nat) :=
  paths.filterMap fun k => (disk k).bind (parse k)

/-- The host reader must interpret the actual page. It can reject other
    byte sequences, and need not invert the printer on arbitrary inputs. -/
theorem restored {print : Nat → Page Q → Bytes} {parse : Nat → Bytes → Option (Page Q)}
    {pages : Plan Q} (unique : (pages.map Prod.fst).Nodup)
    (reads : ∀ k p, (k,p) ∈ pages → parse k (print k p) = some p)
    (order : (save print pages).Perm writes) :
    load parse (writeAll writes) (pages.map Prod.fst) = pages.map Prod.snd := by
  have keys : ((save print pages).map Prod.fst).Nodup := by
    simpa [save, Function.comp_def] using unique
  rw [← schedule _ _ keys order]
  have visit (xs : Plan Q) (sub : xs ⊆ pages) :
      load parse (writeAll (save print pages)) (xs.map Prod.fst) = xs.map Prod.snd := by
    induction xs with
    | nil => rfl
    | cons x xs ih =>
      obtain ⟨k,p⟩ := x
      have mem := sub (List.mem_cons_self ..)
      have hit : writeAll (save print pages) k = some (print k p) :=
        (written _ keys).mpr (List.mem_map.mpr ⟨_, mem, rfl⟩)
      have rest := ih (fun _ h => sub (List.mem_cons_of_mem _ h))
      simp only [load] at *
      simp [hit, reads k p mem, rest]
  exact visit _ (fun _ h => h)

/-- Page breaks and traversal can be different for the two readers. -/
structure LayoutOk (table : Nat → Option (Export P)) (tag : P → Q)
    (names : Entries) (ps : List (Page Q)) : Prop where
  declarations : ∃ ds, names.Perm ds ∧ ps.flatMap Page.signature = render table declare ds
  definitions : ∃ bs, names.Perm bs ∧ ps.flatMap Page.code = render table (compileBody tag) bs

abbrev Route := Nat × Nat → Nat

def block (route : Route) (names : Entries) (path : Nat) :=
  names.filter fun p => route p == path

def Covers (route : Route) (paths : List Nat) (names : Entries) :=
  ∀ p ∈ names, route p ∈ paths

theorem grouped (dest : Route) (names : Entries) (unique : paths.Nodup)
    (total : Covers dest paths names) :
    names.Perm (paths.flatMap (block dest names)) := by
  induction paths generalizing names with
  | nil =>
    cases names with
    | nil => exact .nil
    | cons head tail => exact absurd (total head (List.mem_cons_self ..)) (by simp)
  | cons k ks ih =>
    let rest := names.filter fun p => !(dest p == k)
    have remaining : Covers dest ks rest := by
      intro p hp
      obtain ⟨mem, ne⟩ := List.mem_filter.mp hp
      exact (List.mem_cons.mp (total _ mem)).resolve_left (by simpa using ne)
    have disjoint : ks.flatMap (block dest rest) = ks.flatMap (block dest names) := by
      simp only [List.flatMap_def]
      apply congrArg List.flatten
      apply List.map_congr_left
      intro j hj
      have diff : j ≠ k := fun eq => (List.nodup_cons.mp unique).1 (eq ▸ hj)
      simp only [block, rest, List.filter_filter]
      apply List.filter_congr
      intro p _
      by_cases e : dest p = j <;> simp [e,diff]
    rw [List.flatMap_cons, ← disjoint]
    have tail := ih rest (List.nodup_cons.mp unique).2 remaining
    exact (List.filter_append_perm (fun p => dest p == k) names).symm.trans (tail.append_left _)

def split (table : Nat → Option (Export P)) (tag : P → Q)
    (ds bs : Entries) (declaration body : Route) (paths : List Nat) : Plan Q :=
  paths.map fun k =>
    (k, ⟨render table declare (block declaration ds k),
      render table (compileBody tag) (block body bs k)⟩)

theorem partition {declaration body : Route} (table : Nat → Option (Export P)) (tag : P → Q)
    (left : names.Perm ds) (right : names.Perm bs) (unique : paths.Nodup)
    (a : Covers declaration paths ds) (b : Covers body paths bs) :
    LayoutOk table tag names ((split table tag ds bs declaration body paths).map Prod.snd) := by
  have cat {T : Type} (f : Export P → T) (xs : Entries) (r : Route) (ks : List Nat) :
      (ks.flatMap fun k => render table f (block r xs k)) =
        render table f (ks.flatMap (block r xs)) := by
    induction ks with
    | nil => rfl
    | cons k ks ih =>
      rw [List.flatMap_cons, List.flatMap_cons, ih]
      exact List.filterMap_append.symm
  constructor
  · refine ⟨_, left.trans (grouped _ _ unique a), ?_⟩
    simp only [split, List.flatMap_map]
    exact cat _ _ _ _
  · refine ⟨_, right.trans (grouped _ _ unique b), ?_⟩
    simp only [split, List.flatMap_map]
    exact cat _ _ _ _

def Delivered (key : Nat) (d : Export P) (ops : Operations P)
    (tag : P → Q) (ps : List (Page Q)) : Prop :=
  let sig := (d.parameters, d.result)
  let code := emit tag d.value
  readKey key (ps.flatMap Page.signature) = some sig ∧
  readKey key (ps.flatMap Page.code) = some code ∧
  ∀ (σ : Subst) (s : Source P S E A) (n : Native Q H E B)
    (heap : S → H → Prop) (r : Relation A B),
    Rules s n tag ops heap (instanceOf σ r) →
    ∀ e f, Matches r (specialize σ sig).1 e f →
      Agree heap (r (specialize σ sig).2) (eval s e d.value) (execute n f code)

theorem run {table : Nat → Option (Export P)} {tag : P → Q}
    {print : Nat → Page Q → Bytes} {parse : Nat → Bytes → Option (Page Q)} {pages : Plan Q}
    (layout : LayoutOk table tag names (pages.map Prod.snd))
    (consistent : References.Coherent names) (keyOf : (key, owner) ∈ names)
    (entry : table owner = some d) (typed : Checks ops d.parameters d.value d.result)
    (unique : (pages.map Prod.fst).Nodup)
    (reads : ∀ k p, (k,p) ∈ pages → parse k (print k p) = some p)
    (order : (save print pages).Perm writes) :
    Delivered (S:=S) (H:=H) (A:=A) (B:=B) (E:=E) key d ops tag
      (load parse (writeAll writes) (pages.map Prod.fst)) := by
  obtain ⟨ds, left, decl⟩ := layout.declarations
  obtain ⟨bs, right, impl⟩ := layout.definitions
  rw [restored unique reads order, Delivered, decl, impl]
  exact published table tag consistent keyOf entry typed left right

/-- A client can use the assigned key after any permitted scheduling
    of the files. The declaration and implementation may have different
    traversal orders, routing functions and native file formats. -/
theorem client {table : Nat → Option (Export P)} {tag : P → Q}
    {print : Nat → Page Q → Bytes} {parse : Nat → Bytes → Option (Page Q)}
    {declaration body : Route}
    (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (prior : References.Coherent (visible site env)) (room : Package.Room env rs)
    (req : request ∈ rs) (here : site request.owner = true)
    (entry : table request.owner = some d) (typed : Checks ops d.parameters d.value d.result)
    (left : (visible site (allocate o env rs).1).Perm ds)
    (right : (visible site (allocate o env rs).1).Perm bs)
    (unique : paths.Nodup) (a : Covers declaration paths ds) (b : Covers body paths bs)
    (reads : ∀ k p, (k,p) ∈ split table tag ds bs declaration body paths →
      parse k (print k p) = some p)
    (order : (save print (split table tag ds bs declaration body paths)).Perm writes) :
    ∃ key ∈ request.keys, key ∉ request.excluded ∧
      Delivered (S:=S) (H:=H) (A:=A) (B:=B) (E:=E) key d ops tag
        (load parse (writeAll writes) paths) := by
  obtain ⟨key, member, legal, hit, ok, _⟩ := Package.assign o site sound prior room req here
  have files : (split table tag ds bs declaration body paths).map Prod.fst = paths := by
    simp [split, Function.comp_def]
  refine ⟨key, member, legal, ?_⟩
  have proof := run (S:=S) (H:=H) (A:=A) (B:=B) (E:=E)
    (partition table tag left right unique a b) ok hit entry typed
    (by rw [files]; exact unique) reads order
  rwa [files] at proof

end Kio.Backend.Delivery

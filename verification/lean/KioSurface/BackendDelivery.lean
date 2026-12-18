import KioSurface.BackendSignatures
import KioSurface.BackendFiles
import KioSurface.BackendHistory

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

private theorem entry_of_lookup (env : Entries) (seen : resolve key env = some owner) :
    (key,owner) ∈ env := by
  induction env with
  | nil => contradiction
  | cons pair tail ih =>
    rcases pair with ⟨k,n⟩
    by_cases eq : key = k
    · simp [resolve, eq] at seen
      exact List.mem_cons.mpr (.inl (by simp [eq, seen]))
    · exact List.mem_cons_of_mem _ (ih (by simpa [resolve, eq] using seen))

private theorem absent {order : Entries} (table : Nat → Option A) (print : A → B)
    (missing : ∀ owner, (key, owner) ∈ order → table owner = none) :
    readKey key (render table print order) = none := by
  induction order with
  | nil => rfl
  | cons row more ih =>
    obtain ⟨k, owner⟩ := row
    have tail := ih (fun i mem => missing i (List.mem_cons_of_mem _ mem))
    cases hit : table owner with
    | none => simpa [render, hit] using tail
    | some d =>
      have different : key ≠ k := by
        intro eq
        subst k
        have bad := missing owner (List.mem_cons_self ..)
        rw [bad] at hit
        contradiction
      simpa [render, hit, readKey, different] using tail

private theorem read_export (table : Nat → Option A) (print : A → B)
    (consistent : References.Coherent names) (order : names.Perm rows) (key : Nat) :
    readKey key (render table print rows) =
      ((resolve key names).bind table).map print := by
  cases lookup : resolve key names with
  | none =>
    apply absent
    intro i mem
    have found := consistent key i (order.mem_iff.mpr mem)
    rw [lookup] at found
    contradiction
  | some owner =>
    cases entry : table owner with
    | none =>
      simp only [Option.bind_some, entry, Option.map_none]
      apply absent
      intro i mem
      cases Option.some.inj (lookup.symm.trans (consistent _ _ (order.mem_iff.mpr mem)))
      exact entry
    | some d =>
      simpa [entry] using Package.retrieve table print consistent order
        (entry_of_lookup _ lookup) entry

/-- Ask for any public key, even one that no longer occurs. The bytes
    selected at the package boundary either expose both parts of the
    current export or expose neither. -/
theorem lookup {table : Nat → Option (Export P)} {tag : P → Q}
    {print : Nat → Page Q → Bytes} {parse : Nat → Bytes → Option (Page Q)} {pages : Plan Q}
    (layout : LayoutOk table tag names (pages.map Prod.snd))
    (consistent : References.Coherent names)
    (unique : (pages.map Prod.fst).Nodup)
    (reads : ∀ k p, (k,p) ∈ pages → parse k (print k p) = some p)
    (order : (save print pages).Perm writes) (key : Nat) :
    let ps := load parse (writeAll writes) (pages.map Prod.fst)
    let entry := (resolve key names).bind table
    readKey key (ps.flatMap Page.signature) = entry.map declare ∧
    readKey key (ps.flatMap Page.code) = entry.map (compileBody tag) := by
  obtain ⟨ds, left, decl⟩ := layout.declarations
  obtain ⟨bs, right, impl⟩ := layout.definitions
  dsimp only
  rw [restored unique reads order, decl, impl]
  exact ⟨read_export _ _ consistent left _, read_export _ _ consistent right _⟩

private theorem renderedKeys {names : Entries} (table : Nat → Option A) (print : A → B)
    (order : names.Perm rows)
    (present : ∀ k i, (k,i) ∈ names → (table i).isSome) :
    (names.map Prod.fst).Perm ((render table print rows).map Prod.fst) := by
  refine (order.map Prod.fst).trans (List.Perm.of_eq ?_)
  have allRows := fun k i h => present k i (order.mem_iff.mpr h)
  clear order present
  induction rows with
  | nil => rfl
  | cons p rows ih =>
    obtain ⟨k,i⟩ := p
    obtain ⟨d,hit⟩ := Option.isSome_iff_exists.mp (allRows k i (List.mem_cons_self ..))
    have tail := ih fun j n h => allRows j n (List.mem_cons_of_mem _ h)
    simp [render, hit] at tail ⊢
    exact tail

private theorem uniqueKeys (consistent : References.Coherent names)
    (once : (names.map Prod.snd).Nodup) : (names.map Prod.fst).Nodup := by
  rw [List.Nodup, List.pairwise_map] at once ⊢
  refine once.imp_of_mem ?_
  intro a b left right different same
  have found := consistent a.1 a.2 left
  rw [same, consistent b.1 b.2 right] at found
  exact different (Option.some.inj found.symm)

/-- Visible exports have exactly one public signature and one body,
    even if they are enumerated in different orders. -/
theorem inventory {table : Nat → Option (Export P)} {tag : P → Q}
    (layout : LayoutOk table tag names ps)
    (consistent : References.Coherent names) (once : (names.map Prod.snd).Nodup)
    (present : ∀ k i, (k,i) ∈ names → (table i).isSome) :
    let keys := names.map Prod.fst
    keys.Nodup ∧ keys.Perm ((ps.flatMap Page.signature).map Prod.fst) ∧
      keys.Perm ((ps.flatMap Page.code).map Prod.fst) := by
  obtain ⟨ds, left, decl⟩ := layout.declarations
  obtain ⟨bs, right, impl⟩ := layout.definitions
  rw [decl, impl]
  exact ⟨uniqueKeys consistent once, renderedKeys _ _ left present, renderedKeys _ _ right present⟩

/-- A client keeps the key and signature it obtained earlier. Unrelated
    owners may be withdrawn. The surviving export can have a new body,
    which is the one whose execution must agree with the host call. -/
theorem recorded {table : Nat → Option (Export P)} {tag : P → Q}
    {print : Nat → Page Q → Bytes} {parse : Nat → Bytes → Option (Page Q)} {pages : Plan Q}
    (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (history changes : List History.Generation) (env later : Entries)
    (before : History.run o [] history = some env)
    (after : History.run o env changes = some later)
    (saved : (key,owner) ∈ visible site env)
    (live : History.continuous (visible site env) changes owner)
    (prior : Export P) (previous : List (Page Q))
    (publishedBefore : Delivered (S:=S) (H:=H) (A:=A) (B:=B) (E:=E) key prior ops tag previous)
    (entry : table owner = some d) (same : declare d = declare prior)
    (typed : Checks ops d.parameters d.value d.result)
    (layout : LayoutOk table tag (visible site later) (pages.map Prod.snd))
    (unique : (pages.map Prod.fst).Nodup)
    (reads : ∀ k p, (k,p) ∈ pages → parse k (print k p) = some p)
    (order : (save print pages).Perm writes) :
    let result := load parse (writeAll writes) (pages.map Prod.fst)
    readKey key (result.flatMap Page.signature) = readKey key (previous.flatMap Page.signature) ∧
    Delivered (S:=S) (H:=H) (A:=A) (B:=B) (E:=E) key d ops tag result := by
  have old := History.coherent_run o site sound history [] env
    (by simp [References.Coherent, visible]) before
  have new := History.coherent_run o site sound changes env later old after
  have lookup := History.stable o site sound env later changes key owner
    (old key owner saved) (live key saved) after
  have proof := run (S:=S) (H:=H) (A:=A) (B:=B) (E:=E)
    layout new (entry_of_lookup _ lookup) entry typed unique reads order
  refine ⟨?_, proof⟩
  exact proof.1.trans ((congrArg some same).trans publishedBefore.1.symm)

/-- Start with complete inventories, without selecting an already
    published method or assuming successful allocation. The same final
    table must deliver every visible export through one set of files. -/
theorem publish {table : Nat → Option (Export P)} {tag : P → Q}
    {print : Nat → Page Q → Bytes} {parse : Nat → Bytes → Option (Page Q)}
    (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (history : List History.Generation) (g : History.Generation)
    (past : ∀ c ∈ history, History.Supplied c) (now : History.Supplied g)
    (checked : ∀ r ∈ g.active, site r.owner = true →
      ∃ d, table r.owner = some d ∧ Checks ops d.parameters d.value d.result) :
    ∃ out, History.run o [] (history ++ [g]) = some out ∧
      (out.map Prod.snd).Perm (g.active.map Request.owner) ∧
      ∀ (pages : Plan Q) (writes : Files.Writes),
        LayoutOk table tag (visible site out) (pages.map Prod.snd) →
        (pages.map Prod.fst).Nodup →
        (∀ k p, (k,p) ∈ pages → parse k (print k p) = some p) →
        (save print pages).Perm writes →
        ∀ r ∈ g.active, site r.owner = true →
          ∃ key d, (key,r.owner) ∈ visible site out ∧ key ∉ r.excluded ∧
            table r.owner = some d ∧
            Delivered (S:=S) (H:=H) (A:=A) (B:=B) (E:=E) key d ops tag
              (load parse (writeAll writes) (pages.map Prod.fst)) := by
  obtain ⟨env, prior, valid⟩ := History.succeeds o history [] (by simp) past
  obtain ⟨out, ok, _⟩ := History.allocated o g env valid now
  have completed := History.extend o history g env out prior ok
  have exactSet := History.inventory o g env valid now.1
  rw [ok] at exactSet
  refine ⟨out, completed, by simpa using exactSet, ?_⟩
  intro pages writes layout unique reads order r mem here
  obtain ⟨key, hit, legal, _⟩ := History.lawful o g env out now.1 ok r mem
  have visibleKey : (key, r.owner) ∈ visible site out := List.mem_filter.mpr ⟨hit, here⟩
  have consistent := History.coherent_run o site sound _ [] out
    (by simp [References.Coherent, visible]) completed
  obtain ⟨d, entry, typed⟩ := checked r mem here
  exact ⟨key, d, visibleKey, legal, entry, run layout consistent visibleKey entry typed unique reads order⟩

end Kio.Backend.Delivery

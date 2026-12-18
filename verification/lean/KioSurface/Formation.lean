import KioSurface.BackendDelivery

namespace Kio.Backend.Formation

open Body
open Typed (Shape)
open Signatures (Operations Checks Arguments)

variable {P Q T : Type}

abbrev NativeOps (Q T : Type) := Q → List T → T → Prop

structure Layout (T : Type) where
  rep : Shape → T
  function : T → T → T
  sum : T → T → T
  arrow : ∀ a b, rep (.arrow a b) = function (rep a) (rep b)
  choice : ∀ a b, rep (.choice a b) = sum (rep a) (rep b)

variable (layout : Layout T) (dst : NativeOps Q T)

mutual
  def accepts (env : List T) : Code Q → T → Prop
    | .load i, t => env[i]? = some t
    | .save b, t => ∃ a u, t = layout.function a u ∧ accepts (a :: env) b u
    | .localBind x y, t => ∃ a, accepts env x a ∧ accepts (a :: env) y t
    | .discard x y, t => (∃ a, accepts env x a) ∧ accepts env y t
    | .branch x l r, t => ∃ a b, accepts env x (layout.sum a b) ∧
        accepts (a :: env) l t ∧ accepts (b :: env) r t
    | .invoke writes op, t =>
        ∃ ts, dst op ts t ∧ supplies env writes ts
  def supplies (env : List T) : Writes Q → List T → Prop
    | .done, ts => ts = []
    | .store _ _, [] => False
    | .store x rest, t :: ts => accepts env x t ∧ supplies env rest ts
end

variable {layout dst} {src : Operations P} {tag : P → Q}
def Resolves (layout : Layout T) (src : Operations P) (dst : NativeOps Q T) (tag : P → Q) :=
  ∀ p args t, src p args t → dst (tag p) (args.map layout.rep) (layout.rep t)

mutual
  theorem formed (keys : Resolves layout src dst tag) (ok : Checks src g e t) :
      accepts layout dst (g.map layout.rep) (emit tag e) (layout.rep t) := by
    cases ok with
    | arg h => simp [emit, accepts, List.getElem?_map, h]
    | closure h =>
      rw [emit, accepts]
      exact ⟨_, _, layout.arrow _ _, formed keys h⟩
    | localVar x y =>
      rw [emit, accepts]
      exact ⟨_, formed keys x, formed keys y⟩
    | discard x y =>
      rw [emit, accepts]
      exact ⟨⟨_, formed keys x⟩, formed keys y⟩
    | branch x l r =>
      rw [emit, accepts]
      have test := formed keys x
      rw [layout.choice] at test
      exact ⟨_, _, test, formed keys l, formed keys r⟩
    | call found xs =>
      rw [emit, accepts]
      exact ⟨_, keys _ _ _ found, planned keys xs⟩
  theorem planned (keys : Resolves layout src dst tag) (ok : Arguments src g xs args) :
      supplies layout dst (g.map layout.rep) (plan tag xs) (args.map layout.rep) := by
    cases ok with
    | nil => simp [plan, supplies]
    | cons x xs =>
      rw [plan, List.map_cons, supplies]
      exact ⟨formed keys x, planned keys xs⟩
end

def arity : Writes Q → Nat
  | .done => 0
  | .store _ more => arity more + 1

theorem complete (ws : Writes Q) (ok : supplies layout dst env ws args) :
    arity ws = args.length := by
  cases ws with
  | done =>
    rw [supplies] at ok
    rw [ok]; rfl
  | store _ more =>
    cases args with
    | nil => exact False.elim ok
    | cons a rest =>
      rw [supplies] at ok
      rw [arity, complete more ok.2, List.length_cons]

open Delivery Files
open Package (readKey)
open Signatures (Export declare compileBody specialize)
open Typed.Erasure (Subst)

abbrev Program (P : Type) := Nat → Option (Export (P ⊕ Nat))

def calls (ops : Operations P) (table : Program P) : Operations (P ⊕ Nat)
  | .inl p, args, t => ops p args t
  | .inr owner, args, t => ∃ d σ, table owner = some d ∧ specialize σ (declare d) = (args, t)

def hosted (layout : Layout T) (dst : NativeOps Q T)
    (ps : List (Page (Q ⊕ Nat))) : NativeOps (Q ⊕ Nat) T
  | .inl q, args, t => dst q args t
  | .inr key, args, t => ∃ sig code σ,
      readKey key (ps.flatMap Page.signature) = some sig ∧
      readKey key (ps.flatMap Page.code) = some code ∧
      args = (specialize σ sig).1.map layout.rep ∧ t = layout.rep (specialize σ sig).2

def keyAt (owner : Nat) : Entries → Option Nat
  | [] => none
  | (key,i) :: rest => if owner = i then some key else keyAt owner rest

theorem inverse (unique : (names.map Prod.snd).Nodup)
    (mem : (key,i) ∈ names) : keyAt i names = some key := by
  induction names with
  | nil => contradiction
  | cons pair rest ih =>
    rcases pair with ⟨k,j⟩
    rw [List.mem_cons] at mem
    rcases mem with eq | tail
    · cases eq; simp [keyAt]
    · rw [List.map_cons, List.nodup_cons] at unique
      have other : i ≠ j := fun same => unique.1 (List.mem_map.mpr ⟨_, tail, same⟩)
      rw [keyAt, ite_eq_right other]
      exact ih unique.2 tail

/-- The request list and the source program describe the same owners
    in this scope. The language can hide declarations in other scopes. -/
def Exact (g : History.Generation) (site : Nat → Bool) (table : Program P) :=
  ∀ i, (∃ d, table i = some d) ↔ site i = true ∧ i ∈ g.active.map Request.owner

structure Assigned (g : History.Generation) (site : Nat → Bool)
    (table : Program P) (names : Entries) : Prop where
  coherent : References.Coherent names
  once : (names.map Prod.snd).Nodup
  present : ∀ k i, (k,i) ∈ names → (table i).isSome
  legal : ∀ r ∈ g.active, site r.owner = true →
    ∃ k, keyAt r.owner names = some k ∧ (k,r.owner) ∈ names ∧ k ∉ r.excluded
  covers : ∀ fallback i d, table i = some d → ((keyAt i names).getD fallback,i) ∈ names

theorem assign {table : Program P} (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (history : List History.Generation) (g : History.Generation)
    (past : ∀ c ∈ history, History.Supplied c) (now : History.Supplied g)
    (domain : Exact g site table) :
    ∃ out, History.run o [] (history ++ [g]) = some out ∧
      Assigned g site table (visible site out) := by
  obtain ⟨env, prior, valid⟩ := History.succeeds o history [] (by simp) past
  obtain ⟨out, ok, distinct⟩ := History.allocated o g env valid now
  have completed := History.extend o history g env out prior ok
  have unique : ((visible site out).map Prod.snd).Nodup :=
    distinct.sublist (List.filter_sublist.map _)
  have legal : ∀ r ∈ g.active, site r.owner = true →
      ∃ k, keyAt r.owner (visible site out) = some k ∧
        (k,r.owner) ∈ visible site out ∧ k ∉ r.excluded := by
    intro r mem here
    obtain ⟨k,hit,allowed,_⟩ := History.lawful o g env out now.1 ok r mem
    have found : (k,r.owner) ∈ visible site out := List.mem_filter.mpr ⟨hit, here⟩
    exact ⟨k, inverse unique found, found, allowed⟩
  refine ⟨out, completed, History.coherent_run o site sound _ [] out
    (by simp [References.Coherent, visible]) completed, unique, ?_, legal, ?_⟩
  · intro k i hit
    obtain ⟨mem,here⟩ := List.mem_filter.mp hit
    have slots := History.inventory o g env valid now.1
    rw [ok] at slots
    simp only [List.map_nil, List.append_nil] at slots
    obtain ⟨d,h⟩ := (domain i).mpr ⟨here, slots.mem_iff.mp (List.mem_map_of_mem mem)⟩
    simp [h]
  · intro _ i d entry
    obtain ⟨here,used⟩ := (domain i).mp ⟨d,entry⟩
    obtain ⟨r,mem,rfl⟩ := List.mem_map.mp used
    obtain ⟨k,key,hit,_⟩ := legal r mem here
    rw [key]
    exact hit

theorem linked {table : Program P}
    {print : Nat → Page (Q ⊕ Nat) → Bytes} {parse : Nat → Bytes → Option (Page (Q ⊕ Nat))}
    {declaration implementation : Route}
    (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (history : List History.Generation) (g : History.Generation)
    (past : ∀ c ∈ history, History.Supplied c) (now : History.Supplied g)
    (domain : Exact g site table)
    (primitives : Resolves layout src dst tag)
    (typed : ∀ i d, table i = some d → Checks (calls src table) d.parameters d.value d.result) :
    ∃ out, History.run o [] (history ++ [g]) = some out ∧
    (∀ r ∈ g.active, site r.owner = true →
      ∃ k, keyAt r.owner (visible site out) = some k ∧ (k,r.owner) ∈ visible site out ∧
        k ∉ r.excluded) ∧
    let names := visible site out
    ∀ fallback,
    let keyOf := fun i => (keyAt i names).getD fallback
    ∀ ds bs paths, names.Perm ds → names.Perm bs → paths.Nodup →
    Covers declaration paths ds → Covers implementation paths bs → ∀ writes,
    let pages := Delivery.split table (Sum.map tag keyOf) ds bs declaration implementation paths
    (∀ k p, (k,p) ∈ pages → parse k (print k p) = some p) →
    (save print pages).Perm writes →
    let ps := Delivery.load parse (writeAll writes) paths
    (names.map Prod.fst).Nodup ∧
    (names.map Prod.fst).Perm ((ps.flatMap Page.signature).map Prod.fst) ∧
    (names.map Prod.fst).Perm ((ps.flatMap Page.code).map Prod.fst) ∧
    ∀ i d, table i = some d →
      ∃ sig code, readKey (keyOf i) (ps.flatMap Page.signature) = some sig ∧
        readKey (keyOf i) (ps.flatMap Page.code) = some code ∧
        sig = declare d ∧ code = compileBody (Sum.map tag keyOf) d ∧
        accepts layout (hosted layout dst ps) (sig.1.map layout.rep) code (layout.rep sig.2) ∧
        ∀ S H A B E : Type, Delivered (S:=S) (H:=H) (A:=A) (B:=B) (E:=E)
          (keyOf i) d (calls src table) (Sum.map tag keyOf) ps := by
  obtain ⟨out, completed, assigned⟩ := assign o site sound history g past now domain
  refine ⟨out, completed, assigned.legal, ?_⟩
  intro names fallback keyOf ds bs paths left right unique a b writes pages reads order ps
  have consistent := assigned.coherent
  have keys := assigned.covers fallback
  have placed := Delivery.partition table (Sum.map tag keyOf) left right unique a b
  have files : (pages.map Prod.fst) = paths := by simp [pages, Delivery.split, Function.comp_def]
  have distinct : (pages.map Prod.fst).Nodup := by rwa [files]
  have exactSet := Delivery.inventory placed consistent assigned.once assigned.present
  have read := Delivery.restored distinct reads order
  rw [files] at read
  rw [← read] at exactSet
  refine ⟨exactSet.1, exactSet.2.1, exactSet.2.2, ?_⟩
  have found : ∀ i d, table i = some d →
      readKey (keyOf i) (ps.flatMap Page.signature) = some (declare d) ∧
      readKey (keyOf i) (ps.flatMap Page.code) = some (compileBody (Sum.map tag keyOf) d) := by
    intro i d entry
    have key := consistent _ _ (keys i d entry)
    have hit := Delivery.lookup (pages := pages) placed consistent distinct reads order (keyOf i)
    dsimp only at hit
    rw [files, key] at hit
    simpa [ps, entry] using hit
  have routed : Resolves layout (calls src table) (hosted layout dst ps) (Sum.map tag keyOf) := by
    intro p args t ok
    cases p with
    | inl p => exact primitives p args t ok
    | inr owner =>
      obtain ⟨d, σ, entry, eq⟩ := ok
      obtain ⟨decl, impl⟩ := found _ _ entry
      exact ⟨_, _, σ, decl, impl, by rw [eq], by rw [eq]⟩
  intro i d entry
  obtain ⟨decl, impl⟩ := found i d entry
  refine ⟨_, _, decl, impl, rfl, rfl, formed routed (typed _ _ entry), ?_⟩
  intro S H A B E
  have execution := Delivery.run (S:=S) (H:=H) (A:=A) (B:=B) (E:=E) placed consistent
    (keys _ _ entry) entry (typed _ _ entry) distinct reads order
  rwa [files] at execution

end Kio.Backend.Formation

import KioSurface.BackendReferences
import KioSurface.BackendErasure
import KioSurface.BackendBody

namespace Kio.Backend.Package

open References

/-- Both the declaration writer and the implementation writer can
    visit the surviving owners in their own order. -/
def render (table : Nat → Option A) (print : A → B) (names : Entries) :=
  names.filterMap fun p => (table p.2).map fun x => (p.1, print x)

def readKey (k : Nat) : List (Nat × A) → Option A
  | [] => none
  | (key, value) :: rest => if k = key then some value else readKey k rest

private theorem atKey {xs : List (Nat × A)} (hit : (k, x) ∈ xs)
    (unique : ∀ y, (k, y) ∈ xs → y = x) : readKey k xs = some x := by
  induction xs with
  | nil => contradiction
  | cons p ps ih =>
    rcases p with ⟨head, y⟩
    by_cases eq : k = head
    · subst head
      simp only [readKey, ↓reduceIte, unique y (List.mem_cons_self ..)]
    · simp only [List.mem_cons, Prod.mk.injEq, eq, false_and, false_or] at hit
      rw [readKey, ite_eq_right eq]
      exact ih hit (fun _ h => unique _ (List.mem_cons_of_mem _ h))

theorem retrieve (table : Nat → Option A) (print : A → B)
    (consistent : Coherent names) (order : names.Perm rows)
    (hasName : (key, owner) ∈ names) (entry : table owner = some x) :
    readKey key (render table print rows) = some (print x) := by
  apply atKey
  · exact List.mem_filterMap.mpr ⟨(key,owner), order.mem_iff.mp hasName, by simp [entry]⟩
  intro y mem
  obtain ⟨⟨k,o⟩, present, p⟩ := List.mem_filterMap.mp mem
  cases hit : table o with
  | none => simp [hit] at p
  | some z =>
    simp only [hit, Option.map_some, Option.some.injEq, Prod.mk.injEq] at p
    obtain ⟨rfl,rfl⟩ := p
    have eq := (consistent _ _ (order.mem_iff.mpr present)).symm.trans
      (consistent _ _ hasName)
    cases Option.some.inj eq
    cases Option.some.inj (hit.symm.trans entry)
    rfl

/-- A rendered declaration and a separately rendered definition agree
    on the originating entry in every extension retaining that entry. -/
theorem pair (decl : A → B) (impl : A → C) (table : Nat → Option A)
    (consistent : Coherent names) (hasName : (key, owner) ∈ names)
    (entry : table owner = some x)
    (left : names.Perm ds) (right : names.Perm bs) :
    readKey key (render table decl ds) = some (decl x) ∧
    readKey key (render table impl bs) = some (impl x) :=
  ⟨retrieve table decl consistent left hasName entry,
   retrieve table impl consistent right hasName entry⟩

def Room (env : Entries) (rs : List Request) :=
  ∀ r ∈ rs, ∃ ks : List Nat, ks ⊆ r.keys ∧ ks.Nodup ∧
    r.excluded.length + env.length + rs.length ≤ ks.length

theorem assign (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (prior : Coherent (visible site env)) (room : Room env rs)
    (req : r ∈ rs) (here : site r.owner = true) :
    let now := visible site (allocate o env rs).1
    ∃ key ∈ r.keys, key ∉ r.excluded ∧ (key,r.owner) ∈ now ∧
       Coherent now ∧ Extends (visible site env) now := by
  have facts := epoch_correct o site sound env rs
  rcases facts.covers r req with ⟨key, inList, legal, found, _⟩ | missing
  · exact ⟨key, inList, legal, List.mem_filter.mpr ⟨found, here⟩,
           coherent o site sound env rs prior, facts.lookup⟩
  · simp [enough_names o env rs room] at missing

open Typed Typed.Erasure

structure Export where
  input : Shape
  output : Shape
  body : Typed.Expr input output

def declare (d : Export) := Shape.arrow d.input d.output
def compileBody (d : Export) := lower d.body

theorem checked (entries : Nat → Option Export)
    (consistent : Coherent names) (keyOf : (key, owner) ∈ names)
    (entry : entries owner = some d)
    (left : names.Perm ds) (right : names.Perm bs) :
    ∃ signature code,
      readKey key (render entries declare ds) = some signature ∧
      readKey key (render entries compileBody bs) = some code ∧
      verify d.body signature code = true := by
  obtain ⟨a,b⟩ := pair declare compileBody entries consistent keyOf entry left right
  exact ⟨_,_,a,b,by simp [verify, declare, compileBody]⟩

theorem retained (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (prior : Coherent (visible site env)) (rs : List Request)
    (name : (key,owner) ∈ visible site env) :
    let now := visible site (allocate o env rs).1
    (key,owner) ∈ now ∧ Coherent now := by
  obtain ⟨hit, here⟩ := List.mem_filter.mp name
  exact ⟨List.mem_filter.mpr ⟨(epoch_correct o site sound env rs).keeps hit, here⟩,
    coherent o site sound env rs prior⟩

theorem client (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (prior : Coherent (visible site env)) (room : Room env rs)
    (req : request ∈ rs) (here : site request.owner = true)
    (table : Nat → Option Export) (entry : table request.owner = some d) :
    let now := visible site (allocate o env rs).1
    ∃ key ∈ request.keys, key ∉ request.excluded ∧
      ∀ ds bs, now.Perm ds → now.Perm bs →
      ∃ signature code,
        readKey key (render table declare ds) = some signature ∧
        readKey key (render table compileBody bs) = some code ∧
        ∀ (V : Type) (h : Host V) (ρ : Types) (r : Params ρ V) (σ : Subst),
          subst σ signature = .arrow (subst σ d.input) (subst σ d.output) ∧
          ∀ (x : Value (actual ρ σ) d.input) v,
            Represents h r (subst σ d.input) (cast (layout ρ σ d.input) x) v →
            ∃ w, Runs h code v w ∧ Represents h r (subst σ d.output)
              (cast (layout ρ σ d.output) (source (actual ρ σ) d.body x)) w ∧
              ∀ other, Runs h code v other → other = w := by
  obtain ⟨k, requested, legal, keyOf, ok, _⟩ := assign o site sound prior room req here
  refine ⟨k, requested, legal, ?_⟩
  intro ds bs left right
  obtain ⟨sig,code,decl,impl,valid⟩ := checked table ok keyOf entry left right
  exact ⟨sig,code,decl,impl,fun _ h _ r σ => published valid h r σ⟩

/-- The same lookup applies to effectful bodies. Related primitive and
    closure operations then preserve the trace, heap and outcome. -/
theorem call {s : Body.Source P S E A} {n : Body.Native Q H E B}
    (table : Nat → Option (Body.Expr P)) (tag : P → Q)
    (consistent : Coherent names) (keyOf : (key, owner) ∈ names)
    (entry : table owner = some d) (order : names.Perm bs)
    (ok : Body.Local s n tag heap r) (args : Body.Aligned r e f) :
    ∃ c, readKey key (render table (Body.emit tag) bs) = some c ∧
      Body.Agree heap r (Body.eval s e d) (Body.execute n f c) :=
  ⟨_, retrieve table _ consistent order keyOf entry, Body.body ok d args⟩

end Kio.Backend.Package

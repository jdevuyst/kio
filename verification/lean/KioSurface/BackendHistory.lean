import KioSurface.BackendFamilies
import KioSurface.BackendReferences

namespace Kio.Backend.History

/-- A complete inventory in priority order. A source withdrawn and
    reintroduced within this generation loses its previous allocation. -/
structure Generation where
  active : List Request
  renewed : List Nat

def keep (g : Generation) (p : Nat × Nat) : Bool :=
  !g.renewed.contains p.2 &&
    g.active.any fun r => r.owner == p.2 && !r.excluded.contains p.1

def survivors (g : Generation) (env : Entries) := env.filter (keep g)

def incoming (g : Generation) (env : Entries) :=
  let saved := survivors g env
  g.active.filter fun r => !(saved.any fun p => p.2 == r.owner)

def advance (o : Overlap) (g : Generation) (env : Entries) :=
  allocate o (survivors g env) (incoming g env)

def run (o : Overlap) : Entries → List Generation → Option Entries
  | env, [] => some env
  | env, g :: gs =>
    match advance o g env with
    | (out, []) => run o out gs
    | _ => none

theorem retained (g : Generation) (env : Entries) (k n : Nat) :
    (k, n) ∈ survivors g env ↔ (k, n) ∈ env ∧ n ∉ g.renewed ∧
      ∃ r ∈ g.active, r.owner = n ∧ k ∉ r.excluded := by
  simp [survivors, keep]

theorem request (g : Generation) (env : Entries) (r : Request) :
    r ∈ incoming g env ↔ r ∈ g.active ∧ ∀ k, (k, r.owner) ∉ survivors g env := by
  simp [incoming]
  intro _
  constructor
  · exact fun h k mem => h k r.owner mem rfl
  · rintro h k _ mem rfl
    exact h k mem

/-- Old entries other than the resolved one may disappear, even
    entries that share its key but are inapplicable at the site. -/
theorem filter_lookup (site : Nat → Bool) (f : Nat × Nat → Bool)
    (env : Entries) (k n : Nat)
    (seen : resolve k (visible site env) = some n) (still : f (k, n) = true) :
    resolve k (visible site (env.filter f)) = some n := by
  induction env with
  | nil => simp [visible, resolve] at seen
  | cons p rest ih =>
    rcases p with ⟨a, b⟩
    cases localSite : site b with
    | false =>
      simp [visible, localSite] at seen
      cases first : f (a,b) <;> simpa [first, visible, localSite] using ih seen
    | true =>
      by_cases matchesKey : k = a
      · subst a
        simp [visible, localSite, resolve] at seen
        subst b
        simp [visible, localSite, resolve, still]
      · simp [visible, localSite, resolve, matchesKey] at seen
        cases first : f (a,b) <;> simpa [first, visible, localSite, resolve, matchesKey] using ih seen

/-- A legal continuous assignment survives every successful generation,
    including the provisional inventory after the last sealed signature. -/
theorem stable (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env out : Entries) (gs : List Generation) (k n : Nat)
    (seen : resolve k (visible site env) = some n)
    (live : ∀ g ∈ gs, n ∉ g.renewed ∧ ∃ r ∈ g.active, r.owner = n ∧ k ∉ r.excluded)
    (ok : run o env gs = some out) :
    resolve k (visible site out) = some n := by
  induction gs generalizing env with
  | nil => simp [run] at ok; subst out; exact seen
  | cons g gs ih =>
    have stays : keep g (k,n) = true := by
      simpa [keep] using live g (List.mem_cons_self ..)
    have saved := filter_lookup site _ env k n seen stays
    have next := (epoch_correct o site sound (survivors g env) (incoming g env)).lookup k n saved
    cases h : advance o g env with
    | mk ys failed =>
      cases failed with
      | cons => simp [run, h] at ok
      | nil =>
        simp only [run, h] at ok
        change resolve k (visible site (advance o g env).1) = some n at next
        rw [h] at next
        exact ih ys next (fun _ m => live _ (List.mem_cons_of_mem _ m)) ok

theorem renewal (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (g : Generation) (env out : Entries) (r : Request)
    (active : r ∈ g.active) (fresh : r.owner ∈ g.renewed)
    (ok : advance o g env = (out, [])) :
    Found site out r r.keys := by
  have needed : r ∈ incoming g env := by
    rw [request]
    exact ⟨active, fun k h => ((retained g env k r.owner).mp h).2.1 fresh⟩
  have result := (epoch_correct o site sound (survivors g env) (incoming g env)).covers r needed
  unfold advance at ok
  simpa [ok] using result

open References

/-- Replaying from the empty record always yields a table where every
    visible declaration can be recovered by looking up its native key. -/
theorem coherent_run (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (gs : List Generation) (env out : Entries)
    (initial : Coherent (visible site env)) (ok : run o env gs = some out) :
    Coherent (visible site out) := by
  induction gs generalizing env with
  | nil => simp [run] at ok; subst out; exact initial
  | cons g gs ih =>
    have saved : Coherent (visible site (survivors g env)) := by
      intro k n mem
      obtain ⟨past, here⟩ := List.mem_filter.mp mem
      obtain ⟨original, still⟩ := List.mem_filter.mp past
      exact filter_lookup site (keep g) env k n
        (initial k n (List.mem_filter.mpr ⟨original, here⟩)) still
    have next := coherent o site sound _ (incoming g env) saved
    change Coherent (visible site (advance o g env).1) at next
    cases h : advance o g env with
    | mk ys failed =>
      cases failed with
      | cons => simp [run, h] at ok
      | nil =>
        rw [h] at next
        exact ih ys next (by simpa [run, h] using ok)

def continuous (env : Entries) (changes : List Generation) (n : Nat) : Prop :=
  ∀ k, (k,n) ∈ env → ∀ g ∈ changes,
    n ∉ g.renewed ∧ ∃ r ∈ g.active, r.owner = n ∧ k ∉ r.excluded

/-- A caller may outlive the withdrawal and replacement of unrelated
    exports. Only the owners used by the caller need to stay live. -/
theorem client (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (history changes : List Generation) (env later : Entries)
    (created : run o [] history = some env)
    (updated : run o env changes = some later)
    (out : Emit (visible site env) [] term text)
    (scope : Scoped (continuous (visible site env) changes) 0 term) :
    link (visible site env) [] text = some term ∧
    link (visible site later) [] text = some term := by
  have base := coherent_run o site sound history [] env (by simp [Coherent, visible]) created
  refine ⟨resolves base (fun _ _ h => h) out .nil (by simp), ?_⟩
  apply resolves_used _ _ out scope .nil (by simp)
  intro k n used mem
  exact stable o site sound env later changes k n (base k n mem) (used k mem) updated

theorem available_name (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (g : Generation) (env out : Entries)
    (ok : advance o g env = (out, [])) (r : Request) (active : r ∈ g.active)
    (here : site r.owner = true) :
    ∃ k, (k, r.owner) ∈ visible site out := by
  have facts := epoch_correct o site sound (survivors g env) (incoming g env)
  unfold advance at ok
  by_cases saved : ∃ k, (k,r.owner) ∈ survivors g env
  · obtain ⟨k, mem⟩ := saved
    have stays := facts.keeps mem
    rw [ok] at stays
    exact ⟨k, List.mem_filter.mpr ⟨stays, here⟩⟩
  · have need := (request g env r).mpr ⟨active, fun k h => saved ⟨k,h⟩⟩
    have found := facts.covers r need
    rw [ok] at found
    rcases found with ⟨k, _, _, mem, _⟩ | miss
    · exact ⟨k, List.mem_filter.mpr ⟨mem, here⟩⟩
    · contradiction

theorem extend (o : Overlap) (history : List Generation) (g : Generation)
    (env out : Entries) (prior : run o [] history = some env)
    (ok : advance o g env = (out, [])) : run o [] (history ++ [g]) = some out := by
  generalize h : ([] : Entries) = base at prior ⊢
  clear h
  induction history generalizing base with
  | nil => simp [run] at prior; subst base; simp [run, ok]
  | cons head tail ih =>
    simp only [run, List.cons_append] at prior ⊢
    split at prior
    · exact ih _ prior
    · contradiction

/-- Once allocation succeeds, every body scoped over this generation
    has a rendering. Its surviving uses can be checked on any later run. -/
theorem build (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (history : List Generation) (g : Generation) (env out : Entries)
    (prior : run o [] history = some env)
    (ok : advance o g env = (out, [])) (body : Source)
    (scope : Scoped (fun n => site n = true ∧ ∃ r ∈ g.active, r.owner = n) 0 body) :
    ∃ text, Emit (visible site out) [] body text ∧ link (visible site out) [] text = some body ∧
      ∀ (changes : List Generation) later, run o out changes = some later →
        Scoped (continuous (visible site out) changes) 0 body →
        link (visible site later) [] text = some body := by
  have cover : ∀ n, site n = true ∧ (∃ r ∈ g.active, r.owner = n) →
      ∃ k, (k, n) ∈ visible site out := by
    rintro _ ⟨here, r, active, rfl⟩
    exact available_name o site sound g env out ok r active here
  have created := extend o history g env out prior ok
  have table := coherent_run o site sound _ [] out (by simp [Coherent, visible]) created
  obtain ⟨text, emitted⟩ := render _ [] cover body scope
  refine ⟨text, emitted, resolves table (fun _ _ h => h) emitted .nil (by simp), ?_⟩
  intro changes later ran used
  exact (client o site sound _ changes out later created ran emitted used).2

/-- Key 1 now belongs to a new export, and a new global has the same key
    as a binder. Neither change invalidates the saved call through key 0. -/
example :
    let o : Overlap := fun _ _ => true
    let site := fun (_ : Nat) => true
    let g : Generation := ⟨[⟨10,0,[],[]⟩, ⟨11,1,[],[]⟩], []⟩
    let h : Generation := ⟨[⟨12,1,[],[]⟩, ⟨13,2,[],[]⟩, ⟨10,1,[],[]⟩], []⟩
    let env : Entries := [(1,11),(0,10)]
    let later : Entries := [(2,13),(1,12),(0,10)]
    let body := Source.lam (.call (.global 10) (.bound 0))
    let text := Native.lam 2 (.call (.ref 0) (.ref 2))
    run o [] [g] = some env ∧ run o env [h] = some later ∧
    ¬ Extends (visible site env) (visible site later) ∧
    link (visible site env) [] text = some body ∧
    link (visible site later) [] text = some body := by
  intro o site g h env later body text
  refine ⟨rfl, rfl, fun extendsTable => ?_, ?_⟩
  · have bad := extendsTable 1 11 rfl
    change some 12 = some 11 at bad
    contradiction
  · apply client o site (by intros; rfl) [g] [h] env later rfl rfl
    · exact .lam (by simp) (by decide) (.call (.global (by decide)) (.bound rfl))
    · simp [body, Scoped, continuous, h, env, site, visible]

end Kio.Backend.History

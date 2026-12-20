import KioSurface.BackendNames

namespace Kio.Backend

/-- Keys are already normalized for native lookup. Exclusions combine the
    scope's reserved keys and the keys forbidden to this declaration. -/
structure Request where
  owner : Nat
  preferred : Nat
  fallbacks : List Nat
  excluded : List Nat

abbrev Overlap := Nat → Nat → Bool
abbrev Candidates := Request → List Nat

def available (o : Overlap) (env : Entries) (r : Request) (k : Nat) : Bool :=
  !r.excluded.contains k && !busy o env k r.owner

def passNames (o : Overlap) (keys : Candidates) :
    Entries → List Request → Entries × List Request
  | env, [] => (env, [])
  | env, r :: rs =>
    match (keys r).find? (available o env r) with
    | some k => passNames o keys ((k, r.owner) :: env) rs
    | none =>
      let (out, missing) := passNames o keys env rs
      (out, r :: missing)

def allocate (o : Overlap) (env : Entries) (rs : List Request) :=
  let (preferred, retry) := passNames o (fun r => [r.preferred]) env rs
  passNames o Request.fallbacks preferred retry

def Found (site : Nat → Bool) (out : Entries) (r : Request) (keys : List Nat) :=
  ∃ k ∈ keys, k ∉ r.excluded ∧ (k, r.owner) ∈ out ∧
    (site r.owner = true → resolve k (visible site out) = some r.owner)

def Blocked (o : Overlap) (env : Entries) (r : Request) (keys : List Nat) :=
  ∀ k ∈ keys, available o env r k = false

private theorem blocked_later {o : Overlap} {r : Request} {xs : List Nat} {env out : Entries}
    (sub : env ⊆ out) (h : Blocked o env r xs) : Blocked o out r xs := by
  intro k hk
  specialize h k hk
  simp [available, busy] at h ⊢
  intro allowed
  obtain ⟨k2, id, mem, happens⟩ := h allowed
  exact ⟨k2, id, sub mem, happens⟩

structure PassFacts (o : Overlap) (site : Nat → Bool) (keys : Candidates)
    (env : Entries) (rs : List Request) (out : Entries) (missing : List Request) : Prop where
  keeps : env ⊆ out
  lookup : Extends (visible site env) (visible site out)
  size : out.length + missing.length = env.length + rs.length
  covers : ∀ r ∈ rs, Found site out r (keys r) ∨ r ∈ missing
  failure : ∀ r ∈ missing, r ∈ rs ∧ Blocked o out r (keys r)

theorem pass_correct (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (keys : Candidates) (env : Entries) (rs : List Request) :
    PassFacts o site keys env rs (passNames o keys env rs).1 (passNames o keys env rs).2 := by
  induction rs generalizing env with
  | nil =>
    simp only [passNames]
    exact ⟨fun _ h => h, fun _ _ h => h, rfl, by simp, by simp⟩
  | cons r rs ih =>
    cases choice : (keys r).find? (available o env r) with
    | none =>
      have tail := ih env
      have exhausted : Blocked o env r (keys r) := by
        simpa [Blocked] using List.find?_eq_none.mp choice
      simp only [passNames, choice]
      refine ⟨tail.keeps, tail.lookup, ?_, ?_, ?_⟩
      · simp only [List.length_cons]; have := tail.size; omega
      · intro a ha
        rcases List.mem_cons.mp ha with eq | mem
        · exact .inr (List.mem_cons.mpr (.inl eq))
        · exact (tail.covers a mem).imp_right (List.mem_cons_of_mem _)
      · intro a ha
        rcases List.mem_cons.mp ha with rfl | mem
        · exact ⟨List.mem_cons_self .., blocked_later tail.keeps exhausted⟩
        · exact ⟨List.mem_cons_of_mem _ (tail.failure a mem).1, (tail.failure a mem).2⟩
    | some k =>
      have tail := ih ((k, r.owner) :: env)
      have free := List.find?_some choice
      simp [available] at free
      have step := project_reservation o site sound env k r.owner free.2
      simp only [passNames, choice]
      refine ⟨fun _ h => tail.keeps (List.mem_cons_of_mem _ h), ?_, ?_, ?_, ?_⟩
      · intro q n h
        apply tail.lookup q n
        cases present : site r.owner with
        | true =>
          simp only [present, ite_true] at step
          exact (reservation _ _ _ _ step).1 q n h
        | false => simp only [present, Bool.false_eq_true, ite_false] at step; rwa [step]
      · simpa only [List.length_cons, Nat.add_assoc, Nat.add_comm, Nat.add_left_comm] using tail.size
      · intro a ha
        rcases List.mem_cons.mp ha with eq | mem
        · subst a
          left
          refine ⟨k, List.mem_of_find?_eq_some choice, free.1, tail.keeps (List.mem_cons_self ..), ?_⟩
          intro present
          apply tail.lookup
          simp [visible, present, resolve]
        · exact tail.covers a mem
      · intro a ha
        exact ⟨List.mem_cons_of_mem _ (tail.failure a ha).1, (tail.failure a ha).2⟩

def Request.keys (r : Request) := r.preferred :: r.fallbacks

/-- An available preferred key belongs to its first direct claimant, even
    when an earlier request could use that key as a fallback. -/
theorem preferred_lookup (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (before after : List Request) (r : Request)
    (here : site r.owner = true) (free : available o env r r.preferred = true)
    (first : ∀ a ∈ before, a.preferred ≠ r.preferred) :
    resolve r.preferred (visible site (allocate o env (before ++ r :: after)).1) =
      some r.owner := by
  unfold allocate
  apply (pass_correct o site sound Request.fallbacks _ _).lookup
  induction before generalizing env with
  | nil =>
    simp only [List.nil_append, passNames, List.find?_cons, free]
    apply (pass_correct o site sound (fun a => [a.preferred]) _ after).lookup
    simp [visible, here, resolve]
  | cons a tail ih =>
    have rest : ∀ b ∈ tail, b.preferred ≠ r.preferred :=
      fun b hb => first b (List.mem_cons_of_mem _ hb)
    have distinct := first a (List.mem_cons_self ..)
    cases ok : available o env a a.preferred with
    | false =>
      simp [passNames, ok]
      exact ih env free rest
    | true =>
      simp [passNames, ok]
      apply ih _ _ rest
      simpa [available, busy, distinct] using free

/-- A complete generation, including owners that could not be allocated.
    Earlier preferred names and fallbacks are among the initial entries. -/
theorem epoch_correct (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (rs : List Request) :
    PassFacts o site Request.keys env rs (allocate o env rs).1 (allocate o env rs).2 := by
  let first := passNames o (fun r => [r.preferred]) env rs
  have pref : PassFacts o site (fun r => [r.preferred]) env rs first.1 first.2 :=
    pass_correct o site sound _ _ _
  have fall := pass_correct o site sound Request.fallbacks first.1 first.2
  refine ⟨fun _ h => fall.keeps (pref.keeps h), fun k n h => fall.lookup k n (pref.lookup k n h),
    fall.size.trans pref.size, ?_, ?_⟩
  · intro r hr
    rcases pref.covers r hr with ⟨k, hk, allowed, added, lookup⟩ | retry
    · left
      have eq : k = r.preferred := List.mem_singleton.mp hk
      exact ⟨k, List.mem_cons.mpr (.inl eq), allowed, fall.keeps added,
             fun here => fall.lookup k _ (lookup here)⟩
    · rcases fall.covers r retry with ⟨k, hk, allowed, added, lookup⟩ | failed
      · exact .inl ⟨k, List.mem_cons_of_mem _ hk, allowed, added, lookup⟩
      · exact .inr failed
  · intro r failed
    obtain ⟨retry, rest⟩ := fall.failure r failed
    obtain ⟨requested, head⟩ := pref.failure r retry
    refine ⟨requested, ?_⟩
    intro k hk
    rcases List.mem_cons.mp hk with eq | mem
    · exact blocked_later fall.keeps head k (List.mem_singleton.mpr eq)
    · exact rest k mem

/-- A failed request needs an exclusion or an actual competing owner for
    every key. Counting disjoint owners here only weakens the bound. -/
theorem blocked_bound (o : Overlap) (r : Request) (out : Entries) (keys : List Nat)
    (fail : Blocked o out r keys) (distinct : List Nat)
    (sub : distinct ⊆ keys) (unique : distinct.Nodup) :
    distinct.length ≤ r.excluded.length + out.length := by
  have h : distinct ⊆ r.excluded ++ out.map Prod.fst := by
    intro k hk
    have invalid := fail k (sub hk)
    simp [available, busy] at invalid
    by_cases denied : k ∈ r.excluded
    · exact List.mem_append.mpr (.inl denied)
    · obtain ⟨key, id, mem, eq, _⟩ := invalid denied
      exact List.mem_append.mpr (.inr (List.mem_map.mpr ⟨(key, id), mem, eq⟩))
  simpa using unique.length_le_of_subset h

/-- If each request supplies enough distinct native keys, no request can
    fail. Count the current request too since failure leaves at least one
    fewer assigned key than the number of available slots. -/
theorem enough_names (o : Overlap) (env : Entries) (rs : List Request)
    (supply : ∀ r ∈ rs, ∃ ks : List Nat, ks ⊆ r.keys ∧ ks.Nodup ∧
        r.excluded.length + env.length + rs.length ≤ ks.length) :
    (allocate o env rs).2 = [] := by
  have facts := epoch_correct o (fun _ => false) (by simp) env rs
  have count := facts.size
  cases h : (allocate o env rs).2 with
  | nil => rfl
  | cons r rest =>
    obtain ⟨mem, failed⟩ := facts.failure r (by rw [h]; exact List.mem_cons_self ..)
    obtain ⟨ks, sub, unique, many⟩ := supply r mem
    have limit := blocked_bound o r _ _ failed ks sub unique
    rw [h, List.length_cons] at count
    omega

/-- A sequence whose normalized length keeps growing suffices, even if
    another request in the same generation exhausts its candidates. -/
theorem suffix_lookup (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (rs : List Request) (r : Request) (mem : r ∈ rs)
    (candidate width : Nat → Nat) (base : Nat)
    (supply : ∀ i < r.excluded.length + env.length + rs.length,
      candidate i ∈ r.fallbacks ∧ width (candidate i) = base + i) :
    Found site (allocate o env rs).1 r r.keys := by
  have facts := epoch_correct o site sound env rs
  rcases facts.covers r mem with ok | lost
  · exact ok
  · let n := r.excluded.length + env.length + rs.length
    have sub : (List.range n).map candidate ⊆ r.keys := by
      intro k hk
      obtain ⟨i, hi, rfl⟩ := List.mem_map.mp hk
      exact List.mem_cons_of_mem _ (supply i (List.mem_range.mp hi)).1
    have unique : ((List.range n).map candidate).Nodup := by
      apply List.pairwise_map.mpr
      apply List.Pairwise.imp_of_mem _ List.nodup_range
      intro i j hi hj ne eq
      have same := congrArg width eq
      rw [(supply i (List.mem_range.mp hi)).2, (supply j (List.mem_range.mp hj)).2] at same
      exact ne (Nat.add_left_cancel same)
    have limit := blocked_bound o r _ _ (facts.failure r lost).2 _ sub unique
    rw [List.length_map, List.length_range] at limit
    have := List.length_pos_of_mem lost
    have count := facts.size
    unfold n at limit
    omega

end Kio.Backend

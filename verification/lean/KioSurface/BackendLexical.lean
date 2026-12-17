import KioSurface.BackendReferences

namespace Kio.Backend.Lexical

open References

/-- Live binders in nearest-first order, before and after freshening. -/
abbrev Stack := List (Nat × Nat)

def rename (x : Nat) : Stack → Nat
  | [] => x
  | (a, b) :: rest => if x = a then b else rename x rest

/-- All original local spellings and unqualified paths are reserved,
    including paths that occur only in a later subtree. -/
structure Safe (names heads : List Nat) (s : Stack) : Prop where
  distinct : (s.map Prod.snd).Nodup
  original : ∀ a b, (a, b) ∈ s → b ∈ names → a = b
  head : ∀ b ∈ heads, b ∉ s.map Prod.snd

def choose (heads : List Nat) (s : Stack) (a fallback : Nat) :=
  if a ∈ heads ∨ a ∈ s.map Prod.fst then fallback else a

theorem push (ok : Safe names heads s) (headsIn : heads ⊆ names) (a : Nat) (ha : a ∈ names)
    (fresh : k ∉ names) (live : k ∉ s.map Prod.snd) :
    Safe names heads ((a, choose heads s a k) :: s) := by
  unfold choose
  split
  · exact ⟨List.nodup_cons.mpr ⟨live, ok.distinct⟩, by
      intro x y mem hy
      rcases List.mem_cons.mp mem with eq | ht
      · cases eq; contradiction
      · exact ok.original _ _ ht hy, by
      intro x hx
      simp only [List.map_cons, List.mem_cons, not_or]
      exact ⟨fun eq => fresh (eq ▸ headsIn hx), ok.head x hx⟩⟩
  · rename_i h
    have clear : a ∉ s.map Prod.snd := by
      intro mem
      obtain ⟨⟨x, y⟩, hx, rfl⟩ := List.mem_map.mp mem
      have eq := ok.original x y hx ha
      subst x
      exact h (.inr (List.mem_map.mpr ⟨_, hx, rfl⟩))
    exact ⟨List.nodup_cons.mpr ⟨clear, ok.distinct⟩, by
      intro x y mem hy
      rcases List.mem_cons.mp mem with eq | ht
      · cases eq; rfl
      · exact ok.original _ _ ht hy, by
      intro x hx
      simp only [List.map_cons, List.mem_cons, not_or]
      exact ⟨fun eq => h (.inl (eq ▸ hx)), ok.head x hx⟩⟩

theorem bare (ok : Safe names heads s) (x : Nat) (hx : x ∈ names) (globals : Entries) :
    lookup globals (rename x s) (s.map Prod.snd) = lookup globals x (s.map Prod.fst) := by
  induction s with
  | nil => rfl
  | cons p tail ih =>
    obtain ⟨a, b⟩ := p
    have small : Safe names heads tail :=
      ⟨(List.nodup_cons.mp ok.distinct).2,
       fun u v m => ok.original _ _ (List.mem_cons_of_mem _ m),
       fun v h m => ok.head _ h (List.mem_cons_of_mem _ m)⟩
    by_cases eq : x = a
    · simp [rename, eq, lookup]
    · have ne : rename x tail ≠ b := by
        have forms : rename x tail = x ∨ rename x tail ∈ tail.map Prod.snd := by
          clear small ih ok
          induction tail with
          | nil => exact .inl rfl
          | cons q qs h =>
            obtain ⟨u, v⟩ := q
            by_cases e : x = u
            · simp [rename, e]
            · simp only [rename, ite_eq_right e, List.map_cons, List.mem_cons]
              exact h.imp_right Or.inr
        intro same
        rcases forms with orig | used
        · rw [orig] at same
          subst b
          exact eq (ok.original _ _ (List.mem_cons_self ..) hx).symm
        · exact (List.nodup_cons.mp ok.distinct).1 (same ▸ used)
      simp only [List.map_cons, rename, ite_eq_right eq, lookup, ite_eq_right ne, ih small]

/-- An inserted call head keeps its global owner even below a source
    binder originally sharing its spelling. -/
theorem inserted (ok : Safe names heads s) (hx : x ∈ heads)
    (owner : resolve x globals = some o) :
    lookup globals x (s.map Prod.snd) = some (.global o) :=
  outer _ _ (ok.head x hx) owner

def firstFree (used pool : List Nat) := pool.find? (fun x => !used.contains x)

/-- The first free indexed spelling exists among any sufficiently long
    prefix of a collision-free suffix stream. Retired names may stay used. -/
theorem reserve (used pool : List Nat) (distinct : pool.Nodup)
    (enough : used.length < pool.length) :
    ∃ k, firstFree used pool = some k ∧ k ∉ used := by
  cases result : firstFree used pool with
  | none =>
    unfold firstFree at result
    have sub : pool ⊆ used := by
      intro k hk
      simpa using List.find?_eq_none.mp result k hk
    exact False.elim (Nat.not_lt.mpr (distinct.length_le_of_subset sub) enough)
  | some k => exact ⟨k, rfl, by unfold firstFree at result; simpa using List.find?_some result⟩

/-- Project the value-binding part of a declaration. The initializer of
    a nonrecursive let belongs to the caller's scope. A synthetic call
    head is a reserved path with a global owner. -/
inductive Lower (names heads : List Nat) (g : Entries) :
    Stack → Option Source → Native → Prop where
  | use : x ∈ names → Lower names heads g s (lookup g x (s.map Prod.fst)) (.ref (rename x s))
  | head : x ∈ heads → resolve x g = some o → Lower names heads g s (some (.global o)) (.ref x)
  | app : Lower names heads g s f f' → Lower names heads g s arg arg' →
      Lower names heads g s (do return .call (← f) (← arg)) (.call f' arg')
  | lam : a ∈ names → k ∉ names → k ∉ s.map Prod.snd →
      Lower names heads g ((a, choose heads s a k) :: s) b b' →
      Lower names heads g s (do return .lam (← b)) (.lam (choose heads s a k) b')
  | bind : a ∈ names → k ∉ names → k ∉ s.map Prod.snd →
      Lower names heads g s init init' →
      Lower names heads g ((a, choose heads s a k) :: s) b b' →
      Lower names heads g s (do return .call (.lam (← b)) (← init))
        (.call (.lam (choose heads s a k) b') init')

theorem program (headsIn : heads ⊆ names) (plan : Lower names heads g s src dst)
    (ok : Safe names heads s) :
    link g (s.map Prod.snd) dst = src := by
  induction plan with
  | use hx => exact bare ok _ hx _
  | head hx owner => exact inserted ok hx owner
  | app _ _ f arg => simp only [link, f ok, arg ok]
  | lam ha fresh live _ ih =>
    have body := ih (push ok headsIn _ ha fresh live)
    simp only [List.map_cons] at body
    simp only [link, body]
  | @bind a k s i out b dst ha fresh live _ _ init ih =>
    have body := ih (push ok headsIn _ ha fresh live)
    simp only [List.map_cons] at body
    simp only [link, body, init ok]
    cases b <;> rfl

end Kio.Backend.Lexical

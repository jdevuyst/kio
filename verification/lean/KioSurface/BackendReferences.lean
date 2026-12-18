import KioSurface.BackendAllocation

namespace Kio.Backend.References

/-- Declaration lookup after projection to one native scope. -/
def Coherent (entries : Entries) : Prop :=
  ∀ key owner, (key, owner) ∈ entries → resolve key entries = some owner

theorem pass_coherent (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (keys : Candidates) (env : Entries) (rs : List Request)
    (before : Coherent (visible site env)) :
    Coherent (visible site (passNames o keys env rs).1) := by
  induction rs generalizing env with
  | nil => exact before
  | cons r rs ih =>
    cases picked : (keys r).find? (available o env r) with
    | none =>
      simp only [passNames, picked]
      exact ih env before
    | some key =>
      simp only [passNames, picked]
      apply ih
      have ok := List.find?_some picked
      simp only [available, Bool.and_eq_true, Bool.not_eq_true'] at ok
      have step := project_reservation o site sound env key r.owner ok.2
      cases here : site r.owner with
      | false =>
        simp only [here, Bool.false_eq_true, ite_false] at step
        rwa [step]
      | true =>
        simp only [here, ite_true] at step
        intro k owner mem
        simp [visible, here] at mem
        rcases mem with ⟨rfl, rfl⟩ | tail
        · simp [resolve, visible, here]
        · exact (reservation _ _ _ _ step).1 k owner (before k owner (by simpa [visible] using tail))

theorem coherent (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (rs : List Request) (before : Coherent (visible site env)) :
    Coherent (visible site (allocate o env rs).1) := by
  apply pass_coherent o site sound
  exact pass_coherent o site sound _ _ _ before

inductive Source where
  | global (owner : Nat)
  | bound (index : Nat)
  | call (f a : Source)
  | lam (body : Source)
  deriving DecidableEq

inductive Native where
  | ref (key : Nat)
  | call (f a : Native)
  | lam (key : Nat) (body : Native)
  deriving DecidableEq

/-- The nearest binder shadows more distant binders and package names. -/
def lookup (globals : Entries) (key : Nat) : List Nat → Option Source
  | [] => (resolve key globals).map Source.global
  | k :: rest =>
    if key = k then some (.bound 0)
    else (lookup globals key rest).map fun
      | .bound i => .bound (i + 1)
      | other => other

def link (globals : Entries) (locals : List Nat) : Native → Option Source
  | .ref k => lookup globals k locals
  | .call f a => return .call (← link globals locals f) (← link globals locals a)
  | .lam k body => return .lam (← link globals (k :: locals) body)

/-- Binder selection is free up to freshness in the projected namespace.
    A use is emitted by owner or lexical depth, before host lookup. -/
inductive Emit (env : Entries) : List Nat → Source → Native → Prop where
  | global : (key, owner) ∈ env → Emit env locals (.global owner) (.ref key)
  | bound : locals[i]? = some key → Emit env locals (.bound i) (.ref key)
  | call : Emit env locals f x → Emit env locals a y → Emit env locals (.call f a) (.call x y)
  | lam : key ∉ locals → key ∉ env.map Prod.fst → Emit env (key :: locals) body text →
      Emit env locals (.lam body) (.lam key text)

theorem outer (env : Entries) (locals : List Nat) (h : key ∉ locals)
    (entry : resolve key env = some owner) : lookup env key locals = some (.global owner) := by
  induction locals with
  | nil => simp [lookup, entry]
  | cons k ks ih =>
    simp at h
    simp [lookup, h.1, ih h.2]

theorem inner (env : Entries) (locals : List Nat) (uniq : locals.Nodup)
    (entry : locals[i]? = some key) : lookup env key locals = some (.bound i) := by
  induction locals generalizing i with
  | nil => simp at entry
  | cons k ks ih =>
    cases i with
    | zero => simp at entry; subst k; simp [lookup]
    | succ i =>
      simp at entry
      have ne : key ≠ k := by
        intro he
        subst k
        exact (List.nodup_cons.mp uniq).1 (List.mem_of_getElem? entry)
      simp [lookup, ne, ih (List.nodup_cons.mp uniq).2 entry]

def Scoped (allowed : Nat → Prop) (depth : Nat) : Source → Prop
  | .global owner => allowed owner
  | .bound i => i < depth
  | .call f a => Scoped allowed depth f ∧ Scoped allowed depth a
  | .lam body => Scoped allowed (depth + 1) body

theorem resolves_used (allowed : Nat → Prop)
    (kept : ∀ k n, allowed n → (k, n) ∈ env → resolve k later = some n)
    (out : Emit env locals term text) (scope : Scoped allowed locals.length term)
    (uniq : locals.Nodup)
    (clear : ∀ key ∈ locals, key ∉ env.map Prod.fst) : link later locals text = some term := by
  induction out with
  | @global key owner locals mem =>
    have free : key ∉ locals := fun h => clear key h (List.mem_map.mpr ⟨_, mem, rfl⟩)
    exact outer _ _ free (kept key owner scope mem)
  | bound atIndex => exact inner _ _ uniq atIndex
  | call _ _ f a =>
    rw [Scoped] at scope
    simp [link, f scope.1 uniq clear, a scope.2 uniq clear]
  | lam fresh free _ ih =>
    have tail := ih scope (List.nodup_cons.mpr ⟨fresh, uniq⟩) (by
      intro k h
      rcases List.mem_cons.mp h with rfl | mem
      · exact free
      · exact clear k mem)
    simp [link, tail]

theorem resolves (table : Coherent env) (extendsTable : Extends env later)
    (out : Emit env locals term text) (uniq : locals.Nodup)
    (clear : ∀ key ∈ locals, key ∉ env.map Prod.fst) : link later locals text = some term := by
  have scope : Scoped (fun _ => True) locals.length term := by
    clear uniq clear
    induction out with
    | global => exact True.intro
    | bound h => obtain ⟨lt, _⟩ := List.getElem?_eq_some_iff.mp h; exact lt
    | call _ _ f a => exact ⟨f, a⟩
    | lam _ _ _ body => exact body
  exact resolves_used _ (fun k n _ mem => extendsTable _ _ (table k n mem)) out scope uniq clear

private theorem member_le_sum (xs : List Nat) (h : n ∈ xs) : n ≤ xs.sum := by
  induction xs with
  | nil => contradiction
  | cons x tail ih =>
    rw [List.sum_cons]
    rcases List.mem_cons.mp h with rfl | mem
    · omega
    · have := ih mem; omega

/-- A local key may be chosen from any legal namespace with fresh names. -/
theorem render {allowed : Nat → Prop} (env : Entries) (locals : List Nat)
    (covered : ∀ o, allowed o → ∃ k, (k, o) ∈ env)
    (src : Source) (inScope : Scoped allowed locals.length src) :
    ∃ text, Emit env locals src text := by
  induction src generalizing locals with
  | global o =>
    obtain ⟨_, mem⟩ := covered o inScope
    exact ⟨_, .global mem⟩
  | bound i =>
    have lt : i < locals.length := inScope
    exact ⟨_, .bound (List.getElem?_eq_getElem lt)⟩
  | call f a ih ja =>
    obtain ⟨x, hx⟩ := ih locals inScope.1
    obtain ⟨y, hy⟩ := ja locals inScope.2
    exact ⟨_, .call hx hy⟩
  | lam b ih =>
    let used := locals ++ env.map Prod.fst
    let k := used.sum + 1
    have fresh : k ∉ used := by
      intro h
      have : k ≤ used.sum := member_le_sum used h
      unfold k at this
      omega
    simp only [used, List.mem_append, not_or] at fresh
    obtain ⟨_, hb⟩ := ih (k :: locals) inScope
    exact ⟨_, .lam fresh.1 fresh.2 hb⟩

/-- Generate uses for the active owners at this use site and recover
    the same binding tree in the current and every extending table. -/
theorem generate (o : Overlap) (site : Nat → Bool)
    (sound : ∀ a b, site a = true → site b = true → o a b = true)
    (env : Entries) (rs : List Request) (prior : Coherent (visible site env))
    (supply : ∀ r ∈ rs, ∃ ks : List Nat, ks ⊆ r.keys ∧ ks.Nodup ∧
      r.excluded.length + env.length + rs.length ≤ ks.length)
    (body : Source) (scope : Scoped (fun n => site n = true ∧
      ((∃ k, (k, n) ∈ env) ∨ ∃ r ∈ rs, r.owner = n)) 0 body) :
    let now := visible site (allocate o env rs).1
    ∃ text, Emit now [] body text ∧ link now [] text = some body ∧
      ∀ later, Extends now later → link later [] text = some body := by
  have facts := epoch_correct o site sound env rs
  have total := enough_names o env rs supply
  have ok := coherent o site sound env rs prior
  have cover : ∀ n, site n = true ∧ ((∃ k, (k, n) ∈ env) ∨ ∃ r ∈ rs, r.owner = n) →
      ∃ k, (k, n) ∈ visible site (allocate o env rs).1 := by
    rintro n ⟨here, ⟨k, mem⟩ | ⟨r, mem, rfl⟩⟩
    · exact ⟨k, List.mem_filter.mpr ⟨facts.keeps mem, here⟩⟩
    · rcases facts.covers r mem with ⟨k, _, _, hit, _⟩ | missed
      · exact ⟨k, List.mem_filter.mpr ⟨hit, here⟩⟩
      · simp [total] at missed
  obtain ⟨text, out⟩ := render _ [] cover body scope
  exact ⟨text, out, resolves ok (fun _ _ h => h) out .nil (by simp),
    fun _ ext => resolves ok ext out .nil (by simp)⟩

end Kio.Backend.References

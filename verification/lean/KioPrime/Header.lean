namespace Kio.Prime.Header

abbrev Path := List Nat

inductive Visibility where
  | all
  | only (root : Path)
  | hidden
  deriving DecidableEq

def visible (consumer : Path) : Visibility → Bool
  | .all => true
  | .hidden => false
  | .only p => p.isPrefixOf consumer

def intersection : Visibility → Visibility → Visibility
  | .all, y => y
  | x, .all => x
  | .only p, .only q =>
    if q.isPrefixOf p then .only p else if p.isPrefixOf q then .only q else .hidden
  | _, _ => .hidden

def covers (target owner : Path) : Visibility → Visibility → Bool
  | .all, _ => true
  | .only p, .only q => p.isPrefixOf q
  | .only p, .hidden => p.isPrefixOf owner
  | .hidden, .hidden => target == owner
  | _, _ => false

def access (owner consumer : Path) (v : Visibility) :=
  match v with
  | .hidden => owner = consumer
  | _ => visible consumer v = true

theorem intersects (p : Path) (x y : Visibility) :
    visible p (intersection x y) = true ↔ visible p x = true ∧ visible p y = true := by
  cases x <;> cases y <;> simp [intersection, visible]
  rename_i a b
  by_cases h : b <+: a
  · rw [ite_eq_left h]
    simp only [List.isPrefixOf_iff_prefix]
    exact ⟨fun e => ⟨e, h.trans e⟩, And.left⟩
  · rw [ite_eq_right h]
    by_cases ok : a <+: b
    · rw [ite_eq_left ok]
      simp only [List.isPrefixOf_iff_prefix]
      exact ⟨fun e => ⟨ok.trans e, e⟩, And.right⟩
    · rw [ite_eq_right ok]
      simp only [Bool.false_eq_true]
      exact ⟨False.elim, fun ⟨a, b⟩ => (List.prefix_or_prefix_of_prefix a b).elim ok h⟩

theorem exposure (p q consumer : Path) (target source : Visibility)
    (ok : covers p q target source = true) (seen : access q consumer source) :
    access p consumer target := by
  cases target <;> cases source <;>
    simp [covers, access, visible, List.isPrefixOf_iff_prefix] at *
  · exact ok.trans seen
  · rwa [← seen]
  · exact ok.trans seen

/-- A consumer header contains selective items, qualifier aliases, local
    declarations in source order and the two fixed compiler namespaces. -/
inductive Origin where
  | item (provider : Path) (source : Nat)
  | qualifier (provider : Path)
  | localItem (index : Nat)
  | builtin (family name : Nat)
  deriving DecidableEq

abbrev Header := List (Nat × Origin)

def admit : Header → Bool
  | [] => true
  | (n, origin) :: more =>
    (more.all fun (m, other) => n != m || (match origin with
       | .builtin .. => decide (origin = other)
       | _ => false)) && admit more

def compatible (a b : Nat × Origin) : Prop :=
  a.1 ≠ b.1 ∨ ∃ m n, a.2 = .builtin m n ∧ b.2 = .builtin m n

theorem admission (env : Header) : admit env = true ↔ env.Pairwise compatible := by
  induction env with
  | nil => simp [admit]
  | cons head tail ih =>
    obtain ⟨key, what⟩ := head
    simp only [admit, Bool.and_eq_true, List.all_eq_true, List.pairwise_cons, ih]
    apply and_congr_left
    intro _
    apply forall_congr'
    rintro ⟨key', kind⟩
    apply imp_congr_right
    intro _
    cases what <;> simp [compatible]
    grind

def find (n : Nat) : Header → Option Origin
  | [] => none
  | (m, o) :: rest => if n = m then some o else find n rest

theorem member (env : Header) (ok : admit env = true) :
    find n env = some o ↔ (n, o) ∈ env := by
  induction env with
  | nil => simp [find]
  | cons entry entries ih =>
    obtain ⟨m, x⟩ := entry
    simp only [admit, Bool.and_eq_true, List.all_eq_true] at ok
    by_cases h : n = m
    · subst n
      simp [find]
      refine ⟨fun eq => .inl eq.symm, ?_⟩
      rintro (eq | mem)
      · exact eq.symm
      · have same := ok.1 _ mem
        cases x <;> simp at same
        exact same
    · simp [find, h, ih ok.2]

theorem keep (ok : admit env = true) (also : admit more = true) (add : env ⊆ more)
    (used : find n env = some o) : find n more = some o :=
  (member more also).mpr (add ((member env ok).mp used))

structure Declaration where
  access : Visibility
  identity : Nat
  signature : Nat
  pure : Bool
  deriving DecidableEq

abbrev World := Path → Nat → Option Declaration
def Grows (old new : World) := ∀ p n d, old p n = some d → new p n = some d

def fetch (w : World) (consumer p : Path) (n : Nat) : Option Declaration :=
  (w p n).filter fun d => visible consumer d.access

inductive Use where
  | bare (name : Nat)
  | member (alias name : Nat)

inductive Resolved where
  | localRef (binder : Nat)
  | imported (provider : Path) (name : Nat) (declaration : Declaration)
  | declared (origin : Origin)
  deriving DecidableEq

abbrev Binders := Nat → Option Nat

def resolve (w : World) (env : Header) (locals : Binders) (consumer : Path) :
    Use → Option Resolved
  | .bare n => match locals n with
    | some i => some (.localRef i)
    | none => match find n env with
      | some (.item p s) => (fetch w consumer p s).map (.imported p s)
      | some (.localItem i) => some (.declared (.localItem i))
      | some (.builtin m s) => some (.declared (.builtin m s))
      | _ => none
  | .member alias n => match find alias env with
    | some (.qualifier p) => (fetch w consumer p n).map (.imported p n)
    | _ => none

theorem imported (w : World) (c p : Path) (n : Nat) (d : Declaration) :
    fetch w c p n = some d ↔ w p n = some d ∧
      (d.access = .all ∨ ∃ prefixPath, d.access = .only prefixPath ∧ prefixPath <+: c) := by
  cases h : d.access <;> simp [fetch, h, visible]

theorem exported (growth : Grows w v) (seen : fetch w c p n = some d) :
    fetch v c p n = some d := by
  simp [fetch] at seen
  simp [fetch, growth _ _ _ seen.1, seen.2]

theorem selected (growth : Grows w v) (ok : admit env = true) (also : admit more = true)
    (add : env ⊆ more) (locals : Binders) (c : Path) (u : Use)
    (hit : resolve w env locals c u = some result) :
    resolve v more locals c u = some result := by
  have item (p : Path) (s : Nat)
      (use : (fetch w c p s).map (.imported p s) = some result) :
      (fetch v c p s).map (.imported p s) = some result := by
    obtain ⟨d, seen, rfl⟩ := Option.map_eq_some_iff.mp use
    rw [exported growth seen]
    rfl
  cases u with
  | bare n =>
    cases h : locals n with
    | some x => simpa only [resolve, h] using hit
    | none =>
      cases k : find n env with
      | none => simp [resolve, h, k] at hit
      | some o =>
        have newer := keep ok also add k
        cases o <;> simp only [resolve, h, k, newer] at hit ⊢
        · exact item _ _ hit
        all_goals exact hit
  | member a n =>
    cases k : find a env with
    | none => simp [resolve, k] at hit
    | some o =>
      have newer := keep ok also add k
      cases o <;> simp only [resolve, k, newer] at hit ⊢
      all_goals first | exact hit | exact item _ _ hit

theorem observations (growth : Grows w v) (ok : admit env = true) (also : admit more = true)
    (add : env ⊆ more) (c : Path) (uses : List (Binders × Use))
    (complete : ∀ pair ∈ uses, (resolve w env pair.1 c pair.2).isSome) :
    uses.map (fun u => resolve v more u.1 c u.2) =
    uses.map (fun u => resolve w env u.1 c u.2) := by
  apply List.map_congr_left
  intro pair mem
  obtain ⟨_, hit⟩ := Option.isSome_iff_exists.mp (complete pair mem)
  exact (selected growth ok also add _ _ _ hit).trans hit.symm

/-- The last component is the declared leaf. The preceding components
    are the provider path. Local import spellings never enter the key. -/
def hostKey (p : Path) (n : Nat) : List Nat := p ++ [n]

theorem sameHost (p q : Path) (n m : Nat) :
    hostKey p n = hostKey q m ↔ p = q ∧ n = m := by
  constructor
  · intro h
    have rev := congrArg List.reverse h
    simp [hostKey] at rev
    exact ⟨rev.2, rev.1⟩
  · rintro ⟨rfl, rfl⟩
    rfl

def residual (w : World) (env : Header) (locals : Binders) (c : Path) (use : Use) :
    Option (List Nat) :=
  match resolve w env locals c use with
  | some (.imported p n _) => some (hostKey p n)
  | _ => none

/-- The provider may gain declarations, and each caller may independently
    gain imports. The two uses may be in different lexical modules. -/
theorem aliases (growth : Grows w v) (ok : admit env = true)
    (also : admit more = true) (add : env ⊆ more)
    (hit : resolve w env locals c u = some (.imported p n d))
    (ok' : admit env' = true) (also' : admit more' = true) (add' : env' ⊆ more')
    (hit' : resolve w env' locals' c' u' = some (.imported q m e)) :
    residual v more locals c u = residual v more' locals' c' u' ↔ p = q ∧ n = m := by
  rw [residual, residual, selected growth ok also add _ _ _ hit,
      selected growth ok' also' add' _ _ _ hit']
  simp [sameHost]

theorem shadow (h : locals n = some i) :
    residual w env locals c (.bare n) = none := by
  simp [residual, resolve, h]

end Kio.Prime.Header

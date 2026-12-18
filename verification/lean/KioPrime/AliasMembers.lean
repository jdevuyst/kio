import KioPrime.Header
import KioPrime.Types

namespace Kio.Prime.AliasMembers

/-- A key denotes a declaration in its own module. Only fully applied,
    positional identity edges enter the table. Kinds are checked on return. -/
abbrev Key := Header.Path × Nat
abbrev Target := Key × List Kind

inductive Node where
  | nominal (params : List Kind)
  | alias (next : Key) (params : List Kind)

abbrev Table := Key → Option Node
abbrev Memo := Key → Option (Option Target)

inductive Reaches (w : Table) : Key → Target → Prop where
  | here : w x = some (.nominal bs) → Reaches w x (x, bs)
  | step : w x = some (.alias y bs) → Reaches w y (z, bs) → Reaches w x (z, bs)

variable {w v : Table} {x y : Key} {m : Memo} {left : List Key}

theorem growth (adds : ∀ k d, w k = some d → v k = some d)
    (hit : Reaches w x r) : Reaches v x r := by
  induction hit with
  | here h => exact .here (adds _ _ h)
  | step h _ ih => exact .step (adds _ _ h) ih

def Exact (w : Table) (k : Key) (answer : Option Target) :=
  ∀ r, answer = some r ↔ Reaches w k r

def Valid (w : Table) (m : Memo) :=
  ∀ k a, m k = some a → Exact w k a

def retain (params : List Kind) (r : Option Target) :=
  r.filter fun pair => decide (pair.2 = params)

private theorem edge (atKey : w x = some (.alias y bs)) (answer : Exact w y a) :
    Exact w x (retain bs a) := by
  rintro ⟨z,ks⟩
  simp only [retain, Option.filter_eq_some_iff, decide_eq_true_eq]
  constructor
  · rintro ⟨next, rfl⟩
    exact .step atKey ((answer _).mp next)
  · intro h
    cases h with
    | here endAt => simp [atKey] at endAt
    | step other next =>
      rw [atKey] at other
      cases other
      exact ⟨(answer _).mpr next,rfl⟩

/-- Distance to a nominal before considering kind agreement. A repeated
    key cannot have a finite distance, even across a mismatched edge. -/
private inductive Ends (w : Table) : Key → Nat → Prop where
  | here {x : Key} : w x = some (.nominal bs) → Ends w x 0
  | step {x y : Key} : w x = some (.alias y bs) → Ends w y n → Ends w x (n+1)

private theorem distance (hit : Reaches w x r) : ∃ n, Ends w x n := by
  induction hit with
  | here h => exact ⟨_,.here h⟩
  | step h _ ih => obtain ⟨_,hn⟩ := ih; exact ⟨_,.step h hn⟩

private theorem unique (h : Ends w x i) (other : Ends w x j) : i = j := by
  induction h generalizing j with
  | here h => cases other <;> simp_all
  | step h _ ih =>
    cases other with
    | here h' => simp_all
    | step h' next =>
      rw [h] at h'
      cases h'
      exact congrArg Nat.succ (ih next)

/-- Each removed alias is a strict ancestor of the current lookup. -/
private def Earlier (w : Table) (left : List Key) (x : Key) :=
  ∀ k t bs, w k = some (.alias t bs) → k ∉ left →
    ∀ n, Ends w x n → ∃ j, n < j ∧ Ends w k j

private theorem advance (earlier : Earlier w left x) (atKey : w x = some (.alias y bs)) :
    Earlier w (left.erase x) y := by
  intro k t ps lookup visited n suffix
  have full := Ends.step atKey suffix
  by_cases same : k = x
  · subst k
    exact ⟨_,Nat.lt_succ_self n,full⟩
  · have seen : k ∉ left := fun h => visited ((List.mem_erase_of_ne same).mpr h)
    obtain ⟨j,lt,d⟩ := earlier k t ps lookup seen _ full
    exact ⟨j, Nat.lt_trans (Nat.lt_succ_self n) lt,d⟩

def save (m : Memo) (x : Key) (a : Option Target) : Memo :=
  fun k => if k = x then some a else m k

/-- The remaining keys bound the walk. On unwinding, store each
    suffix separately, including the unsuccessful ones. -/
def walk (w : Table) (x : Key) (m : Memo) (left : List Key) : Option Target × Memo :=
  match m x with
  | some a => (a, m)
  | none => match w x with
    | none => (none, m)
    | some (.nominal bs) => (some (x,bs), m)
    | some (.alias y bs) =>
      if _h : x ∈ left then
        let (suffix, next) := walk w y m (left.erase x)
        let a := retain bs suffix
        (a, save next x a)
      else (none, m)
termination_by left.length
decreasing_by
  rw [List.length_erase_of_mem _h]
  have := List.length_pos_of_mem _h
  omega

private theorem publish (valid : Valid w m) (good : Exact w x a) : Valid w (save m x a) := by
  intro k result hit
  by_cases eq : k = x
  · subst k
    simp only [save, ↓reduceIte, Option.some.injEq] at hit
    exact hit ▸ good
  · exact valid _ _ (by simpa [save, eq] using hit)

private theorem correct {x : Key} {left : List Key} (valid : Valid w m) (earlier : Earlier w left x) :
    Exact w x (walk w x m left).1 ∧ Valid w (walk w x m left).2 := by
  rw [walk]
  cases hit : m x with
  | some a => exact ⟨valid x a hit,valid⟩
  | none =>
    cases node : w x with
    | none =>
      refine ⟨?_,valid⟩
      intro r
      exact ⟨by simp,fun h => by cases h <;> simp_all⟩
    | some d => cases d with
      | nominal bs =>
        refine ⟨?_,valid⟩
        intro r
        constructor
        · intro e
          cases e
          exact .here node
        · intro h
          cases h with
          | here h' => rw [node] at h'; cases h'; rfl
          | step h' _ => simp [node] at h'
      | alias y bs =>
        by_cases keep : x ∈ left
        · simp only [keep, ↓reduceDIte]
          obtain ⟨answer,kept⟩ := correct valid (advance earlier node)
          have good := edge node answer
          exact ⟨good, publish kept good⟩
        · simp only [keep, ↓reduceDIte]
          refine ⟨?_,valid⟩
          intro r
          refine ⟨by simp,fun h => ?_⟩
          obtain ⟨i,di⟩ := distance h
          obtain ⟨j,lt,dj⟩ := earlier _ _ _ node keep i di
          exact False.elim ((Nat.ne_of_lt lt) (unique di dj))
termination_by left.length
decreasing_by
  rw [List.length_erase_of_mem keep]
  have := List.length_pos_of_mem keep
  omega

def Covers (w : Table) (keys : List Key) :=
  ∀ k t bs, w k = some (.alias t bs) → k ∈ keys

/-- Any traversal order may reuse successful and unsuccessful entries
    from earlier walks through this same table. -/
theorem resolve (valid : Valid w m)
    (all : Covers w left) (x : Key) :
    Exact w x (walk w x m left).1 ∧ Valid w (walk w x m left).2 :=
  correct valid (fun k t bs h no => False.elim (no (all k t bs h)))

private theorem stored {x : Key} {left : List Key} (look : w k = some (.alias y bs))
    (prior : (m k).isSome ∨ (x = k ∧ k ∈ left)) : ((walk w x m left).2 k).isSome := by
  rw [walk]
  cases hit : m x with
  | some r =>
    rcases prior with seen | ⟨rfl,_⟩
    · exact seen
    · simp [hit]
  | none =>
    by_cases same : k = x
    · subst x
      have ok : k ∈ left := by simpa [hit] using prior
      simp [look, ok, save]
    have seen := prior.resolve_right (fun h => same h.1.symm)
    cases head : w x with
    | none => exact seen
    | some d => cases d with
      | nominal _ => exact seen
      | alias next _ =>
        by_cases allow : x ∈ left
        · simp only [allow, ↓reduceDIte, save, same, ↓reduceIte]
          exact stored (x := next) (left := left.erase x) look (.inl seen)
        · simpa [allow] using seen
termination_by left.length
decreasing_by
  rw [List.length_erase_of_mem allow]
  have := List.length_pos_of_mem allow
  omega

def populate (w : Table) (keys : List Key) (m : Memo) (todo : List Key) : Memo :=
  todo.foldl (fun acc k => (walk w k acc keys).2) m

private theorem complete {m : Memo} (valid : Valid w m)
    (all : Covers w left)
    (look : w x = some (.alias y ks)) (todo : List Key)
    (hit : x ∈ todo ∨ (m x).isSome) :
    ∃ result, populate w left m todo x = some result ∧ Exact w x result := by
  induction todo generalizing m with
  | nil =>
    have seen : (m x).isSome := by simpa using hit
    obtain ⟨r,yes⟩ := Option.isSome_iff_exists.mp seen
    exact ⟨_,yes,valid x r yes⟩
  | cons z zs ih =>
    rw [populate, List.foldl_cons]
    apply ih (resolve valid all z).2
    simp only [List.mem_cons] at hit
    rcases hit with (rfl | inside) | done
    · exact .inr (stored look (.inr ⟨rfl,all _ _ _ look⟩))
    · exact .inl inside
    · exact .inr (stored look (.inl done))

def terminal (w : Table) (keys : List Key) (x : Key) : Option Target :=
  (populate w keys (fun _ => none) keys x).join

/-- Enumerating the aliases in any order answers every alias query
    exactly. A cycle, missing target or kind mismatch has no terminal. -/
theorem indexed (all : Covers w left)
    (look : w x = some (.alias y ks)) : Exact w x (terminal w left x) := by
  obtain ⟨r,found,exactly⟩ := complete (m := fun _ => none)
    (fun _ _ h => by cases h) all look left (.inl (all _ _ _ look))
  rw [terminal, found]
  exact exactly

/-- Keep a valid alias chain, even if the provider adds a declaration
    of the same spelling in a different module. Misses need a fresh walk. -/
theorem preserved (adds : ∀ k d, w k = some d → v k = some d)
    (old : Covers w before) (new : Covers v after)
    (alias : w x = some (.alias y ks)) (hit : terminal w before x = some r) :
    terminal v after x = some r :=
  (indexed new (adds _ _ alias) _).mpr (growth adds ((indexed old alias _).mp hit))

/-- A hit on an imported alias has two identities. The spelling of
    the head comes from the import. Its members belong to the terminal. -/
def through (w : Table) (keys : List Key) : Option Header.Resolved → Option Target
  | some (.imported p n _) => terminal w keys (p,n)
  | _ => none

theorem survives (grow : Header.Grows heads heads')
    (ok : Header.admit env = true) (also : Header.admit more = true) (add : env ⊆ more)
    (adds : ∀ k d, w k = some d → v k = some d)
    (old : Covers w before) (new : Covers v after)
    (selected : Header.resolve heads env locals c use = some (.imported p n d))
    (alias : w (p,n) = some (.alias y ks))
    (hit : through w before (Header.resolve heads env locals c use) = some r) :
    through v after (Header.resolve heads' more locals c use) = some r := by
  rw [Header.selected grow ok also add _ _ _ selected, through]
  rw [selected, through] at hit
  exact preserved adds old new alias hit

end Kio.Prime.AliasMembers

import KioSurface.BackendAllocation

namespace Kio.Backend.Families

/-- A partition of one native scope. Requests are assigned by preferred
    key. Test membership after applying the host's equivalence rules. -/
abbrev Part := Nat → Bool
def entries (part : Part) (env : Entries) := env.filter fun p => part p.1
def requests (part : Part) (rs : List Request) := rs.filter fun r => part r.preferred
def Closed (part : Part) (keys : Candidates) (rs : List Request) :=
  ∀ r ∈ rs, ∀ k ∈ keys r, part k = part r.preferred

variable {part : Part} {ks : List Nat}

theorem sameBusy (o : Overlap) (owner k : Nat) (env : Entries)
    (inside : part k = true) :
    busy o (entries part env) k owner = busy o env k owner := by
  induction env with
  | nil => rfl
  | cons p ps ih =>
    rcases p with ⟨key,who⟩
    unfold busy entries at *
    cases h : part key
    · have ne : key ≠ k := by rintro rfl; simp [inside] at h
      simp [h,ne,ih]
    · simp [h,ih]

theorem samePick (o : Overlap) (r : Request) (env : Entries)
    (all : ∀ k ∈ ks, part k = true) :
    ks.find? (available o (entries part env) r) = ks.find? (available o env r) := by
  induction ks with
  | nil => rfl
  | cons k rest ih =>
    have eq : available o (entries part env) r k = available o env r k := by
      unfold available
      rw [sameBusy o _ _ _ (all k (List.mem_cons_self ..))]
    simp only [List.find?_cons, eq, ih (fun _ h => all _ (List.mem_cons_of_mem _ h))]

theorem pass (o : Overlap) (env : Entries) (closed : Closed part keys rs) :
    passNames o keys (entries part env) (requests part rs) =
      (entries part (passNames o keys env rs).1, requests part (passNames o keys env rs).2) := by
  induction rs generalizing env with
  | nil => rfl
  | cons r rs ih =>
    have member := closed r (List.mem_cons_self ..)
    have tail : Closed part keys rs := fun _ h => closed _ (List.mem_cons_of_mem _ h)
    cases h : part r.preferred
    · have drop : requests part (r :: rs) = requests part rs := by simp [requests, h]
      rw [drop]
      cases hit : (keys r).find? (available o env r) with
      | none =>
        simp only [passNames, hit, ih env tail]
        simp [requests,h]
      | some k =>
        have absent := (member k (List.mem_of_find?_eq_some hit)).trans h
        have skip : entries part ((k,r.owner) :: env) = entries part env := by
          simp [entries, absent]
        simp only [passNames, hit]
        rw [← ih _ tail, skip]
    · have take : requests part (r :: rs) = r :: requests part rs := by simp [requests, h]
      rw [take, passNames, samePick o _ _ (fun k m => (member k m).trans h)]
      cases hit : (keys r).find? (available o env r) with
      | none =>
        simp only [passNames, hit, ih env tail]
        simp [requests,h]
      | some k =>
        have present := (member k (List.mem_of_find?_eq_some hit)).trans h
        have kept : entries part ((k,r.owner) :: env) = (k,r.owner) :: entries part env := by
          simp [entries, present]
        simp only [passNames, hit]
        rw [← ih _ tail, kept]

/-- Preferred allocation and retries can both use the same partition.
    Project the failures too, so that exhaustion cannot be lost. -/
theorem grouped (o : Overlap) (env : Entries) (closed : Closed part Request.fallbacks rs) :
    allocate o (entries part env) (requests part rs) =
      (entries part (allocate o env rs).1, requests part (allocate o env rs).2) := by
  have first : Closed part (fun r => [r.preferred]) rs := by
    intro r _ k hk
    rw [List.mem_singleton.mp hk]
  have facts := pass_correct o (fun _ => false) (by simp) (fun r => [r.preferred]) env rs
  unfold allocate
  rw [pass o env first]
  exact pass o _ (fun r h => closed r (facts.failure r h).1)

structure Epoch where
  keep : Nat × Nat → Bool
  incoming : List Request

def restrict (part : Part) (e : Epoch) : Epoch := ⟨e.keep, requests part e.incoming⟩

def replay (o : Overlap) : Entries → List Epoch → Option Entries
  | env, [] => some env
  | env, e :: es =>
    match allocate o (env.filter e.keep) e.incoming with
    | (out, []) => replay o out es
    | _ => none

/-- Retirements and lost legality filter existing entries before each
    generation. Every successful history has the same surviving assignments
    when replayed independently in a closed part. -/
theorem history (o : Overlap) (env out : Entries) (es : List Epoch)
    (closed : ∀ e ∈ es, Closed part Request.fallbacks e.incoming)
    (ok : replay o env es = some out) :
    replay o (entries part env) (es.map (restrict part)) = some (entries part out) := by
  induction es generalizing env with
  | nil => simp [replay] at ok; subst out; rfl
  | cons e es ih =>
    have filter : (entries part env).filter e.keep = entries part (env.filter e.keep) := by
      simp only [entries, List.filter_filter]
      simp [Bool.and_comm]
    have step := grouped o (env.filter e.keep) (closed e (List.mem_cons_self ..))
    cases h : allocate o (env.filter e.keep) e.incoming with
    | mk ys failed =>
      rw [h] at step
      cases failed with
      | cons => simp [replay,h] at ok
      | nil =>
        simp only [replay,h] at ok
        simp only [List.map_cons, replay, restrict, filter, step]
        exact ih ys (fun _ m => closed _ (List.mem_cons_of_mem _ m)) ok

end Kio.Backend.Families

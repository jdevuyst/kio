import KioPrime.Header

namespace Kio.Equiv.Replay

open Kio.Prime.Header

abbrev Site := Binders × Use

/-- Number ordinary definitions by canonical owner and source name.
    Host operations and newtype members have no ordinary body to unfold. -/
abbrev BodyId := Resolved → Option Nat

def scan (w : World) (env : Header) (c : Path) (id : BodyId) (sites : List Site) :=
  sites.filterMap fun (locals, use) => (resolve w env locals c use).bind id

theorem found (atSite : (locals, u) ∈ sites) (hit : resolve w env locals c u = some target)
    {id : BodyId} (body : id target = some i) : i ∈ scan w env c id sites := by
  exact List.mem_filterMap.mpr ⟨(locals, u), atSite, by simp only [hit, Option.bind_some, body]⟩

theorem retain (growth : Grows w v) (ok : admit env = true) (also : admit more = true)
    (add : env ⊆ more) (c : Path) (id : BodyId) (sites : List Site) :
    scan w env c id sites ⊆ scan v more c id sites := by
  intro i h
  obtain ⟨⟨locals,u⟩, atSite, hit⟩ := List.mem_filterMap.mp h
  obtain ⟨target, bound, body⟩ := Option.bind_eq_some_iff.mp hit
  exact found atSite (selected growth ok also add _ _ _ bound) body

variable {B V : Type}

abbrev Store (B : Type) := Nat → B

/-- Edges include references under lambdas, even those that only a later
    comparison can force. Entries are indexed by owner and declaration. -/
abbrev Dependencies (B : Type) := Nat → B → List Nat

def expose (roots : List Nat) (i : Nat) (body : B) (refs : Dependencies B) :=
  refs i body ++ roots

def Closed (s : Store B) (refs : Dependencies B) (done todo : List Nat) :=
  ∀ i ∈ done, ∀ j ∈ refs i (s i), j ∈ done ∨ j ∈ todo

/-- The pending set can coalesce duplicates and change iteration order. -/
inductive Walk (s : Store B) (refs : Dependencies B) :
    List Nat → List Nat → List Nat → Prop where
  | stop : Walk s refs done [] done
  | seen : i ∈ done → Walk s refs done rest result →
      Walk s refs done (i :: rest) result
  | visit : i ∉ done →
      (∀ j, j ∈ next ↔ j ∈ refs i (s i) ∨ j ∈ rest) →
      Walk s refs (i :: done) next result →
      Walk s refs done (i :: rest) result

theorem finish (run : Walk s refs done todo result)
    (inv : Closed s refs done todo) :
    (∀ i, i ∈ done ∨ i ∈ todo → i ∈ result) ∧ Closed s refs result [] := by
  induction run with
  | stop => exact ⟨by simp, inv⟩
  | seen old _ ih =>
    unfold Closed at *
    grind
  | visit fresh more _ ih =>
    unfold Closed at *
    grind

/-- Equality of recorded entries is required only on the old closure.
    A fresh run can add code elsewhere in the package. -/
def record (s : Store B) (keys : List Nat) : Nat → Option B :=
  fun i => if i ∈ keys then some (s i) else none

inductive Observe (s : Store B) (refs : Dependencies B) :
    List Nat → (Store B → V) → V → Prop where
  | answer : Observe s refs allowed (fun _ => v) v
  | read {i : Nat} {allowed : List Nat} {k : B → Store B → V} {v : V} : i ∈ allowed →
      Observe s refs (expose allowed i (s i) refs) (k (s i)) v →
      Observe s refs allowed (fun t => k (t i) t) v

theorem replay (run : Walk s refs [] roots keys)
    (same : record s keys = record t other)
    (used : Observe s refs roots f v) : f t = v := by
  obtain ⟨start,closed⟩ := finish run (by simp [Closed])
  have subset : roots ⊆ keys := fun i h => start i (.inr h)
  clear run start
  induction used with
  | answer => rfl
  | @read i allowed k v found _ ih =>
    have known := subset found
    have eq := congrFun same i
    simp only [record, ite_eq_left known] at eq
    split at eq
    · have item := Option.some.inj eq
      change k (t i) t = v
      rw [← item]
      apply ih
      intro j hj
      rcases List.mem_append.mp hj with edge | old
      · simpa using closed i known j edge
      · exact subset old
    · contradiction

end Kio.Equiv.Replay

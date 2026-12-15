import KioPrime.Fundamental
import KioPrime.PositiveFamilies

namespace Kio.Prime.Normalization
open Candidate Positivity

def Incl (x y : Candidate) := ∀ e, x.mem e → y.mem e

theorem Incl.antisymm {x y : Candidate} (xy : Incl x y) (yx : Incl y x) : x = y := by
  have eq := funext fun e => propext (Iff.intro (xy e) (yx e))
  cases x; cases y
  cases eq
  rfl

theorem arrow_mono (dom : Incl a' a) (cod : Incl b b') :
    Incl (Candidate.arrow a b) (Candidate.arrow a' b') :=
  fun _ h => ⟨h.1, fun x hx => cod _ (h.2 x (dom _ hx))⟩

theorem meet_mono {f g : ι → Candidate} (h : ∀ i, Incl (f i) (g i)) :
    Incl (meet f) (meet g) := fun _ x => ⟨x.1, fun i => h i _ (x.2 i)⟩

theorem both_mono (ac : Incl a c) (bd : Incl b d) : Incl (both a b) (both c d) :=
  meet_mono fun _ => arrow_mono (arrow_mono ac (arrow_mono bd (fun _ => id))) (fun _ => id)

theorem either_mono (ac : Incl a c) (bd : Incl b d) : Incl (either a b) (either c d) :=
  meet_mono fun _ => arrow_mono (arrow_mono ac (fun _ => id))
    (arrow_mono (arrow_mono bd (fun _ => id)) (fun _ => id))

/-- The index may include the actual arguments of the recursive occurrence.
    Its relation records the required variances, including equality at an
    invariant argument. Meets must preserve those constraints. -/
structure Indexed {ι : Type} (rel : ι → ι → Prop) where
  get : ι → Candidate
  respects : ∀ {i j}, rel i j → Incl (get i) (get j)

namespace Indexed
variable {ι : Type} {rel : ι → ι → Prop}

def Below (x y : Indexed rel) := ∀ i, Incl (x.get i) (y.get i)

theorem antisymm {x y : Indexed rel} (xy : Below x y) (yx : Below y x) : x = y := by
  have eq := funext fun i => (xy i).antisymm (yx i)
  cases x; cases y
  cases eq
  rfl

def infimum (p : Indexed rel → Prop) : Indexed rel where
  get i := meet fun x : Subtype p => x.val.get i
  respects h := meet_mono fun x => x.val.respects h

/-- The slot check now yields actual reducibility candidates. The operator
    must respect its declared slots for all valuations of the parameters. -/
theorem solve (m : Interpretation Op (Indexed rel) slots Below)
    (members : Member → Payload Member Op)
    (ok : ∀ i, check slots .pos (members i) = true) :
    ∃ x : Member → Indexed rel,
      (∀ i, denote m x (members i) = x i) ∧
      ∀ y : Member → Indexed rel, (∀ i, Below (denote m y (members i)) (y i)) →
        ∀ i, Below (x i) (y i) := by
  apply group_leastFixed m members ok (fun _ _ _ => id)
    (fun xy yz i e h => yz i e (xy i e h)) antisymm infimum
  · exact fun p x hx i _ h => h.2 ⟨x, hx⟩
  · exact fun p x hx i _ h => ⟨(x.get i).sn h, fun y => hx y.val y.property i _ h⟩

/-- A positive, negative or phantom slot can vary the index at which the
    recursive family is read. Both the family and its argument may change. -/
theorem reindex {x y : Indexed rel} (xy : Below x y) (h : rel i j) :
    Incl (x.get i) (y.get j) :=
  fun e he => y.respects h e (xy i e he)

end Indexed
end Kio.Prime.Normalization

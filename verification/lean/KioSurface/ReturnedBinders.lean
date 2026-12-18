import KioSurface.Visibility
import KioPrime.Nominal

namespace Kio.Surface.Ordinary.ReturnedBinders

open Kio.Prime Visibility
open Kio.Prime.Nominal (applyTypes)

/-- Ignore the leading universals when matching occurrences. A reference
    to the outermost argument has the largest index in this prefix. -/
def strip : Ty → Nat × Ty
  | .all _ b => let (n,t) := strip b; (n+1,t)
  | t => (0,t)

/-- The first occurrence proposes an argument. Replaying *all* brackets
    below checks repeated occurrences as well as fixed parts of the type. -/
def propose (slot : Nat) : Ty → Ty → Option Ty
  | .bound i, t => if i = slot then some t else none
  | .binary op l r, .binary op' a b =>
    if op = op' then (propose slot l a).or (propose slot r b) else none
  | _, _ => none

def candidates (source target : Ty) : Option (List Ty) :=
  let (n,body) := strip source
  (List.range n).reverse.mapM fun i => propose i body target

def replay (atoms : AtomKinds) (ks : List Kind) : Ty → List Ty → Option Ty
  | t, [] => some t
  | .all k b, x :: xs =>
    if kindOf atoms ks x = some k then replay atoms ks (substAt 0 x b) xs else none
  | _, _ => none

theorem valid (typed : HasType atoms ks ctx input s) (ok : replay atoms ks s xs = some t) :
    Specializes s xs t ∧ HasType atoms ks ctx (applyTypes input xs) t := by
  induction xs generalizing input s with
  | nil => cases ok; exact ⟨.done, typed⟩
  | cons x xs ih =>
    cases s <;> simp only [replay] at ok <;> try contradiction
    split at ok
    next kind =>
      rename_i k b
      have replace := subst_sound 0 x b
      obtain ⟨steps, result⟩ := ih (.tapp typed (kind_sound x kind) replace) ok
      exact ⟨.bracket replace steps, result⟩
    next => contradiction

def brackets (atoms : AtomKinds) (ks : List Kind) (source target : Ty) : Option (List Ty) :=
  if source = target then some []
  else if mono target then do
    let xs ← candidates source target
    guard (replay atoms ks source xs == some target)
    return xs
  else none

theorem whole (different : s ≠ .all k t) :
    brackets atoms ks s (.all k t) = none := by simp [brackets, different, mono]

theorem checked (ok : brackets atoms ks s t = some xs) :
    replay atoms ks s xs = some t ∧
    ((s = t ∧ xs = []) ∨ (mono s = false ∧ mono t = true ∧ xs ≠ [])) := by
  unfold brackets at ok
  split at ok
  next same =>
    cases ok
    subst t
    exact ⟨rfl, .inl ⟨rfl, rfl⟩⟩
  next ne =>
    split at ok
    next closed =>
      simp only [Bind.bind, Pure.pure, Option.bind_eq_some_iff, Option.some.injEq] at ok
      obtain ⟨xs, _, ⟨⟩, pass, rfl⟩ := ok
      simp [guard] at pass
      refine ⟨pass, .inr ⟨?_, closed, ?_⟩⟩
      · cases xs with
        | nil => cases pass; contradiction
        | cons => cases s <;> simp [mono, replay] at pass ⊢
      · intro empty
        rw [empty, replay] at pass
        exact ne (Option.some.inj pass)
    next => contradiction

def arrows (a b c : Ty) := Ty.binary .arrow a (.binary .arrow b c)

def selector := Ty.all .star (.all .star (arrows (.bound 1) (.bound 0) (.bound 1)))

/-- The second argument can itself contain caller variables. The first
    argument is raised under the second binder and restored on exit. -/
theorem unique (a b c : Ty) (args : List Ty) :
    Specializes selector args (arrows a b c) ↔ args = [a,b] ∧ c = a := by
  rw [← specialize_iff]
  match args with
  | [] | [_] => simp [selector, specialize, applyOne, substAt, arrows]
  | _ :: _ :: [] =>
    simp [selector, specialize, applyOne, arrows, substAt, subst_lift]
    constructor
    · rintro ⟨rfl, rfl, rfl⟩; exact ⟨⟨rfl,rfl⟩,rfl⟩
    · rintro ⟨⟨rfl,rfl⟩,rfl⟩; exact ⟨rfl,rfl,rfl⟩
  | _ :: _ :: _ :: _ => simp [selector, specialize, applyOne, substAt, arrows]

theorem solve (ka : kindOf atoms ks a = some .star) (kb : kindOf atoms ks b = some .star)
    (ma : mono a = true) (mb : mono b = true) (mc : mono c = true) :
    brackets atoms ks selector (arrows a b c) = if c = a then some [a,b] else none := by
  have inputs : candidates selector (arrows a b c) = some [a,b] := rfl
  have good : replay atoms ks selector [a,b] = some (arrows a b a) := by
    simp [selector, replay, ka, kb, arrows, substAt, subst_lift]
  have ne : selector ≠ arrows a b c := by simp [arrows, selector]
  have done : mono (arrows a b c) = true := by simp [mono, arrows, ma, mb, mc]
  rw [brackets, ite_eq_right ne, ite_eq_left done, inputs]
  by_cases same : c = a
  · subst c; simp [good, guard]
  · simp [good, guard, arrows, same, Ne.symm same]

structure Route where
  seen : Ty
  supplied : Ty
  inside : List Ty
  middle : List Ty
  outside : List Ty

def choose (atoms : AtomKinds) (ks : List Kind) (s target : Ty)
    (outer inner : Option Ty) : Option Route := do
  let seen ← header outer inner (some target) (some s)
  let supplied := (early outer (some target)).getD seen
  guard (supportedArgument (some seen) seen)
  guard (supportedArgument (some supplied) supplied)
  guard (kindOf atoms ks supplied == some .star)
  return ⟨seen, supplied, ← brackets atoms ks s seen,
    ← brackets atoms ks seen supplied, ← brackets atoms ks supplied target⟩

def term (f input : Term) (r : Route) :=
  applyTypes (call f r.supplied
    (applyTypes (invoke (applyTypes input r.inside)) r.middle)) r.outside

structure Stages (atoms : AtomKinds) (ks : List Kind) (s target : Ty) (r : Route) : Prop where
  inside : brackets atoms ks s r.seen = some r.inside
  middle : brackets atoms ks r.seen r.supplied = some r.middle
  outside : brackets atoms ks r.supplied target = some r.outside

theorem stages (ok : choose atoms ks s target outer inner = some r) :
    header outer inner (some target) (some s) = some r.seen ∧
    (early outer (some target)).getD r.seen = r.supplied ∧
    kindOf atoms ks r.supplied = some .star ∧ Stages atoms ks s target r := by
  simp only [choose, Bind.bind, Pure.pure, Option.bind_eq_some_iff, Option.some.injEq] at ok
  obtain ⟨seen, view, ⟨⟩, _, ⟨⟩, _, ⟨⟩, k, _, a, _, b, _, c, rfl⟩ := ok
  simp [guard] at k
  exact ⟨view, rfl, k, a, b, c⟩

/-- If the result changes, exactly one site consumes the entire list of
    brackets. Once a monotype is reached no later site can move. -/
theorem location (ok : choose atoms ks s target outer inner = some r) :
    (s = target ∧ r.seen = s ∧ r.supplied = s ∧ r.inside = [] ∧
      r.middle = [] ∧ r.outside = []) ∨
    (mono s = false ∧ mono target = true ∧
      ∃ xs, brackets atoms ks s target = some xs ∧ xs ≠ [] ∧
        ((r.seen = target ∧ r.supplied = target ∧
            r.inside = xs ∧ r.middle = [] ∧ r.outside = []) ∨
         (r.seen = s ∧ r.supplied = target ∧
            r.inside = [] ∧ r.middle = xs ∧ r.outside = []) ∨
         (r.seen = s ∧ r.supplied = s ∧
            r.inside = [] ∧ r.middle = [] ∧ r.outside = xs))) := by
  obtain ⟨_, _, _, h⟩ := stages ok
  rcases (checked h.inside).2 with ⟨a, i⟩ | ⟨p, m, i⟩
  · rcases (checked h.middle).2 with ⟨b, j⟩ | ⟨p, m, j⟩
    · rcases (checked h.outside).2 with ⟨c, k⟩ | ⟨p, m, k⟩
      · exact .inl ⟨a.trans (b.trans c), a.symm, (a.trans b).symm, i, j, k⟩
      · rw [a, b]
        exact .inr ⟨p, m, _, h.outside, k, .inr (.inr ⟨rfl, rfl, i, j, rfl⟩)⟩
    · rcases (checked h.outside).2 with ⟨c, k⟩ | ⟨q, _⟩
      · rw [a, ← c]
        exact .inr ⟨p, m, _, h.middle, j, .inr (.inl ⟨rfl, rfl, i, rfl, k⟩)⟩
      · simp [m] at q
  · rcases (checked h.middle).2 with ⟨b, j⟩ | ⟨q, _⟩
    · rcases (checked h.outside).2 with ⟨c, k⟩ | ⟨q, _⟩
      · rw [← c, ← b]
        exact .inr ⟨p, m, _, h.inside, i, .inl ⟨rfl, rfl, rfl, j, k⟩⟩
      · simp [← b, m] at q
    · simp [m] at q

theorem sound (sig : HasType atoms ks ctx f scheme)
    (body : HasType atoms ks (.unit :: ctx) input s)
    (ok : choose atoms ks s target outer inner = some r) :
    Executes (some r.seen) inspect ⟨.invoke, []⟩ ∧
    HasType atoms ks (.unit :: ctx) (applyTypes input r.inside) r.seen ∧
    HasType atoms ks ctx (term f input r) target := by
  obtain ⟨_, _, k, phases⟩ := stages ok
  have first := (valid body (checked phases.inside).1).2
  have forced : HasType atoms ks ctx (invoke (applyTypes input r.inside)) r.seen :=
    .app (.lam .unit first) .unit
  have middle := (valid forced (checked phases.middle).1).2
  have value : HasType atoms ks ctx _ r.supplied :=
    .app (.tapp sig (kind_sound _ k) (.binary .here .here)) middle
  exact ⟨(prepareMacro_iff.mp (reading _)).1, first, (valid value (checked phases.outside).1).2⟩

end Kio.Surface.Ordinary.ReturnedBinders

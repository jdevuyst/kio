import KioPrime.Linkage

namespace Kio.Prime.Normalization.Payloads
open Nominal.Payload (count)
open Component Linkage

variable {M P : Type} {ar : M → Nat} {pick : Nat → Option M}

/-- A resolved payload has one origin for each occurrence. The two indices
    count enclosing local binders and pending type arguments. Recursive
    references carry their declaration slot and all public arguments. -/
inductive Field (ar : M → Nat) (pick : Nat → Option M) (P : Type) : Nat → Nat → Type where
  | unit : Field ar pick P n 0
  | bottom : Field ar pick P n 0
  | external (i : Nat) : pick i = none → Field ar pick P n r
  | param (j : P) : Field ar pick P n 0
  | bound (i : Fin n) : Field ar pick P n r
  | arrow : Field ar pick P n 0 → Field ar pick P n 0 → Field ar pick P n 0
  | product : Field ar pick P n 0 → Field ar pick P n 0 → Field ar pick P n 0
  | sum : Field ar pick P n 0 → Field ar pick P n 0 → Field ar pick P n 0
  | apply : Field ar pick P n (r+1) → Field ar pick P n 0 → Field ar pick P n r
  | all (k : Kind) : Field ar pick P (n+1) 0 → Field ar pick P n 0
  | member (i : Nat) (m : M) : pick i = some m →
      (Fin (ar m) → Field ar pick P n 0) → Field ar pick P n 0

def code (args : P → Ty) : Field ar pick P n r → Ty
  | .unit => .unit
  | .bottom => .bottom
  | .external i _ => .atom i
  | .param j => raiseBy n (args j)
  | .bound i => .bound i.val
  | .arrow l r => .binary .arrow (code args l) (code args r)
  | .product l r => .binary .product (code args l) (code args r)
  | .sum l r => .binary .sum (code args l) (code args r)
  | .apply l r => .binary .apply (code args l) (code args r)
  | .all k body => .all k (code args body)
  | .member i _ _ xs => application (.atom i) (List.ofFn fun j => code args (xs j))

def equation (a : Env) : Field ar pick P n r → Tree ar P
  | .unit => .constant trivial
  | .bottom => .constant (fun _ => Candidate.meet id)
  | .external i _ => .constant (a i)
  | .param j => .param j
  | .bound i => .bound i.val
  | .arrow l r => .arrow (equation a l) (equation a r)
  | .product l r => .product (equation a l) (equation a r)
  | .sum l r => .sum (equation a l) (equation a r)
  | .apply l r => .apply (equation a l) (equation a r)
  | .all _ body => .all (equation a body)
  | .member _ m _ xs => .member m fun j => .proper (equation a (xs j))

theorem agrees (f : Field ar pick P n r) (args : P → Ty) (a : Env) :
    Fits pick a args n r (code args f) (equation a f) := by
  induction f with
  | unit => exact .unit
  | bottom => exact .bottom
  | external i h => exact .external h
  | param j => exact .param
  | bound i => exact .bound i.isLt
  | arrow _ _ ih jh => exact .arrow ih jh
  | product _ _ ih jh => exact .product ih jh
  | sum _ _ ih jh => exact .sum ih jh
  | apply _ _ ih jh => exact .apply ih jh
  | all _ _ ih => exact .all ih
  | member i m h xs ih =>
    apply Fits.member h (List.length_ofFn)
    intro j
    simpa only [List.getElem_ofFn, Fin.eta] using ih j

def hide (ks : List Kind) (t : Ty) : Nominal.Payload :=
  ks.foldr Nominal.Payload.bind (.body t)

theorem hidden (ks : List Kind) (t : Ty) :
    count (hide ks t) = ks.length ∧ inner (hide ks t) = t := by
  induction ks with
  | nil => exact ⟨rfl, rfl⟩
  | cons k ks ih => exact ⟨congrArg Nat.succ ih.1, ih.2⟩

theorem signature (ks : List Kind) (t result : Ty) :
    (hide ks t).scheme result =
      ks.foldr Ty.all (.binary .arrow t (raiseBy ks.length result)) := by
  have lift (n : Nat) (v : Ty) : raiseBy n (liftAt 0 v) = raiseBy (n+1) v := by
    induction n with
    | zero => rfl
    | succ n ih => exact congrArg (liftAt 0) ih
  induction ks generalizing result with
  | nil => rfl
  | cons k ks ih =>
    change Ty.all k ((hide ks t).scheme (liftAt 0 result)) =
      Ty.all k (ks.foldr Ty.all (.binary .arrow t (raiseBy (ks.length+1) result)))
    rw [ih, lift]

structure Row (ar : M → Nat) (pick : Nat → Option M) (m : M) where
  slot : Nat
  found : pick slot = some m
  witnesses : List Kind
  field : Field ar pick (Fin (ar m)) witnesses.length 0

abbrev Table (ar : M → Nat) (pick : Nat → Option M) := (m : M) → Row ar pick m

theorem layoutOf (ks : List Kind) (t : Ty) (e : Tree ar P) :
    (if ks.isEmpty then e else .hide ks.length e) = shapeFor (hide ks t) e := by
  cases ks with
  | nil => rfl
  | cons k ks =>
    change Tree.hide (ks.length + 1) e = .hide (count (hide ks t) + 1) e
    rw [(hidden ks t).1]

def bodies (rows : Table ar pick) (a : Env) : Body ar := fun m =>
  let t := equation a (rows m).field
  if (rows m).witnesses.isEmpty then t else .hide (rows m).witnesses.length t

def payload (row : Row ar pick m) (args : Fin (ar m) → Ty) :=
  hide row.witnesses (code args row.field)

def instanceType (row : Row ar pick m) (args : Fin (ar m) → Ty) :=
  application (.atom row.slot) (List.ofFn args)

theorem describes (rows : Table ar pick) (m : M) (args : Fin (ar m) → Ty) (a : Env) :
    Describes pick a (bodies rows a) (instanceType (rows m) args) (payload (rows m) args) := by
  refine .slot (e := equation a (rows m).field) (rows m).found List.length_ofFn ?_ ?_
  · unfold payload
    rw [(hidden _ _).1, (hidden _ _).2]
    simpa only [List.getElem_ofFn, Fin.eta] using agrees (rows m).field args a
  · exact layoutOf _ _ _

theorem exports (rows : Table ar pick) (m : M) (args : Fin (ar m) → Ty) (a : Env) :
    let t := instanceType (rows m) args
    let p := payload (rows m) args
    Provides pick a (bodies rows a) (p.scheme t) (makeBox (rows m).witnesses.length) ∧
    Provides pick a (bodies rows a) (.binary .arrow t (view p)) Primitive.unit := by
  have d := describes rows m args a
  refine ⟨?_, .project d⟩
  have h := Provides.intro _ d
  unfold payload at h
  rw [(hidden _ _).1] at h
  exact h

end Kio.Prime.Normalization.Payloads

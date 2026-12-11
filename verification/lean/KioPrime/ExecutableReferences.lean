import KioPrime.Execution

namespace Kio.Prime.Execution

/-- The term-position projection. Type annotations and type arguments have
    no leaves. A reference names a resolved declaration, even inside a closure. -/
inductive RefTree where
  | inert
  | localVar (index : Nat)
  | decl (id : Nat)
  | binder (body : RefTree)
  | both (left right : RefTree)
  deriving DecidableEq

end Kio.Prime.Execution

namespace Kio.Prime.Execution.RefTree

def Safe (allowed : Nat → Prop) : RefTree → Prop
  | .inert | .localVar _ => True
  | .decl i => allowed i
  | .binder b => Safe allowed b
  | .both l r => Safe allowed l ∧ Safe allowed r

def rename (ρ : Nat → Nat) : RefTree → RefTree
  | .inert => .inert
  | .localVar i => .localVar (ρ i)
  | .decl i => .decl i
  | .binder b => .binder (rename (fun | 0 => 0 | n+1 => ρ n + 1) b)
  | .both l r => .both (rename ρ l) (rename ρ r)

theorem safeRename (t : RefTree) (ρ : Nat → Nat) :
    Safe P (rename ρ t) ↔ Safe P t := by
  induction t generalizing ρ <;> simp_all [rename, Safe]

def subst (σ : Nat → RefTree) : RefTree → RefTree
  | .inert => .inert
  | .localVar i => σ i
  | .decl i => .decl i
  | .binder b => .binder (subst (fun | 0 => .localVar 0 | n+1 => rename Nat.succ (σ n)) b)
  | .both l r => .both (subst σ l) (subst σ r)

theorem safeSubst (t : RefTree) (safe : Safe P t)
    (args : ∀ n, Safe P (σ n)) : Safe P (subst σ t) := by
  induction t generalizing σ with
  | inert | decl => exact safe
  | localVar i => exact args i
  | binder b ih =>
    apply ih safe
    intro n
    cases n with
    | zero => trivial
    | succ n => exact (safeRename _ _).2 (args n)
  | both l r il ir => exact ⟨il safe.1 args, ir safe.2 args⟩

/-- Operations on executable references performed by head rules. Selection
    can discard subtrees, construction can duplicate them, and beta can
    substitute under binders. This deliberately forgets types and CBV order. -/
inductive Derives (source : RefTree) : RefTree → Prop where
  | original : Derives source source
  | inert : Derives source .inert
  | localVar : Derives source (.localVar i)
  | body : Derives source (.binder b) → Derives source b
  | left : Derives source (.both l r) → Derives source l
  | right : Derives source (.both l r) → Derives source r
  | binder : Derives source b → Derives source (.binder b)
  | both : Derives source l → Derives source r → Derives source (.both l r)
  | rename : Derives source b → Derives source (RefTree.rename ρ b)
  | subst : Derives source b → (∀ i, Derives source (σ i)) → Derives source (RefTree.subst σ b)

theorem Derives.preserves (d : Derives source target) (h : Safe P source) : Safe P target := by
  induction d with
  | original => exact h
  | inert | localVar => trivial
  | body _ ih | binder _ ih => exact ih
  | left _ ih => exact ih.1
  | right _ ih => exact ih.2
  | both _ _ l r => exact ⟨l, r⟩
  | rename _ ih => exact (safeRename _ _).2 ih
  | subst _ _ body args => exact safeSubst _ body args

/-- Executable operands of the contractions in Prime §3.1, after dropping
    their fixed primitive heads and type operands. Dynamic handlers and
    payloads retain their complete trees. Scalar let has the same binding
    operation as lambda application. -/
inductive Contracts : RefTree → RefTree → Prop where
  | beta : Contracts (.both (.binder b) x) (subst (fun | 0 => x | i+1 => .localVar i) b)
  | letE : Contracts (.both x (.binder b)) (subst (fun | 0 => x | i+1 => .localVar i) b)
  | typeBeta : Contracts b b
  | seq : Contracts (.both .inert b) b
  | fst : Contracts (.both a b) a
  | snd : Contracts (.both a b) b
  | leftEither : Contracts (.both x (.both l r)) (.both l x)
  | rightEither : Contracts (.both x (.both l r)) (.both r x)
  | project : Contracts payload payload
  | projectExists : Contracts payload (.binder (.both (.localVar 0) (rename Nat.succ payload)))
  | ifTrue : Contracts (.both .inert (.both l r)) (.both l .inert)
  | ifFalse : Contracts (.both .inert (.both l r)) (.both r .inert)
  | boolKeep : Contracts (.both left thunk) left
  | boolForce : Contracts (.both left thunk) (.both thunk .inert)

theorem Contracts.derives (c : Contracts a b) : Derives a b := by
  cases c with
  | beta =>
    apply Derives.subst (.body (.left .original))
    intro i
    cases i with
    | zero => exact .right .original
    | succ => exact .localVar
  | letE =>
    apply Derives.subst (.body (.right .original))
    intro i
    cases i with
    | zero => exact .left .original
    | succ => exact .localVar
  | typeBeta | project => exact .original
  | seq | snd => exact .right .original
  | fst | boolKeep => exact .left .original
  | leftEither => exact .both (.left (.right .original)) (.left .original)
  | rightEither => exact .both (.right (.right .original)) (.left .original)
  | projectExists => exact .binder (.both .localVar (.rename .original))
  | ifTrue => exact .both (.left (.right .original)) .inert
  | ifFalse => exact .both (.right (.right .original)) .inert
  | boolForce => exact .both (.right .original) .inert

/-- A CBV context can retain a sibling or surround the hole by a binder.
    Declaration lookup exposes a previously resolved body. -/
inductive Move (bodyOf : Nat → Option RefTree) : RefTree → RefTree → Prop where
  | head : Derives a b → Move bodyOf a b
  | lookup : bodyOf i = some b → Move bodyOf (.decl i) b
  | left : Move bodyOf a b → Move bodyOf (.both a c) (.both b c)
  | right : Move bodyOf a b → Move bodyOf (.both c a) (.both c b)
  | binder : Move bodyOf a b → Move bodyOf (.binder a) (.binder b)

theorem Move.preserves (d : Move bodyOf a b)
    (defs : ∀ i body, P i → bodyOf i = some body → Safe P body) (h : Safe P a) :
    Safe P b := by
  induction d with
  | head edge => exact edge.preserves h
  | lookup eqn => exact defs _ _ h eqn
  | left _ ih => exact ⟨ih h.1, h.2⟩
  | right _ ih => exact ⟨h.1, ih h.2⟩
  | binder _ ih => exact ih h

inductive Mentions (id : Nat) : RefTree → Prop where
  | decl : Mentions id (.decl id)
  | binder : Mentions id b → Mentions id (.binder b)
  | left : Mentions id l → Mentions id (.both l r)
  | right : Mentions id r → Mentions id (.both l r)

theorem Mentions.allowed {id : Nat} (m : Mentions id t) (h : Safe P t) : P id := by
  induction m with
  | decl => exact h
  | binder _ ih => exact ih h
  | left _ ih => exact ih h.1
  | right _ ih => exact ih h.2

/-- An executable dependency can follow arbitrarily many declaration bodies. -/
inductive Depends (bodyOf : Nat → Option RefTree) (id : Nat) : RefTree → Prop where
  | direct : Mentions id t → Depends bodyOf id t
  | through : Mentions name t → bodyOf name = some b → Depends bodyOf id b → Depends bodyOf id t

theorem Depends.allowed {id : Nat} (d : Depends bodyOf id t)
    (defs : ∀ i b, P i → bodyOf i = some b → Safe P b) (h : Safe P t) : P id := by
  induction d with
  | direct m => exact m.allowed h
  | through m found _ ih => exact ih (defs _ _ (m.allowed h) found)

def HostFree (bodyOf : Nat → Option RefTree) (host : Nat → Prop) (t : RefTree) :=
  ∀ i, host i → ¬ Depends bodyOf i t

theorem pureHostFree (classes : ∀ i, host i → ¬ allowed i)
    (checked : ∀ i b, allowed i → bodyOf i = some b → Safe allowed b)
    (pureBody : Safe allowed t) : HostFree bodyOf host t :=
  fun i h dep => classes i h (dep.allowed checked pureBody)

private theorem safeOfMentions (t : RefTree) (allowed : ∀ i, Mentions i t → P i) : Safe P t := by
  induction t with
  | inert | localVar => trivial
  | decl => exact allowed _ .decl
  | binder _ ih => exact ih fun i m => allowed i (.binder m)
  | both _ _ l r => exact ⟨l fun i m => allowed i (.left m), r fun i m => allowed i (.right m)⟩

private theorem reachableSafe (h : HostFree bodyOf host t) :
    Safe (fun n => HostFree bodyOf host (.decl n)) t := by
  apply safeOfMentions
  intro n seen i isHost dep
  apply h i isHost
  cases dep with
  | direct m => cases m; exact .direct seen
  | through m found rest => cases m; exact .through seen found rest

theorem Move.hostFree (d : Move bodyOf a b) (h : HostFree bodyOf host a) :
    HostFree bodyOf host b := by
  let P := fun n => HostFree bodyOf host (.decl n)
  have closedDefs : ∀ i body, P i → bodyOf i = some body → Safe P body := by
    intro i body ok found
    apply reachableSafe
    exact fun j hj dep => ok j hj (.through .decl found dep)
  apply pureHostFree (allowed := P) _ closedDefs (d.preserves closedDefs (reachableSafe h))
  exact fun i hi ok => ok i hi (.direct .decl)

end Kio.Prime.Execution.RefTree

namespace Kio.Prime.Execution

/-- Full-language interface. The simulation concerns just executable references.
    CBV progress identifies an actual opaque dependency in its third case. -/
theorem closedHostFreeReturns {Term Ty : Type} {step : Term → Term → Prop}
    {typed : Term → Ty → Prop} {value : Term → Prop} {refs : Term → RefTree}
    {e : Term} {t : Ty}
    {bodyOf : Nat → Option RefTree} {host : Nat → Prop}
    (projection : ∀ {a b}, step a b → RefTree.Move bodyOf (refs a) (refs b))
    (preserve : ∀ {a b t}, step a b → typed a t → typed b t)
    (progress : ∀ {a t}, typed a t → value a ∨ (∃ b, step a b) ∨
      ∃ i, host i ∧ RefTree.Depends bodyOf i (refs a))
    (sn : Acc (fun b a => step a b) e) (h : typed e t) (safe : RefTree.HostFree bodyOf host (refs e)) :
    ∃ v, Steps step e v ∧ value v ∧ typed v t := by
  induction sn with
  | intro a _ ih =>
    rcases progress h with v | ⟨b, s⟩ | ⟨i, isHost, dep⟩
    · exact ⟨a, .done, v, h⟩
    · obtain ⟨v, rest, val, ty⟩ := ih b s (preserve s h) ((projection s).hostFree safe)
      exact ⟨v, .next s rest, val, ty⟩
    · exact (safe i isHost dep).elim

end Kio.Prime.Execution

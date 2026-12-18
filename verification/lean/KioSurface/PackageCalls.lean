import KioSurface.Formation

namespace Kio.Backend.PackageCalls

open Body Signatures Delivery
open Formation (Program calls)
open Typed (Shape)
open Typed.Erasure (Subst subst)
open Package (readKey)

variable {A B E H P Q S X : Type}

def compose (outer inner : Subst) : Subst := fun i => subst outer (inner i)

theorem twice (outer inner : Subst) (t : Shape) :
    subst outer (subst inner t) = subst (compose outer inner) t := by
  induction t <;> simp_all [subst, compose]

def bindArgs (defaultValue : A) (xs : List A) : Env A :=
  xs.foldr push (fun _ => defaultValue)

theorem bindings {r : Relation A B} (packet : Packet r ts xs ys) (a : A) (b : B) :
    Matches r ts (bindArgs a xs) (bindArgs b ys) := by
  induction packet with
  | nil => intro j u h; simp at h
  | cons h _ ih => exact enter ih h

theorem forward (outer inner : Subst) {r : Relation A B} {ts : Layout}
    (packet : Packet (instanceOf outer r) (ts.map (subst inner)) xs ys) :
    Packet r (ts.map (subst (compose outer inner))) xs ys := by
  induction ts generalizing xs ys with
  | nil => cases packet; exact .nil
  | cons t ts ih =>
    rw [List.map_cons] at packet
    cases packet with
    | cons h rest =>
      unfold instanceOf at h
      rw [twice] at h
      exact .cons h (ih rest)

/-- Only calls to package declarations consume depth. An exhausted
    call has a distinct answer, separate from every host exception. -/
def stop : Run S (Option E) A := fun s => ⟨[], s, .error none⟩

abbrev Engine (P X S E A : Type) := Ops P X S (Option E) A

def connect (localOps : Engine P X S E A) (fallback : A)
    (run : Engine (P ⊕ Nat) X S E A → Env A → X → Run S (Option E) A)
    (lookup : Nat → Option X) : Nat → Engine (P ⊕ Nat) X S E A
  | 0 => ⟨localOps.close, localOps.split, Sum.elim localOps.op (fun _ _ => stop)⟩
  | limit + 1 =>
    let prev := connect localOps fallback run lookup limit
    ⟨localOps.close, localOps.split, Sum.elim localOps.op fun key args =>
      match lookup key with
      | none => stop
      | some body => run prev (bindArgs fallback args) body⟩

abbrev Input (P S E A : Type) := Engine P (Expr (P ⊕ Nat)) S E A
abbrev Output (Q H E B : Type) := Engine Q (Code (Q ⊕ Nat)) H E B

def source (s : Input P S E A) (a : A) (ds : Program P) :=
  connect s a eval (fun k => (ds k).map Export.value)

def native (n : Output Q H E B) (b : B) (ps : List (Page (Q ⊕ Nat))) :=
  connect n b execute (fun k => readKey k (ps.flatMap Page.code))

variable {s : Input P S E A} {n : Output Q H E B}
    {heap : S → H → Prop} {r : Relation A B} {ops : Operations P}
    {tag : P → Q} {key : Nat → Nat} {ds : Program P} {ps : List (Page (Q ⊕ Nat))}

/-- Local rules concern the host primitives, choice and closure capture.
    No rule assumes correctness of a call to another generated body. -/
structure Local (s : Input P S E A) (n : Output Q H E B) (tag : P → Q) (key : Nat → Nat)
    (ops : Operations P) (ds : Program P) (heap : S → H → Prop) (r : Relation A B) : Prop where
  primitive : ∀ σ p ts t, ops p ts t → ∀ xs ys, Packet (instanceOf σ r) ts xs ys →
    Agree heap (r (subst σ t)) (s.op p xs) (n.op (tag p) ys)
  split : ∀ x y a b, r (.choice x y) a b →
    (s.split a).1 = (n.split b).1 ∧
    r (if (s.split a).1 then x else y) (s.split a).2 (n.split b).2
  capture : ∀ σ ts x y body e f, Checks (calls ops ds) (x :: ts) body y →
    Matches (instanceOf σ r) ts e f →
    r (.arrow (subst σ x) (subst σ y)) (s.close body e) (n.close (emit (Sum.map tag key) body) f)

def Published (ds : Program P) (ops : Operations P) (tag : P → Q) (key : Nat → Nat)
    (ps : List (Page (Q ⊕ Nat))) (S H E A B : Type) :=
  ∀ i d, ds i = some d →
    Delivered (S:=S) (H:=H) (E:=Option E) (A:=A) (B:=B)
      (key i) d (calls ops ds) (Sum.map tag key) ps

theorem entered (ready : Published ds ops tag key ps S H E A B) (hit : ds i = some d)
    (s : Input P S E A) (n : Output Q H E B) (a : A) (b : B) (xs : List A) (ys : List B)
    (limit : Nat) :
    (source s a ds (limit + 1)).op (.inr i) xs =
      eval (source s a ds limit) (bindArgs a xs) d.value ∧
    (native n b ps (limit + 1)).op (.inr (key i)) ys =
      execute (native n b ps limit) (bindArgs b ys) (compileBody (Sum.map tag key) d) := by
  have load := (ready i d hit).2.1
  simp only [source, native, connect, Sum.elim_inr, hit, Option.map_some, load, compileBody, and_self]

theorem rules (ok : Local s n tag key ops ds heap r)
    (ready : Published ds ops tag key ps S H E A B) (a : A) (b : B) (limit : Nat) :
    ∀ σ, Rules (source s a ds limit) (native n b ps limit)
      (Sum.map tag key) (calls ops ds) heap (instanceOf σ r) := by
  induction limit <;> intro σ <;> constructor
  case zero.op =>
    intro p ts t decl xs ys args
    cases p with
    | inl p => exact ok.primitive σ p ts t decl xs ys args
    | inr _ => exact fun _ _ h => ⟨rfl, h, rfl⟩
  case succ.op limit ih =>
    intro p ts t decl xs ys args
    cases p with
    | inl p => exact ok.primitive σ p ts t decl xs ys args
    | inr i =>
      obtain ⟨d, τ, hit, eq⟩ := decl
      obtain ⟨rfl,rfl⟩ := Prod.mk.inj eq
      obtain ⟨left, right⟩ := entered ready hit s n a b xs ys limit
      simp only [Sum.map_inr, left, right, instanceOf, twice]
      exact (ready i d hit).2.2 (compose σ τ) _ _ heap r (ih _)
        _ _ (bindings (forward σ τ (ts := d.parameters) args) a b)
  case zero.split | succ.split =>
    intro x y v w h
    by_cases choice : (s.split v).1 = true <;>
      simpa [instanceOf, source, native, connect, choice] using ok.split (subst σ x) (subst σ y) v w h
  case zero.save | succ.save =>
    exact fun ts x y body e f typing env _ => ok.capture σ ts x y body e f typing env

theorem invoke (ok : Local s n tag key ops ds heap r)
    (ready : Published ds ops tag key ps S H E A B) (a : A) (b : B)
    (hit : ds i = some d) (σ : Subst)
    (packet : Packet r (d.parameters.map (subst σ)) xs ys) (limit : Nat) :
    Agree heap (r (subst σ d.result))
      ((source s a ds (limit + 1)).op (.inr i) xs)
      ((native n b ps (limit + 1)).op (.inr (key i)) ys) := by
  obtain ⟨left, right⟩ := entered ready hit s n a b xs ys limit
  rw [left, right]
  exact (ready i d hit).2.2 σ _ _ heap r (rules ok ready a b limit σ) _ _ (bindings packet a b)

end Kio.Backend.PackageCalls

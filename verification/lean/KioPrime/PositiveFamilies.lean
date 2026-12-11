import KioPrime.Variance

namespace Kio.Prime.Positivity

/-- Applying a function to more possible inputs is a stronger obligation.
    Any independent candidate condition on the function is retained. -/
def arrow (application : T → T → T) (condition domain result : T → Prop) (f : T) : Prop :=
  condition f ∧ ∀ x, domain x → result (application f x)

theorem arrow_variance (application : T → T → T) (condition a a' b b' : T → Prop)
    (domain : ∀ x, a' x → a x) (result : ∀ x, b x → b' x) (f : T) :
    arrow application condition a b f → arrow application condition a' b' f :=
  fun ⟨ok, act⟩ => ⟨ok, fun x hx => result _ (act x (domain x hx))⟩

/-- Universal and existential witness interpretations preserve inclusion
    when the body does so for every witness. -/
theorem witness_variance {p q : W → T → Prop} (h : ∀ w x, p w x → q w x) (x : T) :
    ((∀ w, p w x) → ∀ w, q w x) ∧ ((∃ w, p w x) → ∃ w, q w x) :=
  ⟨fun hp w => h w x (hp w), fun ⟨w, hp⟩ => ⟨w, h w x hp⟩⟩

/-- Each member has its own checked payload. Changing indexing arguments
    and witness interpretations requires a corresponding interpretation
    of the resolved operators and their slot variances. -/
theorem group_leastFixed (m : Interpretation Op A slots le)
    (payload : Member → Payload Member Op) (ok : ∀ i, check slots .pos (payload i) = true)
    (refl : ∀ x, le x x) (trans : ∀ {a b c}, le a b → le b c → le a c)
    (antisymm : ∀ {a b}, le a b → le b a → a = b)
    (meet : (A → Prop) → A)
    (lower : ∀ p x, p x → le (meet p) x)
    (greatest : ∀ p x, (∀ y, p y → le x y) → le x (meet p)) :
    ∃ x : Member → A,
      (∀ i, denote m x (payload i) = x i) ∧
      ∀ y : Member → A, (∀ i, le (denote m y (payload i)) (y i)) → ∀ i, le (x i) (y i) := by
  let transform (f : Member → A) (i : Member) := denote m f (payload i)
  let pre (y : Member → A) := ∀ i, le (transform y i) (y i)
  let values (i : Member) (a : A) := ∃ y, pre y ∧ y i = a
  let x (i : Member) := meet (values i)
  have mono {a b : Member → A} (ab : ∀ i, le (a i) (b i)) :
      ∀ i, le (transform a i) (transform b i) :=
    fun i => positive_monotone m refl _ (ok i) _ _ ab
  have least (y : Member → A) (hy : pre y) (i : Member) : le (x i) (y i) :=
    lower (values i) (y i) ⟨y, hy, rfl⟩
  have closed : pre x := by
    intro i
    apply greatest
    rintro _ ⟨y, hy, rfl⟩
    exact trans (mono (least y hy) i) (hy i)
  exact ⟨x, fun i => antisymm (closed i) (least (transform x) (mono closed) i), least⟩

end Kio.Prime.Positivity

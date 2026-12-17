import KioSurface.Fuel

namespace Kio.AliasExpansion

open StructuralRecursion.Fuel

inductive SortK where
  | base
  | arrow (arg result : SortK)

/-- Only application and transparent references can redirect the walk.
    Rigid includes the structural constructors and protected variables.
    Formal indices are local to one transparent declaration. -/
inductive Term where
  | rigid
  | neutral
  | formal (i : Nat)
  | alias (i : Nat)
  | app (f x : Term)

structure Alias where
  params : List SortK
  result : SortK
  body : Term

abbrev Table := List Alias

inductive View where
  | close (t : Term) (env : List View)

variable {defs : Table}

inductive Typed (defs : Table) (before : Nat) (params : List SortK) : Term → SortK → Prop
  | rigid : Typed defs before params .rigid k
  | neutral : Typed defs before params .neutral k
  | formal : params[i]? = some k → Typed defs before params (.formal i) k
  | alias : i < before → defs[i]? = some d →
      Typed defs before params (.alias i) (d.params.foldr SortK.arrow d.result)
  | app : Typed defs before params f (.arrow a b) → Typed defs before params x a →
      Typed defs before params (.app f x) b

def Ordered (defs : Table) :=
  ∀ i d, defs[i]? = some d → Typed defs i d.params d.body d.result

mutual
  inductive Expand (defs : Table) : View → List View → Node → Prop
    | rigid : Children defs xs ns → Expand defs (.close .rigid env) xs (.branch ns)
    | neutral : Expand defs (.close .neutral env) xs .neutral
    | formal : env[i]? = some x → Expand defs x xs t →
        Expand defs (.close (.formal i) env) xs t
    | app : Expand defs (.close f env) (.close x env :: xs) t →
        Expand defs (.close (.app f x) env) xs t
    | partialHead : defs[i]? = some d → xs.length < d.params.length →
        Children defs xs ns → Expand defs (.close (.alias i) env) xs (.branch ns)
    | full : defs[i]? = some d → d.params.length ≤ xs.length →
        Expand defs (.close d.body (xs.take d.params.length)) (xs.drop d.params.length) t →
        Expand defs (.close (.alias i) env) xs t
  inductive Children (defs : Table) : List View → List Node → Prop
    | nil : Children defs [] []
    | cons : Expand defs x [] n → Children defs xs ns → Children defs (x :: xs) (n :: ns)
end

def Finishes (defs : Table) (c : View) (xs : List View) := ∃ t, Expand defs c xs t

/-- Even partial applications must terminate. A later application may
    expose a body behind a partial head. -/
def Good (defs : Table) (c : View) (xs : List View) : SortK → Prop
  | .base => Finishes defs c xs
  | .arrow a b => Finishes defs c xs ∧
      ∀ x, Good defs x [] a → Good defs c (xs ++ [x]) b

theorem done (h : Good defs c xs k) : Finishes defs c xs := by
  cases k <;> simp_all [Good]

theorem rewind (step : ∀ more t, Expand defs v (ys ++ more) t →
    Expand defs u (xs ++ more) t) (good : Good defs v ys k) : Good defs u xs k := by
  have halt : Finishes defs u xs := by
    obtain ⟨t, h⟩ := done good
    exact ⟨t, by simpa using step [] t (by simpa using h)⟩
  induction k generalizing xs ys with
  | base => exact halt
  | arrow a b _ ih =>
    rw [Good] at good ⊢
    refine ⟨halt, fun x hx => ?_⟩
    have g := good.2 x hx
    refine ih (ys := ys ++ [x]) ?_ g ?_
    · intro more t h
      simp only [List.append_assoc] at h ⊢
      exact step _ _ h
    · obtain ⟨t, h⟩ := done g
      exact ⟨t, step [x] t h⟩

inductive Bound (defs : Table) : List SortK → List View → Prop where
  | nil : Bound defs [] []
  | cons : Good defs x [] k → Bound defs ks xs → Bound defs (k :: ks) (x :: xs)

theorem lengthOf (h : Bound defs ks xs) : xs.length = ks.length := by
  induction h <;> simp_all

theorem snoc (h : Bound defs ks xs) (good : Good defs x [] k) :
    Bound defs (ks ++ [k]) (xs ++ [x]) := by
  induction h with
  | nil => exact .cons good .nil
  | cons first _ ih => exact .cons first ih

theorem children (h : Bound defs ks xs) : ∃ ns, Children defs xs ns := by
  induction h with
  | nil => exact ⟨[], .nil⟩
  | cons first _ ih =>
    obtain ⟨n, a⟩ := done first
    obtain ⟨ns, b⟩ := ih
    exact ⟨n :: ns, .cons a b⟩

theorem lookup {i : Nat} (h : Bound defs ks xs) (slot : ks[i]? = some k) :
    ∃ x, xs[i]? = some x ∧ Good defs x [] k := by
  induction h generalizing i with
  | nil => simp at slot
  | cons first _ ih =>
    cases i with
    | zero =>
      simp at slot
      subst k
      exact ⟨_, rfl, first⟩
    | succ i => exact ih (by simpa using slot)

theorem rigid (k : SortK) (h : Bound defs ks xs) :
    Good defs (.close .rigid env) xs k := by
  have base : Finishes defs (.close .rigid env) xs := by
    obtain ⟨_, hv⟩ := children h
    exact ⟨_, .rigid hv⟩
  induction k generalizing xs ks with
  | base => exact base
  | arrow a b _ ih =>
    rw [Good]
    refine ⟨base, fun x hx => ?_⟩
    have next := snoc h hx
    obtain ⟨ns, hn⟩ := children next
    exact ih next ⟨_, .rigid hn⟩

theorem neutral (k : SortK) : Good defs (.close .neutral env) xs k := by
  induction k generalizing xs with
  | base => exact ⟨_, .neutral⟩
  | arrow a b _ ih => exact ⟨⟨_, .neutral⟩, fun _ _ => ih⟩


/-- Saturation enters the declaration in its own environment. Only the
    suffix is supplied to its result. Underapplication visits its arguments
    as an ordinary path until there are enough to redirect. -/
theorem telescope {i : Nat} (entry : defs[i]? = some d)
    (body : ∀ args, Bound defs d.params args → Good defs (.close d.body args) [] d.result)
    (left : List SortK) (sep : seen ++ left = d.params) (ok : Bound defs seen xs) :
    Good defs (.close (.alias i) env) xs (left.foldr SortK.arrow d.result) := by
  induction left generalizing seen xs with
  | nil =>
    simp at sep
    subst seen
    simp only [List.foldr_nil]
    refine rewind ?_ (body xs ok)
    intro more t h
    have len := lengthOf ok
    apply Expand.full entry
    · simp [len]
    · rw [← len, List.take_left, List.drop_left]
      exact h
  | cons arg rest ih =>
    rw [List.foldr_cons, Good]
    constructor
    · obtain ⟨_, all⟩ := children ok
      refine ⟨_, .partialHead entry ?_ all⟩
      rw [← sep, lengthOf ok]
      simp
    · intro x hx
      exact ih (by simpa using sep) (snoc ok hx)

theorem localTerm (valid : Typed defs limit params term k)
    (aliases : ∀ (i : Nat) (d : Alias), i < limit → defs[i]? = some d →
      ∀ args, Bound defs d.params args → Good defs (.close d.body args) [] d.result)
    (bound : Bound defs params env) : Good defs (.close term env) [] k := by
  induction valid with
  | rigid => exact rigid _ .nil
  | neutral => exact neutral _
  | formal atSlot =>
    obtain ⟨_, here, good⟩ := lookup bound atSlot
    exact rewind (fun _ _ => .formal here) good
  | alias earlier atSlot =>
    exact telescope atSlot (aliases _ _ earlier atSlot) _ rfl .nil
  | app _ _ f x =>
    rw [Good] at f
    exact rewind (fun _ _ => .app) (f.2 _ x)

theorem termination (ord : Ordered defs) (limit : Nat)
    (valid : Typed defs limit params term k) (bound : Bound defs params env) :
    Good defs (.close term env) [] k := by
  induction limit using Nat.strongRecOn generalizing params term k env with
  | ind n ih =>
    refine localTerm valid ?_ bound
    intro i d smaller entry args ok
    exact ih i smaller (ord i d entry) ok

theorem reflected (ord : Ordered defs) (valid : Typed defs defs.length [] term k)
    (limit : Nat) (initial : Bool) :
    ∃ t, Expand defs (.close term []) [] t ∧
      bounded limit initial t = fit limit (measure initial t) := by
  obtain ⟨t, found⟩ := done (termination ord _ valid .nil)
  exact ⟨t, found, measured _ _ _⟩


theorem unique (first : Expand defs c xs t) :
    ∀ u, Expand defs c xs u → t = u := by
  induction first using Expand.rec
      (motive_2 := fun xs ns _ => ∀ ms, Children defs xs ms → ns = ms) with
  | rigid _ tail =>
    intro _ other
    cases other with | rigid children => rw [tail _ children]
  | neutral => intro _ other; cases other; rfl
  | formal atSlot _ ih =>
    intro _ other
    cases other with
    | formal there rest =>
      cases Option.some.inj (atSlot.symm.trans there)
      exact ih _ rest
  | app _ ih =>
    intro _ other
    cases other with | app h => exact ih _ h
  | partialHead entry short _ ih =>
    intro _ other
    cases other with
    | partialHead e _ rest => rw [ih _ rest]
    | full e full _ =>
      cases Option.some.inj (entry.symm.trans e)
      omega
  | full entry enough _ ih =>
    intro _ other
    cases other with
    | partialHead e short _ =>
      cases Option.some.inj (entry.symm.trans e)
      omega
    | full e _ rest =>
      cases Option.some.inj (entry.symm.trans e)
      exact ih _ rest
  | nil => rename_i other; cases other; rfl
  | cons _ _ a b =>
    rename_i other
    cases other with | cons h t => rw [a _ h, b _ t]


/-- Executable observer for comparisons. Exhausting the depth bound is
    inconclusive. Every successful answer must be the expansion above. -/
def observe (defs : Table) : Nat → View → List View → Option Node
  | 0, _, _ => none
  | n+1, .close t env, xs =>
    let next := observe defs n
    match t with
    | .rigid => (xs.mapM (fun v => next v [])).map Node.branch
    | .neutral => some .neutral
    | .formal i => env[i]?.bind fun v => next v xs
    | .app f x => next (.close f env) (.close x env :: xs)
    | .alias i =>
      defs[i]?.bind fun d =>
        if xs.length < d.params.length then
          (xs.mapM (fun v => next v [])).map Node.branch
        else next (.close d.body (xs.take d.params.length)) (xs.drop d.params.length)

theorem readChildren (f : View → Option Node)
    (ok : ∀ x t, f x = some t → Expand defs x [] t)
    (h : xs.mapM f = some ns) : Children defs xs ns := by
  induction xs generalizing ns with
  | nil => simp at h; subst ns; exact .nil
  | cons x rest ih =>
    rw [List.mapM_cons] at h
    obtain ⟨a, hx, ha⟩ := Option.bind_eq_some_iff.mp h
    obtain ⟨bs, hb, result⟩ := Option.bind_eq_some_iff.mp ha
    cases Option.some.inj result
    exact .cons (ok x a hx) (ih hb)

theorem sound (depth : Nat) (read : observe defs depth v xs = some t) :
    Expand defs v xs t := by
  induction depth generalizing v xs t with
  | zero => simp [observe] at read
  | succ n ih =>
    cases v with | close term env =>
    cases term with
    | rigid =>
      simp only [observe, Option.map_eq_some_iff] at read
      obtain ⟨ns, h, rfl⟩ := read
      exact .rigid (readChildren _ (fun _ _ => ih) h)
    | neutral =>
      simp [observe] at read
      subst t
      exact .neutral
    | formal i =>
      simp only [observe, Option.bind_eq_some_iff] at read
      obtain ⟨_, h, ht⟩ := read
      exact .formal h (ih ht)
    | app f x => exact .app (ih read)
    | alias i =>
      simp only [observe, Option.bind_eq_some_iff] at read
      obtain ⟨d, h, rest⟩ := read
      split at rest
      next short =>
        obtain ⟨ns, hns, rfl⟩ := Option.map_eq_some_iff.mp rest
        exact .partialHead h short (readChildren _ (fun _ _ => ih) hns)
      next enough => exact .full h (Nat.le_of_not_lt enough) (ih rest)


/-- Success at every sufficiently large depth rules out an infinite
    redirect path. Siblings share a bound, not a consumable counter. -/
theorem eventually (derivation : Expand defs c xs t) :
    ∃ limit, ∀ n ≥ limit, observe defs n c xs = some t := by
  induction derivation using Expand.rec
      (motive_2 := fun vs ns _ => ∃ limit, ∀ n ≥ limit,
        vs.mapM (fun v => observe defs n v []) = some ns) with
  | rigid _ tail =>
    obtain ⟨m, ih⟩ := tail
    refine ⟨m+1, ?_⟩
    rintro (_ | n) enough
    · omega
    · simp [observe, ih n (by omega)]
  | neutral =>
    refine ⟨1, ?_⟩
    rintro (_ | n) enough
    · omega
    · rfl
  | formal lookup _ ih =>
    obtain ⟨m, h⟩ := ih
    refine ⟨m+1, ?_⟩
    rintro (_ | n) enough
    · omega
    · simp [observe, lookup, h n (by omega)]
  | app _ ih =>
    obtain ⟨m, h⟩ := ih
    refine ⟨m+1, ?_⟩
    rintro (_ | n) enough
    · omega
    · exact h n (by omega)
  | partialHead lookup small _ ih =>
    obtain ⟨m, h⟩ := ih
    refine ⟨m+1, ?_⟩
    rintro (_ | n) enough
    · omega
    · simp [observe, lookup, small, h n (by omega)]
  | full lookup full _ ih =>
    obtain ⟨m, h⟩ := ih
    refine ⟨m+1, ?_⟩
    rintro (_ | n) enough
    · omega
    · simp [observe, lookup, Nat.not_lt_of_le full, h n (by omega)]
  | nil => exact ⟨0, fun _ _ => rfl⟩
  | cons _ _ a b =>
    obtain ⟨x, hx⟩ := a
    obtain ⟨y, hy⟩ := b
    refine ⟨max x y, fun n enough => ?_⟩
    simp [List.mapM_cons, hx n (by omega), hy n (by omega)]

theorem stable (ord : Ordered defs) (valid : Typed defs defs.length [] term k) :
    ∃ t limit, (∀ depth ≥ limit, observe defs depth (.close term []) [] = some t) ∧
      ∀ n u, observe defs n (.close term []) [] = some u → t = u := by
  obtain ⟨t, derivation⟩ := done (termination ord _ valid .nil)
  obtain ⟨limit, h⟩ := eventually derivation
  exact ⟨t, limit, h, fun _ _ read => unique derivation _ (sound _ read)⟩

end Kio.AliasExpansion

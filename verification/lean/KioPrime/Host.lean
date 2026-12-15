import KioPrime.CompatibleReduction

namespace Kio.Prime.Host

/-- At the evaluation boundary the free term slots name supplied items.
    Type arguments may specialize one before its value argument is ready. -/
inductive Reference : Term → Prop where
  | item : Reference (.var i)
  | specialize : Reference h → Reference (.tapp h a)

inductive Value : Term → Prop where
  | supplied : Reference h → Value h
  | unit : Value .unit
  | pair : Value l → Value r → Value (.pair l r)
  | lam : Value (.lam a b)
  | tlam : Value (.tlam k b)

/-- A hole can occur only at the next strict call-by-value position.
    In particular it cannot occur in a binder body or a later operand. -/
inductive Context : (Term → Term) → Prop where
  | hole : Context (fun x => x)
  | pairLeft : Context c → Context (fun x => .pair (c x) r)
  | pairRight : Value l → Context c → Context (fun x => .pair l (c x))
  | callee : Context c → Context (fun x => .app (c x) a)
  | argument : Value f → Context c → Context (fun x => .app f (c x))
  | specialize : Context c → Context (fun x => .tapp (c x) a)
  | rhs : Context c → Context (fun x => .letE (c x) b)

inductive Redex : Term → Term → Prop where
  | beta : Value x → Redex (.app (.lam a b) x) (b.substituteValue x)
  | typeBeta : Redex (.tapp (.tlam k b) a) (b.substituteType 0 a)
  | bind : Value r → Redex (.letE r b) (b.substituteValue r)

inductive Call : Term → Prop where
  | invoke : Reference h → Value v → Call (.app h v)

/-- Invert the original derivation to recover the hole's type. No typing
    assumption on the continuation is needed. -/
theorem Context.extract (hc : Context c) (typed : HasType atoms ks ctx (c q) t) :
    ∃ a, HasType atoms ks ctx q a ∧
      ∀ r, HasType atoms ks ctx r a → HasType atoms ks ctx (c r) t := by
  induction hc generalizing t with
  | hole => exact ⟨_, typed, fun _ h => h⟩
  | pairLeft _ ih =>
    cases typed with
    | pair l r =>
      obtain ⟨a, h, plug⟩ := ih l
      exact ⟨a, h, fun _ x => .pair (plug _ x) r⟩
  | pairRight _ _ ih =>
    cases typed with
    | pair l r =>
      obtain ⟨a, h, plug⟩ := ih r
      exact ⟨a, h, fun _ x => .pair l (plug _ x)⟩
  | callee _ ih =>
    cases typed with
    | app f x =>
      obtain ⟨a, h, plug⟩ := ih f
      exact ⟨a, h, fun _ r => .app (plug _ r) x⟩
  | argument _ _ ih =>
    cases typed with
    | app f x =>
      obtain ⟨a, h, plug⟩ := ih x
      exact ⟨a, h, fun _ r => .app f (plug _ r)⟩
  | specialize _ ih =>
    cases typed with
    | tapp f k sub =>
      obtain ⟨a, h, plug⟩ := ih f
      exact ⟨a, h, fun _ r => .tapp (plug _ r) k sub⟩
  | rhs _ ih =>
    cases typed with
    | letE x b =>
      obtain ⟨a, h, plug⟩ := ih x
      exact ⟨a, h, fun _ r => .letE (plug _ r) b⟩

private def Active (e : Term) : Prop :=
  ∃ c q, Context c ∧ e = c q ∧ (Call q ∨ ∃ u, Redex q u)

private theorem Active.under (active : Active e) (wrap : Term → Term)
    (allowed : ∀ c, Context c → Context (fun x => wrap (c x))) :
    Active (wrap e) := by
  obtain ⟨c, q, hc, rfl, head⟩ := active
  exact ⟨_, q, allowed c hc, rfl, head⟩

private theorem decompose (typed : HasType atoms ks ctx e t) : Value e ∨ Active e := by
  induction typed with
  | var => exact .inl (.supplied .item)
  | unit => exact .inl .unit
  | lam => exact .inl .lam
  | tlam => exact .inl .tlam
  | pair _ _ left right =>
    rcases left with l | h
    · rcases right with r | h
      · exact .inl (.pair l r)
      · exact .inr (h.under (.pair _ ·) (fun _ => .pairRight l))
    · exact .inr (h.under (.pair · _) (fun _ => .pairLeft))
  | app callee _ left right =>
    rcases left with f | h
    · rcases right with x | h
      · right
        cases f with
        | supplied ref => exact ⟨_, _, .hole, rfl, .inl (.invoke ref x)⟩
        | lam => exact ⟨_, _, .hole, rfl, .inr ⟨_, .beta x⟩⟩
        | unit | tlam | pair => cases callee
      · exact .inr (h.under (.app _ ·) (fun _ => .argument f))
    · exact .inr (h.under (.app · _) (fun _ => .callee))
  | tapp callee _ _ left =>
    rcases left with f | h
    · cases f with
      | supplied ref => exact .inl (.supplied (.specialize ref))
      | tlam => exact .inr ⟨_, _, .hole, rfl, .inr ⟨_, .typeBeta⟩⟩
      | unit | lam | pair => cases callee
    · exact .inr (h.under (.tapp · _) (fun _ => .specialize))
  | letE _ _ rhs _ =>
    rcases rhs with r | h
    · exact .inr ⟨_, _, .hole, rfl, .inr ⟨_, .bind r⟩⟩
    · exact .inr (h.under (.letE · _) (fun _ => .rhs))

theorem resume (hc : Context c) (typed : HasType atoms ks ctx (c (.app f x)) t)
    (decl : HasType atoms ks ctx f (.binary .arrow a b))
    (reply : HasType atoms ks ctx v b) : HasType atoms ks ctx (c v) t := by
  obtain ⟨_, site, plug⟩ := hc.extract typed
  cases site with
  | app actual _ =>
    have unique := (infer_complete decl).symm.trans (infer_complete actual)
    cases unique
    exact plug _ reply

theorem Redex.compatible (step : Redex e e') : CompatibleStep e e' := by
  cases step with
  | beta => exact .valueHead .beta
  | typeBeta => exact .typeHead .beta
  | bind => exact .valueHead .letE

/-- A typed expression either has a value, has a type-preserving local
    contraction at the next evaluation position, or awaits a specified host
    result. Every well-typed reply restores the original result type. -/
theorem safety (typed : HasType atoms ks ctx e t) :
    Value e ∨ ∃ c q, Context c ∧ e = c q ∧
      ((∃ r, Redex q r ∧ HasType atoms ks ctx (c r) t) ∨
       (Call q ∧ ∃ b, HasType atoms ks ctx q b ∧
        ∀ r, HasType atoms ks ctx r b → HasType atoms ks ctx (c r) t)) := by
  rcases decompose typed with v | ⟨c, q, hc, rfl, h⟩
  · exact .inl v
  refine .inr ⟨c, q, hc, rfl, ?_⟩
  rcases h with call | ⟨r, redex⟩
  · exact .inr ⟨call, hc.extract typed⟩
  obtain ⟨_, site, plug⟩ := hc.extract typed
  exact .inl ⟨r, redex, plug _ (redex.compatible.preserves site)⟩

private theorem tailSubst (tail : FunctionTail t) (i : Nat) (u : Ty) :
    FunctionTail (substAt i u t) := by
  induction tail generalizing i u with
  | arrow => exact .arrow
  | nested _ ih => exact .nested (ih _ _)

/-- Specializing a host function can expose another binder or its function
    type. It cannot by itself produce a value at bottom. -/
theorem referenceTail (world : ∀ a ∈ ctx, FunctionTail a)
    (ref : Reference f) (typed : HasType atoms ks ctx f t) : FunctionTail t := by
  induction ref generalizing t with
  | item =>
    cases typed with
    | var h => exact world _ (List.mem_of_getElem? h)
  | specialize _ ih =>
    cases typed with
    | tapp f _ sub =>
      cases ih f with
      | nested body => rw [← subst_complete sub]; exact tailSubst body _ _

theorem noBottomReply (world : ∀ a ∈ ctx, FunctionTail a) (value : Value v) :
    ¬ HasType atoms ks ctx v .bottom := by
  intro typed
  cases value with
  | supplied h => cases referenceTail world h typed
  | unit | pair | lam | tlam => cases typed

end Kio.Prime.Host

import KioSurface.Backend

namespace Kio.Backend.Stages

/- Use one carrier for callee, arguments and intermediate results. It can
   contain closures indexed by type and environment. A stage can return a
   different closure, mutate the heap or raise before the next operand. -/
variable {σ E V A B C : Type}
abbrev Apply (σ E V : Type) := V → List V → Run σ E V
abbrev Args (σ E V : Type) := List (Run σ E V)

def source (apply : Apply σ E V) (callee : Run σ E V) (groups : List (Args σ E V)) :=
  groups.foldl (fun f args => seqRun f fun v => seqRun (operands args) (apply v)) callee

inductive Op (σ E V : Type) where
  | read (x : Run σ E V)
  | invoke

def code : List (Args σ E V) → List (Op σ E V)
  | [] => []
  | args :: later => args.map Op.read ++ .invoke :: code later

def execute (apply : Apply σ E V) : List (Op σ E V) → V → List V → Run σ E V
  | [], v, _ => ret v
  | .read arg :: tail, v, acc =>
    seqRun arg fun x => execute apply tail v (x :: acc)
  | .invoke :: tail, v, acc =>
    seqRun (apply v acc.reverse) fun result => execute apply tail result []

def target (apply : Apply σ E V) (callee : Run σ E V) (groups : List (Args σ E V)) :=
  seqRun callee fun v => execute apply (code groups) v []

theorem bind_assoc (x : Run σ E A) (f : A → Run σ E B) (g : B → Run σ E C) :
    seqRun (seqRun x f) g = seqRun x (fun a => seqRun (f a) g) := by
  funext s
  simp only [seqRun]
  cases x s with
  | mk t h ans =>
    cases ans with
    | error => rfl
    | ok a =>
      cases passed : f a h with
      | mk u k val => cases val <;> simp [passed, List.append_assoc]

theorem left (a : A) (f : A → Run σ E B) : seqRun (ret a) f = f a := by
  funext s; simp [ret, seqRun]

theorem right (x : Run σ E A) : seqRun x ret = x := by
  funext s
  unfold seqRun
  cases x s with
  | mk t h ans => cases ans <;> simp [ret]

theorem reads (apply : Apply σ E V) (args : Args σ E V) (rest : List (Op σ E V))
    (v : V) (acc : List V) :
    execute apply (args.map Op.read ++ .invoke :: rest) v acc =
      seqRun (stage args acc) (fun values =>
        seqRun (apply v values) (fun r => execute apply rest r [])) := by
  induction args generalizing acc with
  | nil => simp [execute, stage, left]
  | cons x xs ih => simp [execute, stage, bind_assoc, ih]

theorem ordered (apply : Apply σ E V) (callee : Run σ E V) (groups : List (Args σ E V)) :
    target apply callee groups = source apply callee groups := by
  induction groups generalizing callee with
  | nil => simp [source, target, code, execute, right]
  | cons args rest ih =>
    change _ = source apply (seqRun callee fun v => seqRun (operands args) (apply v)) rest
    rw [← ih]
    simp only [target, code, reads, staged, List.reverse_nil, List.nil_append, right, bind_assoc]

theorem append (apply : Apply σ E V) (callee : Run σ E V) (xs ys : List (Args σ E V)) :
    target apply callee (xs ++ ys) = target apply (target apply callee xs) ys := by
  simp only [ordered, source, List.foldl_append]

/-- After any failing prefix the suffix contributes neither events nor
    changes to the heap. The prefix can fail while evaluating the callee. -/
theorem failure (apply : Apply σ E V) (callee : Run σ E V) (xs ys : List (Args σ E V))
    (s h : σ) (trace : List E) (e : E)
    (bad : source apply callee xs s = ⟨trace, h, .error e⟩) :
    target apply callee (xs ++ ys) s = ⟨trace, h, .error e⟩ := by
  rw [append, ordered apply callee xs]
  simp [target, seqRun, bad]

/-- Failure may also occur during an operand. The successful prefix has
    already changed the heap. Neither the remaining operands nor the
    invocation can contribute another event. -/
theorem operand_failure (apply : Apply σ E V) (v : V) (acc : List V)
    (xs ys : Args σ E V) (later : List (Args σ E V))
    (arg : Run σ E V) (s h k : σ) (t u : List E) (values : List V) (e : E)
    (ok : operands xs s = ⟨t, h, .ok values⟩) (bad : arg h = ⟨u, k, .error e⟩) :
    execute apply (code ((xs ++ arg :: ys) :: later)) v acc s =
      ⟨t ++ u, k, .error e⟩ := by
  have extendAcc (more : Args σ E V) (vs : List V) :
      stage (xs ++ more) vs =
        seqRun (stage xs vs) (fun before => stage more before.reverse) := by
    clear ok
    induction xs generalizing vs with
    | nil => simp [stage, left]
    | cons x xs ih => simp [stage, ih, bind_assoc]
  rw [code, reads, extendAcc, staged, bind_assoc]
  simp [seqRun, ok, stage, bad, ret]

end Kio.Backend.Stages

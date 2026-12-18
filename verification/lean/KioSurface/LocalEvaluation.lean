import KioSurface.Purity
import KioSurface.BackendInteraction

namespace Kio.Backend.Purity

open Kio.Prime Kio.Prime.Host

/- Give each type abstraction a dummy argument. Term indices must pass
   the new slot. A type application supplies no additional capability. -/
private def shift (pos : Nat → Nat) := push 0 (Nat.succ ∘ pos)

def translate (pos : Nat → Nat) : Term → Expr
  | .var i => .ref (pos i)
  | .unit => .literal
  | .pair l r => .pair (translate pos l) (translate pos r)
  | .lam _ b => .fn (translate (shift pos) b)
  | .tlam _ b => .fn (translate (Nat.succ ∘ pos) b)
  | .app f x => .call (translate pos f) (translate pos x)
  | .tapp f _ => .call (translate pos f) .literal
  | .letE x b => .bind (translate pos x) (translate (shift pos) b)

private theorem moved {f : Nat → Nat} (move : ∀ i, i < n → f i < m)
    (pos : Nat → Nat) (zero : pos 0 = 0) (more : ∀ i, pos (i+1) = f i + 1) :
    ∀ i, i < n + 1 → pos i < m + 1 := by
  intro i bound
  cases i with
  | zero => simp [zero]
  | succ j => rw [more]; exact Nat.succ_lt_succ (move j (Nat.lt_of_succ_lt_succ bound))

private theorem renamed {f : Nat → Nat} (t : Term) (ok : localOnly n t = true)
    (move : ∀ i, i < n → f i < m) : localOnly m (t.renameValue f) = true := by
  induction t generalizing f n m with
  | var i => exact decide_eq_true (move i (of_decide_eq_true ok))
  | unit => rfl
  | app _ _ left right | pair _ _ left right =>
    exact Bool.and_eq_true_iff.mpr ⟨left (Bool.and_eq_true_iff.mp ok).1 move,
      right (Bool.and_eq_true_iff.mp ok).2 move⟩
  | tlam _ _ ih | tapp _ _ ih => exact ih ok move
  | lam _ _ ih => exact ih ok (moved move _ rfl (fun _ => rfl))
  | letE _ _ val body =>
    exact Bool.and_eq_true_iff.mpr ⟨val (Bool.and_eq_true_iff.mp ok).1 move,
      body (Bool.and_eq_true_iff.mp ok).2 (moved move _ rfl (fun _ => rfl))⟩

private theorem lifted (t : Term) (i n : Nat) :
    localOnly n (t.liftType i) = localOnly n t := by
  induction t generalizing i n <;> simp [localOnly, Term.liftType, *]

def Marks (scope : Env Bool) (pos : Nat → Nat) (σ : Nat → Term) (n : Nat) :=
  ∀ i, scope (pos i) = true → localOnly n (σ i) = true

private theorem Marks.bind (m : Marks scope pos σ n) (extra : Bool) :
    Marks (push extra scope) (shift pos)
      (fun | 0 => .var 0 | i+1 => (σ i).renameValue Nat.succ) (n+1) := by
  intro i h
  cases i with
  | zero => rfl
  | succ i => exact renamed _ (m i h) (fun _ => Nat.succ_lt_succ)

theorem strong (e : Term) (m : Marks scope pos σ n)
    (ok : analyze true scope (translate pos e) = true) :
    localOnly n (e.substituteValues σ) = true := by
  induction e generalizing scope pos σ n with
  | var i => exact m i ok
  | unit => rfl
  | lam _ _ ih => exact ih (m.bind true) ok
  | tlam _ _ ih =>
    refine ih (pos := Nat.succ ∘ pos) (scope := push true scope)
      (σ := fun i => (σ i).liftType 0) ?_ ok
    intro i h
    rw [lifted]
    exact m i h
  | pair _ _ l r | app _ _ l r =>
    simp only [translate, analyze, Bool.and_eq_true] at ok
    exact Bool.and_eq_true_iff.mpr ⟨l m ok.1, r m ok.2⟩
  | letE _ _ l r =>
    simp only [translate, analyze, Bool.and_eq_true] at ok
    exact Bool.and_eq_true_iff.mpr ⟨l m ok.1, r (m.bind true) ok.2⟩
  | tapp _ _ ih =>
    simp only [translate, analyze, Bool.and_eq_true] at ok
    exact ih m ok.1

/-- Ambient values may escape. At each invocation both operands
    must typecheck independently of all ambient term bindings. -/
inductive Ready (k : AtomKinds) : Term → Prop where
  | closed : HasType k [] [] e t → Ready k e
  | ref : Ready k (.var i)
  | unit : Ready k .unit
  | lam : Ready k (.lam a b)
  | tlam : Ready k (.tlam j b)
  | pair : Ready k l → Ready k r → Ready k (.pair l r)
  | binding : Ready k x → Ready k b → Ready k (.letE x b)

theorem Ready.rename (h : Ready k e) (f : Nat → Nat) : Ready k (e.renameValue f) := by
  induction h generalizing f with
  | closed typed => exact .closed (typed.renameValue f (by simp))
  | ref => exact .ref
  | unit => exact .unit
  | lam => exact .lam
  | tlam => exact .tlam
  | pair _ _ l r => exact .pair (l f) (r f)
  | binding _ _ x b => exact .binding (x f) (b _)

theorem ready (typed : HasType k [] ctx (e.substituteValues σ) t)
    (safe : ∀ i, Ready k (σ i)) (m : Marks scope pos σ 0)
    (ok : analyze false scope (translate pos e) = true) :
    Ready k (e.substituteValues σ) := by
  induction e generalizing σ ctx t scope pos with
  | var i => exact safe i
  | unit => exact .unit
  | lam => exact .lam
  | tlam => exact .tlam
  | pair _ _ l r =>
    simp only [Term.substituteValues] at typed
    cases typed with
    | pair a b =>
      simp only [translate, analyze, Bool.and_eq_true] at ok
      exact .pair (l a safe m ok.1) (r b safe m ok.2)
  | letE _ _ l r =>
    simp only [Term.substituteValues] at typed
    cases typed with
    | letE a b =>
      simp only [translate, analyze, Bool.and_eq_true] at ok
      refine .binding (l a safe m ok.1) (r b ?_ ?_ ok.2)
      · intro i
        cases i with
        | zero => exact .ref
        | succ i => exact (safe i).rename Nat.succ
      · intro i h
        cases i with
        | zero => contradiction
        | succ i => exact renamed _ (m i h) (by simp)
  | app | tapp => exact .closed (trim typed (strong _ m ok))

theorem Ready.substitute (h : Ready k e) (σ : Nat → Term) (safe : ∀ i, Ready k (σ i)) :
    Ready k (e.substituteValues σ) := by
  induction h generalizing σ with
  | closed typed => exact .closed (typed.substituteValues σ (by simp))
  | ref => exact safe _
  | unit => exact .unit
  | lam => exact .lam
  | tlam => exact .tlam
  | pair _ _ l r => exact .pair (l σ safe) (r σ safe)
  | binding _ _ x b =>
    refine .binding (x σ safe) (b _ ?_)
    intro i
    cases i with
    | zero => exact .ref
    | succ j => exact (safe j).rename Nat.succ

private theorem fixed (typed : HasType k [] [] (c e) t) (hc : Context c) :
    Ready k e ∧ (∀ v, CompatibleStep e v → Ready k v → Ready k (c v)) := by
  obtain ⟨_, input, resume⟩ := hc.extract typed
  exact ⟨.closed input, fun _ step _ => .closed (resume _ (step.preserves input))⟩

theorem focus (hc : Context c) (safe : Ready k (c e)) :
    Ready k e ∧ (∀ v, CompatibleStep e v → Ready k v → Ready k (c v)) := by
  induction hc with
  | hole => exact ⟨safe, fun _ _ h => h⟩
  | pairLeft h ih =>
    cases safe with
    | closed typed => exact fixed typed (.pairLeft h)
    | pair a b =>
      have ⟨inside, rest⟩ := ih a
      exact ⟨inside, fun _ s v => .pair (rest _ s v) b⟩
  | pairRight l h ih =>
    cases safe with
    | closed typed => exact fixed typed (.pairRight l h)
    | pair a b =>
      have ⟨inside, rest⟩ := ih b
      exact ⟨inside, fun _ s v => .pair a (rest _ s v)⟩
  | rhs h ih =>
    cases safe with
    | closed typed => exact fixed typed (.rhs h)
    | binding a b =>
      have ⟨inside, rest⟩ := ih a
      exact ⟨inside, fun _ s v => .binding (rest _ s v) b⟩
  | callee h _ => cases safe with | closed typed => exact fixed typed (.callee h)
  | argument f h _ => cases safe with | closed typed => exact fixed typed (.argument f h)
  | specialize h _ => cases safe with | closed typed => exact fixed typed (.specialize h)

private theorem contract (red : Redex e v) (h : Ready k e) : Ready k v := by
  cases h with
  | closed typed => exact .closed (red.compatible.preserves typed)
  | binding x b =>
    cases red with
    | bind =>
      apply b.substitute
      intro i
      cases i with
      | zero => exact x
      | succ => exact .ref
  | _ => cases red

theorem Ready.step (h : Ready k e) (step : Local e v) : Ready k v := by
  cases step with
  | step hc red =>
    have ⟨inside, resume⟩ := focus hc h
    exact resume _ red.compatible (contract red inside)

private theorem absent (ref : Reference f) (typed : HasType k [] [] f t) : False := by
  induction ref generalizing t with
  | item => cases typed with | var h => simp at h
  | specialize _ ih => cases typed with | tapp h _ _ => exact ih h

theorem noCall (safe : Ready k (c (.app f x))) (hc : Context c) (ref : Reference f) : False := by
  cases (focus hc safe).1 with
  | closed typed => cases typed with | app fn _ => exact absent ref fn

theorem returns (typed : HasType k [] ctx e t)
    (initial : Ready k e) :
    ∃ v, History e [] [] (some v) ∧ Host.Value v ∧ HasType k [] ctx v t := by
  obtain ⟨v, steps, stop⟩ := segment typed
  have safe : Ready k v := by
    clear typed stop
    induction steps with
    | done => exact initial
    | next step _ ih => exact ih (initial.step step)
  cases stop with
  | done value result => exact ⟨_, History.prepend steps (.done value), value, result⟩
  | wait hc ref => exact False.elim (noCall safe hc ref)

open Normalization.Declarations Normalization.Modules
open Machine (lower)

private def function : Term → Bool
  | .lam .. | .tlam .. => true
  | _ => false

/-- Supply one declaration flag per assembled function in definition
    order. External slots have no authority. Never infer an annotation. -/
def certify : List Entry → List Bool → Env Bool → Option (Env Bool)
  | [], [], scope => some scope
  | d :: ds, flag :: rest, scope =>
    if function d.body && (!flag || admitted scope (refs (translate id d.body))) then
      certify ds rest (push flag scope)
    else none
  | _, _, _ => none

private theorem definitions {ds : List Entry} (valid : certify ds flags scope = some marked)
    (safe : ∀ i, Ready k (σ i)) (trust : Marks scope id σ 0) :
    (∀ i, Ready k ((ds.foldl install σ) i)) ∧ Marks marked id (ds.foldl install σ) 0 := by
  induction ds generalizing flags scope σ with
  | nil =>
    cases flags with
    | nil =>
      have eq : scope = marked := Option.some.inj valid
      exact ⟨safe, eq ▸ trust⟩
    | cons => contradiction
  | cons d ds ih =>
    cases flags with
    | nil => contradiction
    | cons flag rest =>
      simp only [certify, Bool.and_eq_true] at valid
      split at valid
      · rename_i checked
        refine ih valid ?_ ?_
        · intro i
          cases i with
          | zero =>
            have top : Ready k d.body := by
              have kind := checked.1
              generalize d.body = b at *
              cases b <;> first | exact .lam | exact .tlam | contradiction
            exact top.substitute σ safe
          | succ j => exact safe j
        · intro i mark
          cases i with
          | zero =>
            have written : flag = true := mark
            have used : admitted scope (refs (translate id d.body)) = true := by
              simpa [written] using checked.2
            exact strong _ trust (by rw [free]; exact used)
          | succ j => exact trust j mark
      · contradiction

def inspect (marked : Env Bool) (needs ports : Layout) (e : Term) : Bool :=
  analyze false marked (translate id (e.renameValue (locate needs ports)))

/-- Check the client before substituting the providers. The order of
    imports can differ from their positions in the assembled package. -/
theorem delivered (plan : Admitted k ys us) (availableNames : needs ⊆ available ys us)
    (typed : infer k [] (types needs) e = some t)
    (providers : certify (assemble ys us) flags (fun _ => false) = some marked)
    (test : inspect marked needs (available ys us) e = true) :
    ∃ v, History (Host.linked ys us needs e) [] [] (some v) ∧
      Host.Value v ∧ HasType k [] (types ys) v t ∧
      ∃ n, ∀ m, Interaction.run m (Interaction.client ys us needs e) [] =
        if n ≤ m then some ([], some (lower v)) else none := by
  have original := Host.loaded plan availableNames typed
  obtain ⟨pre, trust⟩ := definitions (k := k) providers (σ := Term.var)
    (fun _ => .ref) (by intro i h; contradiction)
  have safe := ready (pos := id) (scope := marked)
    (e := e.renameValue (locate needs (available ys us))) original pre trust test
  obtain ⟨v, record, value, result⟩ := returns original safe
  exact ⟨v, record, value, result, (Interaction.interaction record).2 [] rfl⟩

end Kio.Backend.Purity

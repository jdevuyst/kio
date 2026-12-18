import KioPrime.RequestOrder
import KioSurface.BackendInteraction

namespace Kio.Prime.Host

/-- Each available reply must be a value of the type requested at that
    point. This constrains neither unused replies nor future requests. -/
def Answers (k : AtomKinds) (ctx : List Ty) (e : Term) (rs : List Term) : Prop :=
  ∀ before r tail, rs = before ++ r :: tail →
    ∀ calls f x b, History e before (calls ++ [(f, x)]) none →
      HasType k [] ctx (.app f x) b → Value r ∧ HasType k [] ctx r b

private theorem replyValue {i : Nat} (h : History e rs calls v) (atReply : rs[i]? = some r) :
    Value r := by
  induction h generalizing i with
  | done | wait => simp at atReply
  | localStep _ _ ih => exact ih atReply
  | answer _ _ _ val _ ih =>
    cases i with
    | zero => simp at atReply; subst r; exact val
    | succ i => exact ih atReply

/-- The contract accepts every checked history, even if a provider
    would have given a different answer on a different branch. -/
theorem History.accepted (h : History e rs calls v)
    (ok : Responses k ctx (calls.take rs.length) rs) : Answers k ctx e rs := by
  intro before r tail split prior f x b wait typed
  have index : before.length < rs.length := by rw [split]; simp
  have active : before.length < calls.length := by
    have size := ok.count
    rw [List.length_take] at size
    omega
  have atReply : rs[before.length]? = some r := by rw [split]; simp
  obtain ⟨g, y, result, existsAt, site, type⟩ := ok.pair atReply
  rw [List.getElem?_take_of_lt index] at existsAt
  have early := h.withhold active
  have previous : rs.take before.length = before := by rw [split, List.take_left]
  rw [previous, List.take_add_one, existsAt] at early
  have same := (wait.determined early).1
  change prior ++ [(f, x)] = calls.take before.length ++ [(g, y)] at same
  have event : (f, x) = (g, y) := by
    have last := congrArg List.getLast? same
    simpa using last
  cases event
  have compatible := (infer_complete typed).symm.trans (infer_complete site)
  cases compatible
  exact ⟨replyValue h atReply, type⟩

/-- Discover the calls from the program and replies. Stop on return or
    at the first request without a reply. -/
theorem consume (typed : HasType k [] ctx e t) (valid : Answers k ctx e rs) :
    ∃ used remaining calls v, rs = used ++ remaining ∧ History e used calls v ∧
      Responses k ctx (calls.take used.length) used ∧
      (match v with
       | none => remaining = []
       | some result => HasType k [] ctx result t) := by
  induction rs generalizing e with
  | nil =>
    obtain ⟨_, steps, stop⟩ := segment typed
    cases stop with
    | done val type =>
      exact ⟨[], [], [], _, rfl, History.prepend steps (.done val), ⟨[], rfl, rfl⟩, type⟩
    | wait hc ref arg _ _ _ =>
      exact ⟨[], [], [_], none, rfl, History.prepend steps (.wait hc ref arg), ⟨[], rfl, rfl⟩, rfl⟩
  | cons r rs ih =>
    obtain ⟨_, steps, stop⟩ := segment typed
    cases stop with
    | done val type =>
      exact ⟨[], r :: rs, [], _, rfl, History.prepend steps (.done val), ⟨[], rfl, rfl⟩, type⟩
    | @wait c f x a b hc ref arg fn input resumeWith =>
      obtain ⟨val, reply⟩ := valid [] r rs rfl [] f x b
        (History.prepend steps (.wait hc ref arg)) (.app fn input)
      have next : Answers k ctx (c r) rs := by
        intro before u tail eq calls g y result h site
        exact valid (r :: before) u tail (by rw [eq]; rfl) ((f, x) :: calls) g y result
          (History.prepend steps (.answer hc ref arg val h)) site
      obtain ⟨used, remaining, calls, v, split, h, ⟨ts, req, resp⟩, stop⟩ :=
        ih (resumeWith r val reply) next
      refine ⟨r :: used, remaining, (f, x) :: calls, v, by rw [split]; rfl,
        History.prepend steps (.answer hc ref arg val h), ?_, stop⟩
      exact ⟨b :: ts, by simp only [List.length_cons, List.take_succ_cons, List.map_cons,
        infer_complete (.app fn input), req], by simp only [List.map_cons, infer_complete reply, resp]⟩

end Kio.Prime.Host

namespace Kio.Backend.Interaction

open Prime Machine Closures
open Normalization.Modules (Admitted types available)

/-- A successful run from a checked client has a source history. Assume
    the host satisfies the requests that arise, without supplying the
    calls, the result or an execution in advance. -/
theorem observed (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (checked : infer k [] (types needs) e = some t)
    (answers : Host.Answers k (types ys) (Host.linked ys us needs e) rs)
    (inputs : vs.map quoteV = rs.map lower)
    (success : run n (client ys us needs e) vs = some (events, out)) :
    ∃ calls v, Host.History (Host.linked ys us needs e) rs calls v ∧
      Host.Responses k (types ys) (calls.take rs.length) rs ∧
      events = project calls ∧ out = v.map lower ∧
      (∀ x, out = some x → Implements k [] (types ys) t x) := by
  obtain ⟨used, remaining, calls, v, rfl, history, ok, stop⟩ :=
    Host.consume (Host.loaded plan scope checked) answers
  have all : remaining = [] := by
    cases v with
    | none => exact stop
    | some result =>
      have prior : (vs.take used.length).map quoteV = used.map lower := by
        rw [List.map_take, inputs, List.map_append, List.take_left' (List.length_map (f := lower))]
      obtain ⟨m, enough⟩ := (interaction history).2 _ prior
      have completed := enough m
      rw [ite_eq_left (Nat.le_refl m), Option.map_some] at completed
      have combined := List.take_append_drop used.length vs
      cases extra : vs.drop used.length with
      | nil =>
        have length := congrArg List.length inputs
        have empty := congrArg List.length extra
        simp only [List.length_map, List.length_append] at length
        simp only [List.length_drop, List.length_nil] at empty
        exact List.length_eq_zero_iff.mp (by omega)
      | cons a tail =>
        rw [extra] at combined
        have impossible := surplus completed a tail n
        rw [combined, success] at impossible
        contradiction
  subst remaining
  simp only [List.append_nil] at inputs ⊢
  obtain ⟨_, enough⟩ := (interaction history).2 _ inputs
  have eq := enough n
  rw [success] at eq
  split at eq
  · obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj eq)
    refine ⟨calls, v, history, ok, rfl, rfl, ?_⟩
    intro x present
    cases v with
    | none => contradiction
    | some result => exact ⟨result, stop, Option.some.inj present⟩
  · contradiction

-- A successful machine run alone does not type the reply. The host
-- promised unit, but a pair would be accepted and returned unchanged.
open Normalization.Modules in
example :
    let ports : Layout := [(10, .binary .arrow .unit .unit)]
    let ask := Term.app (.var 0) .unit
    let k : AtomKinds := fun _ => none
    let e := Host.linked ports [] ports ask
    let w := client ports [] ports ask
    infer k [] (types ports) ask = some .unit ∧
      run 2 w [.pair .unit .unit] = some ([(.var 0, .unit)], some (.pair .unit .unit)) ∧
      ¬ Host.Answers k (types ports) e [.pair .unit .unit] := by
  intro ports ask k e w
  refine ⟨rfl, rfl, fun answers => ?_⟩
  have wait : Host.History e [] [(.var 0, .unit)] none :=
    .wait (c := fun t => t) .hole .item .unit
  have bad := answers [] _ [] rfl [] _ _ .unit wait (.app (.var rfl) .unit)
  cases bad.2

-- The same request with a valid reply does yield a typed result.
open Normalization.Modules in
example :
    let ports : Layout := [(10, .binary .arrow .unit .unit)]
    Implements (fun _ => none) [] (types ports) .unit .unit := by
  intro ports
  let ask := Term.app (.var 0) .unit
  have h : Host.History (Host.linked ports [] ports ask) [.unit]
      [(.var 0, .unit)] (some .unit) :=
    .answer (c := fun t => t) .hole .item .unit .unit (.done .unit)
  have valid := h.accepted (k := fun _ => none) (ctx := types ports) ⟨[.unit], rfl, rfl⟩
  obtain ⟨_, _, _, _, _, _, typed⟩ := observed (n := 2) (e := ask) (t := .unit)
    (vs := [.unit]) (events := [(.var 0, .unit)]) (out := some .unit)
    .done (List.Subset.refl _) rfl valid rfl rfl
  exact typed _ rfl

end Kio.Backend.Interaction

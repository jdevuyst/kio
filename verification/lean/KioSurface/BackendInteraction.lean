import KioPrime.Imports
import KioPrime.Resumption
import KioSurface.BackendClosures

namespace Kio.Backend.Interaction

open Prime Machine Closures

open Host (History)
open Normalization.Modules (Layout UnitPlan assemble locate available Admitted types)

abbrev Log := List (Code × Code)

/-- Report a returned value or the trace through the first unanswered
    request. Insufficient instructions and surplus replies fail. -/
def run : Nat → Work → List Value → Option (Log × Option Code)
  | 0, _, _ => none
  | n+1, w, answers =>
    match inspect w, answers with
    | .returned v, [] => some ([], some (quoteV v))
    | .next u, vs => run n u vs
    | .request i d x _, [] => some ([(ref i d, quoteV x)], none)
    | .request i d x back, r :: rs => do
        let (tail, out) ← run n (back r) rs
        return ((ref i d, quoteV x) :: tail, out)
    | _, _ => none

def start (e : Term) := prepare (fun i => .host i 0) (lower e)

private theorem entry (e : Term) : readback (start e) = lower e := by
  rw [start, lexical]
  have same (x : Code) : subst Code.var x = x := by
    have push_id : push Code.var = Code.var := by funext i; cases i <;> rfl
    induction x <;> simp only [subst, *]
  exact same _

theorem replies (h : History e answers calls v) :
    ∃ vs : List Value, vs.map quoteV = answers.map lower := by
  induction h with
  | done | wait => exact ⟨[], rfl⟩
  | localStep _ _ ih => exact ih
  | @answer c f x r _ _ _ _ _ _ hr _ ih =>
    have s := step (start r)
    rw [entry, value hr] at s
    generalize eq : inspect (start r) = a at s
    obtain ⟨vs, rest⟩ := ih
    cases s with
    | @returned u ok => exact ⟨u :: vs, by simp only [List.map_cons, ok, rest]⟩

def project (calls : List (Term × Term)) : Log :=
  calls.map fun (f,x) => (lower f, lower x)

private theorem nextWork (s : Same t a (.step b)) :
    ∃ u, a = .next u ∧ readback u = b := by
  cases s
  exact ⟨_,rfl,rfl⟩

private theorem asked (s : Same t a (.ask h x k)) :
    ∃ i d arg back, a = .request i d arg back ∧ ref i d = h ∧ quoteV arg = x ∧
      ∀ v, readback (back v) = k (quoteV v) := by
  cases s with
  | request saved => exact ⟨_,_,_,_,rfl,rfl,rfl,saved⟩

theorem replay (h : History e answers calls v) (same : readback w = lower e)
    (inputs : vs.map quoteV = answers.map lower) :
    ∃ n, ∀ m, run m w vs = if n ≤ m then some (project calls, v.map lower) else none := by
  induction h generalizing w vs with
  | done hv =>
    simp only [List.map_nil, List.map_eq_nil_iff] at inputs
    subst vs
    have s := step w
    rw [same, value hv] at s
    generalize eq : inspect w = a at s
    cases s with
    | returned ok =>
      refine ⟨1, fun m => ?_⟩
      cases m with
      | zero => rfl
      | succ => simp [run, eq, ok, project]
  | wait hc hf hx =>
    simp only [List.map_nil, List.map_eq_nil_iff] at inputs
    subst vs
    obtain ⟨k, hk, _⟩ := request hc hf hx
    have s := step w
    rw [same, hk] at s
    obtain ⟨_, _, _, _, eq, slot, argOk, _⟩ := asked s
    refine ⟨1, fun m => ?_⟩
    cases m with
    | zero => rfl
    | succ => simp [run, eq, project, slot, argOk]
  | localStep action _ ih =>
    cases action with
    | step hc red =>
      have s := step w
      rw [same, move hc red] at s
      obtain ⟨u, eq, uok⟩ := nextWork s
      obtain ⟨n, enough⟩ := ih uok inputs
      refine ⟨n+1, fun m => ?_⟩
      cases m with
      | zero => rfl
      | succ m => simp only [run, eq, enough, Nat.succ_le_succ_iff]
  | answer hc hf hx _ _ ih =>
    obtain ⟨k, hk, resume⟩ := request hc hf hx
    have s := step w
    rw [same, hk] at s
    obtain ⟨i, d, arg, back, eq, slot, argOk, saved⟩ := asked s
    cases vs with
    | nil => simp at inputs
    | cons r rs =>
      simp only [List.map_cons, List.cons.injEq] at inputs
      obtain ⟨n, enough⟩ := ih ((saved r).trans ((congrArg k inputs.1).trans (resume _))) inputs.2
      refine ⟨n+1, fun m => ?_⟩
      cases m with
      | zero => rfl
      | succ m => by_cases more : n ≤ m <;> simp [run, eq, enough, more, project, slot, argOk]

private theorem response (step : inspect w = .request i d x back)
    (h : run (n+1) w (r :: rs) = some (calls, out)) :
    ∃ tail, calls = (ref i d, quoteV x) :: tail ∧ run n (back r) rs = some (tail, out) := by
  cases rest : run n (back r) rs with
  | none => simp [run, step, rest] at h
  | some result =>
    obtain ⟨tail, v⟩ := result
    simp [run, step, rest] at h
    exact ⟨tail, h.1.symm, by rw [h.2]⟩

/-- The client has returned. Additional replies cannot be consumed,
    even with an arbitrarily larger instruction budget. -/
theorem surplus (h : run n w vs = some (calls, some v)) (r : Value) (rs : List Value) :
    ∀ m, run m w (vs ++ r :: rs) = none := by
  induction n generalizing w vs calls with
  | zero => simp [run] at h
  | succ n ih =>
    intro m
    cases m with
    | zero => rfl
    | succ m =>
      cases step : inspect w with
      | fault => cases vs <;> simp [run, step] at h
      | returned => cases vs <;> simp [run, step]
      | next u =>
        simp only [run, step] at h ⊢
        exact ih h m
      | request i d x back =>
        cases vs with
        | nil => simp [run, step] at h
        | cons y ys =>
          obtain ⟨tail, rfl, rest⟩ := response step h
          simp [run, step, ih rest m]

/-- Withholding any reply stops at that request. Its callee and argument
    are already visible, but nothing from the continuation is. -/
theorem withhold (h : run n w vs = some (calls, out)) (before : j < vs.length) :
    run n w (vs.take j) = some (calls.take (j+1), none) := by
  induction n generalizing w vs calls j with
  | zero => simp [run] at h
  | succ n ih =>
    cases vs with
    | nil => simp at before
    | cons r rs =>
      cases step : inspect w with
      | fault | returned => simp [run, step] at h
      | next u =>
        simp only [run, step] at h ⊢
        exact ih h before
      | request i d x back =>
        obtain ⟨tail, rfl, rest⟩ := response step h
        cases j with
        | zero => simp [run, step]
        | succ j =>
          have shorter := ih rest (Nat.lt_of_succ_lt_succ before)
          simp [run, step, shorter]

/-- Tie each recorded machine call to the immediate result type of the
    same source application, including when the reply is a closure. -/
theorem delivered {i : Nat} (h : History e rs (calls ++ pending) v)
    (checked : Host.Responses k ctx calls rs) (same : readback w = lower e)
    (inputs : vs.map quoteV = rs.map lower) (finished : run n w vs = some (events, out))
    (present : vs[i]? = some r) :
    ∃ host arg a b, events[i]? = some (host, arg) ∧
      Implements k [] ctx (.binary .arrow a b) host ∧
      Implements k [] ctx a arg ∧ Implements k [] ctx b (quoteV r) := by
  obtain ⟨m, result⟩ := replay h same inputs
  have observed := result n
  rw [finished] at observed
  split at observed
  · obtain ⟨rfl, _⟩ := Prod.mk.inj (Option.some.inj observed)
    have atReply := congrArg (fun a => a[i]?) inputs
    simp only [List.getElem?_map, present, Option.map_some] at atReply
    obtain ⟨u, taken, rep⟩ := Option.map_eq_some_iff.mp atReply.symm
    obtain ⟨f, x, _, call, site, reply⟩ := checked.pair taken
    cases site with
    | app fn arg =>
      obtain ⟨bound, _⟩ := List.getElem?_eq_some_iff.mp call
      exact ⟨lower f, lower x, _, _,
        by simp only [project, List.getElem?_map, List.getElem?_append_left bound,
          call, Option.map_some],
        ⟨_, fn, rfl⟩, ⟨_, arg, rfl⟩, ⟨u, reply, rep⟩⟩
  · contradiction

/-- A host can return the same callback with a different layout of
    captured values. Compare the code denoted by each pair of replies. -/
theorem sameRun (same : readback w = readback other) (n : Nat)
    (inputs : rs.map quoteV = ss.map quoteV) :
    run n w rs = run n other ss := by
  induction n generalizing w other rs ss with
  | zero => rfl
  | succ n ih =>
    have a := step w
    have b := step other
    rw [same] at a
    generalize action : tick (readback other) = event at a b
    cases event with
    | step code =>
      obtain ⟨l, left, hl⟩ := nextWork a
      obtain ⟨r, right, hr⟩ := nextWork b
      simp only [run, left, right, ih (hl.trans hr.symm) inputs]
    | ask f arg resume =>
      obtain ⟨i, d, x, next, left, lf, lx, restart⟩ := asked a
      obtain ⟨j, c, y, back, right, rf, ry, returnTo⟩ := asked b
      cases rs <;> cases ss <;> simp only [List.map_nil, List.map_cons,
        List.cons.injEq, reduceCtorEq] at inputs
      · simp only [run, left, right, lf, lx, rf, ry]
      · rename_i v vs u us
        have backEq := (restart v).trans ((congrArg resume inputs.1).trans (returnTo u).symm)
        simp only [run, left, right, lf, lx, rf, ry, ih backEq inputs.2]
    | value =>
      generalize left : inspect w = l at a
      generalize right : inspect other = r at b
      cases a with
      | returned h =>
        cases b with
        | returned g =>
          cases rs <;> cases ss <;> simp only [List.map_nil, List.map_cons,
            reduceCtorEq] at inputs <;> simp only [run, left, right, h, g]
    | fault =>
      generalize left : inspect w = l at a
      generalize right : inspect other = r at b
      cases a
      cases b
      cases rs <;> cases ss <;> simp only [run, left, right]

/-- Contract a prefix of local steps before execution. The saved
    instruction count is independent of what the host will do. -/
theorem skipLocal (steps : Execution.Steps Host.Local s t)
    (left : readback w = lower s) (right : readback other = lower t) :
    ∃ cost, ∀ n (rs ss : List Value), rs.map quoteV = ss.map quoteV →
      run (n + cost) w rs = run n other ss := by
  induction steps generalizing w with
  | done => exact ⟨0, fun n _ _ => sameRun (left.trans right.symm) n⟩
  | next localStep _ ih =>
    cases localStep with
    | step hc red =>
      have a := step w
      rw [left, move hc red] at a
      obtain ⟨u, first, next⟩ := nextWork a
      obtain ⟨cost, rest⟩ := ih next right
      refine ⟨cost+1, fun n rs ss => ?_⟩
      simp only [run, first]
      exact rest n rs ss

open Normalization.Declarations (Entry)

open Normalization.Modules (Preserves ReadsWithin EqualOn)

def lowerBody (env : Nat → Code) (e : Term) := subst env (lower e)

private theorem below {a b : Nat → Code}
    (same : EqualOn n (fun i => a (f i)) (fun i => b (g i))) :
    EqualOn (n+1) (fun i => push a (under f i)) (fun i => push b (under g i)) := by
  intro i h
  cases i with
  | zero => rfl
  | succ i => simp only [push, under, same i (Nat.lt_of_succ_lt_succ h)]

private theorem confined {a b : Nat → Code} (h : HasType k ks ts e t)
    (same : EqualOn ts.length (fun i => a (f i)) (fun i => b (g i))) :
    subst a (rename f (lower e)) = subst b (rename g (lower e)) := by
  induction h generalizing a b f g with
  | var h => exact same _ (List.getElem?_eq_some_iff.mp h).choose
  | unit => rfl
  | pair _ _ l r | app _ _ l r => simp only [lower, rename, subst, l same, r same]
  | lam _ _ ih => simp only [lower, rename, subst, ih (below same)]
  | tlam _ ih =>
    simp only [List.length_map] at ih
    simp only [lower, rename, subst, ih same]
  | letE _ _ rhs rest => simp only [lower, rename, subst, rhs same, rest (below same)]
  | tapp _ _ _ ih => simp only [lower, rename, subst, ih same]

theorem reads : ReadsWithin lowerBody := by
  intro _ _ _ _ _ _ _ _ h same
  simp only [lowerBody, rename_slots]
  exact confined h same

private abbrev install := Normalization.Modules.install lowerBody

private theorem entries (ds : List Entry) (env : Nat → Term) :
    ds.foldl install (fun i => lower (env i)) = fun i => lower (ds.foldl Host.install env i) := by
  induction ds generalizing env with
  | nil => rfl
  | cons d ds ih =>
    have next : install (fun i => lower (env i)) d = (fun i => lower (Host.install env d i)) := by
      funext i
      cases i with
      | zero => exact (substitution d.body env).symm
      | succ i => rfl
    simp only [List.foldl_cons, next, ih]

/-- Lower each definition separately and relocate the client from its
    own import order to the assembled slot order. -/
def bind (ops : Nat → Code) (ys : Layout) (us : List UnitPlan) (needs : Layout) (e : Term) : Work :=
  let env := (assemble ys us).foldl install ops
  let body := rename (locate needs (available ys us)) (lower e)
  prepare (fun i => .host i 0) (subst env body)

abbrev client := bind Code.var

theorem linked (ys : Layout) (us : List UnitPlan) (needs : Layout) (e : Term) :
    client ys us needs e = start (Host.linked ys us needs e) := by
  have eq := entries (assemble ys us) Term.var
  change (assemble ys us).foldl install Code.var = _ at eq
  simp only [client, bind, start, Host.linked, substitution, Host.realize, rename_slots, eq]

/-- Slot numbers may change, but each resolved import must still refer
    to the same supplied code. Compare work before execution, including
    the code stored under a type delay. -/
theorem preserve (keep : Preserves ys a zs b) (plan : Admitted k ys us)
    (scope : needs ⊆ available ys us) (checked : infer k [] (types needs) e = some t) :
    bind a ys us needs e = bind b zs us needs e := by
  have env := (Normalization.Modules.chain (read := lowerBody) reads keep plan).2
  have eq := confined (infer_sound _ checked) (Normalization.Modules.projected env scope)
  exact congrArg (prepare (fun i => .host i 0)) eq

/-- Provider slots and the consumer's own import list may both grow.
    Header admission resolves the old references to their old origins. -/
theorem moreImports (keep : Preserves ys a zs b) (plan : Admitted k ys us)
    (scope : needs ⊆ available ys us) (grow : needs ⊆ more)
    (changes : Normalization.Modules.AddsImports zs us vs)
    (target : more ⊆ available zs vs) (checked : infer k [] (types needs) e = some t) :
    bind a ys us needs e =
      bind b zs vs more (Normalization.Modules.widen needs more e) := by
  rw [preserve keep plan scope checked]
  obtain ⟨_, ports, code⟩ := Normalization.Modules.chainExtension changes
    (Normalization.Modules.chain (read := lowerBody) reads keep plan).1
  rw [ports] at target
  have eq := congrArg lower
    (Normalization.Modules.consumerExtension grow target checked).2.2
  simp only [rename_slots] at eq
  simp only [bind, code, ports, eq]

/-- Supply each external binding by declaration identity. Only slots
    inside the checked layout can be read by a linked client. -/
def supply (ops : Nat → Code) (ys : Layout) (i : Nat) : Code :=
  match ys[i]? with
  | some p => ops p.1
  | none => .var i

theorem stable (ops : Nat → Code) (grow : ys ⊆ zs) :
    Preserves ys (supply ops ys) zs (supply ops zs) := by
  refine ⟨grow, fun p mem => ?_⟩
  have left := List.idxOf_lt_length_iff.mpr mem
  have right := List.idxOf_lt_length_iff.mpr (grow mem)
  rw [supply, supply, List.getElem?_eq_getElem left, List.getElem?_eq_getElem right,
    List.getElem_idxOf, List.getElem_idxOf]

/-- Follow the imported references all the way to host requests.
    The declarations that survive the header change keep their host
    implementations. Neither input slot order is fixed. -/
theorem byName (growth : Header.Grows w v) (ok : Header.admit env = true)
    (also : Header.admit larger = true) (add : env ⊆ larger)
    (old : Normalization.Modules.importSlots decode w env c earlier = some needs)
    (new : Normalization.Modules.importSlots decode v larger c sites = some more)
    (used : earlier ⊆ sites) (providers : ys ⊆ zs)
    (plan : Admitted k ys us) (scope : needs ⊆ available ys us)
    (changes : Normalization.Modules.AddsImports zs us vs)
    (target : more ⊆ available zs vs) (checked : infer k [] (types needs) e = some t)
    (ops : Nat → Code) (n : Nat) (inputs : rs.map quoteV = ss.map quoteV) :
    run n (bind (supply ops ys) ys us needs e) rs =
      run n (bind (supply ops zs) zs vs more (Normalization.Modules.widen needs more e)) ss := by
  have includes := Normalization.Modules.importedSubset growth ok also add old new used
  rw [moreImports (stable ops providers) plan scope includes changes target checked]
  exact sameRun rfl n inputs

private theorem advanceTypes
    (ready : inspect (bind ops ys us needs e) = .returned (.host i n)) (args : List Ty) :
    inspect (bind ops ys us needs (args.foldl Term.tapp e)) =
      .returned (.host i (n + args.length)) := by
  induction args generalizing e n with
  | nil => exact ready
  | cons a args ih =>
    have next : inspect (bind ops ys us needs (.tapp e a)) = .returned (.host i (n+1)) := by
      change waitFor _ _ (inspect (bind ops ys us needs e)) = _
      rw [ready]
      rfl
    rw [List.foldl_cons, ih next, List.length_cons]
    congr 2
    omega

/-- Comparing two runs alone cannot tell if they both call the wrong
    host. Evaluate the argument with the resolved operation waiting,
    then send the actual value to that operation. -/
theorem importedCall {i : Nat}
    (built : Normalization.Modules.importSlots decode w env c sites = some needs)
    (atSite : sites[i]? = some site)
    (hit : Header.resolve w env site.1 c site.2 = some (.imported p n d))
    (provided : (d.identity, decode d.signature) ∈ ys)
    (free : ∀ u ∈ us, ∀ defn ∈ u.code, defn.1 ∉ ys.map Prod.fst)
    (args : List Ty) (arg : Term) :
    let load := bind (supply Code.var ys) ys us needs
    inspect (load (.app (args.foldl Term.tapp (.var i)) arg)) =
      waitFor (.call (.loaded (.host d.identity args.length)) ·)
        (fun x => .request d.identity args.length x Work.loaded) (inspect (load arg)) := by
  have key := Normalization.Modules.slotAt built atSite hit
  have keep := Normalization.Modules.external lowerBody (stable Code.var (List.Subset.refl ys)) free
  have exactName := keep.meaning _ provided
  let load := bind (supply Code.var ys) ys us needs
  have ref : inspect (load (.var i)) = .returned (.host d.identity 0) := by
    simp only [load, bind, lower, rename, subst, locate, key, ← exactName]
    rw [supply, List.getElem?_eq_getElem (List.idxOf_lt_length_iff.mpr provided), List.getElem_idxOf]
    rfl
  have callee := advanceTypes ref args
  rw [Nat.zero_add] at callee
  dsimp only
  change inspect (.call (load (args.foldl Term.tapp (.var i))) (load arg)) = _
  rw [inspect, callee]
  rfl

theorem interaction (h : History (Host.linked ys us needs e) answers calls v) :
    (∃ vs : List Value, vs.map quoteV = answers.map lower) ∧
    ∀ vs : List Value, vs.map quoteV = answers.map lower →
      ∃ n, ∀ m, run m (client ys us needs e) vs =
        if n ≤ m then some (project calls, v.map lower) else none := by
  rw [linked]
  exact ⟨replies h, fun _ inputs => replay h (entry _) inputs⟩

namespace Example

private def fn := Ty.binary .arrow .unit .unit
private def bound := Ty.binary .arrow (.bound 0) (.bound 0)
private def identity := Ty.all .star (.binary .arrow bound bound)
private def ports : Layout := [(10, fn), (11, identity)]
private def needs : Layout := [(11, identity), (10, fn)]
private def cb := Term.lam .unit (.app (.var 2) (.var 0))
private def invoke := Term.app (.app (.tapp (.var 0) .unit) cb) .unit

-- The provider returns its argument. Applying the returned closure calls
-- the other provider, captured before the first reply.
example : infer (fun _ => none) [] (Normalization.Modules.types needs) invoke = some .unit := rfl
example :
    let saved := Term.lam .unit (.app (.var 1) (.var 0))
    Host.Responses (fun _ => none) (types ports)
      [(.tapp (.var 1) .unit, saved), (.var 0, .unit)] [saved, .unit] :=
  ⟨[fn, .unit], rfl, rfl⟩

private theorem answered :
    let saved := Term.lam .unit (.app (.var 1) (.var 0))
    History (Host.linked ports [] needs invoke) [saved, .unit]
      [(.tapp (.var 1) .unit, saved), (.var 0, .unit)] (some .unit) := by
  refine .answer (c := fun f => .app f .unit)
    (.callee .hole) (.specialize .item) .lam .lam ?_
  refine .localStep (.step (c := fun t => t) .hole (.beta .unit)) ?_
  exact .answer (c := fun t => t) .hole .item .unit .unit (.done .unit)

example :
    let saved := Value.closure (.app (.var 1) (.var 0)) (fun i => .host i 0)
    run 4 (client ports [] needs invoke) [saved, .unit] =
      some ([(.force (.var 1), quoteV saved), (.var 0, .unit)], some .unit) := rfl

-- One host stores the callback's provider first. Another keeps a
-- spare binding in front. Reading the old slot calls host 2 instead.
example :
    let body := fun i => Code.app (.var i) (.var 0)
    let old := Value.closure (body 1) (fun i => .host i 0)
    let env := extend (.host 2 0) (fun i => .host i 0)
    let moved := Value.closure (body 2) env
    let stale := Value.closure (body 1) env
    let ask := (.force (.var 1), quoteV old)
    let more := ports ++ [(12, fn)]
    let w := client more [] needs invoke
    infer (fun _ => none) [] (types more) (Host.linked more [] needs invoke) = some .unit ∧
    quoteV old = quoteV moved ∧
    (∀ n, run n w [old] = run n w [moved]) ∧
    run 3 w [moved] = some ([ask, (.var 0, .unit)], none) ∧
    run 3 w [stale] = some ([ask, (.var 2, .unit)], none) :=
  ⟨rfl, rfl, fun n => sameRun rfl n rfl, rfl, rfl⟩

-- Stop after the first reply. The second request is already visible.
example :
    let saved := Term.lam .unit (.app (.var 1) (.var 0))
    History (Host.linked ports [] needs invoke) [saved]
      [(.tapp (.var 1) .unit, saved), (.var 0, .unit)] none :=
  History.withhold answered (j := 1) (by decide)

example :
    let saved := Value.closure (.app (.var 1) (.var 0)) (fun i => .host i 0)
    run 3 (client ports [] needs invoke) [saved] =
      some ([(.force (.var 1), quoteV saved), (.var 0, .unit)], none) := rfl

-- With no replies the host has only seen the first request.
example :
    let saved := Value.closure (.app (.var 1) (.var 0)) (fun i => .host i 0)
    run 4 (client ports [] needs invoke) [] =
      some ([(.force (.var 1), quoteV saved)], none) := rfl

-- The wrapper closes over the second of two equally typed providers.
-- A new provider moves both slots, leaving the call to host 1 intact.
private def wrapper : UnitPlan :=
  ⟨[(10, fn), (11, fn)], [(12, ⟨fn, .lam .unit (.app (.var 2) (.var 0))⟩)]⟩

example :
    let old := [(10, fn), (11, fn)]
    let more := (20, fn) :: old
    let ops := Normalization.Expr.cons (Code.var 5) Code.var
    let call := Term.app (.var 0) .unit
    let initial := client old [wrapper] [(12, fn)] call
    let grown := bind ops more [wrapper] [(12, fn)] call
    let imports := [(20, fn), (12, fn)]
    let term := Normalization.Modules.widen [(12, fn)] imports call
    let changed := UnitPlan.mk more (Normalization.Modules.reindex (locate old more) wrapper.code)
    let enlarged := bind ops more [changed] imports term
    Admitted (fun _ => none) old [wrapper] ∧
      Normalization.Modules.AddsImports more [wrapper] [changed] ∧
      initial = grown ∧ grown = enlarged ∧
      run 2 enlarged [] = some ([(.var 1, .unit)], none) :=
  ⟨.next (fun _ h => h) rfl .done, .next (fun _ h => List.mem_cons_of_mem _ h)
    (fun _ h => h) .done, rfl, rfl, rfl⟩

-- Both providers export the same function type. A new import adds
-- a local name and moves the existing provider to the second slot.
-- The original call must still address host 10.
example :
    let world : Header.World := fun p n =>
      if n == 0 && (p == [0] || p == [1]) then
        some ⟨.all, if p == [0] then 10 else 11, 0, false⟩ else none
    let env : Header.Header := [(3, .qualifier [0])]
    let added := (4, Header.Origin.item [1] 0) :: env
    let atName : Normalization.Modules.Site := (fun _ => none, .member 3 0)
    let extra : Normalization.Modules.Site := (fun _ => none, .bare 4)
    let slots := Normalization.Modules.importSlots (fun _ => fn) world
    let src : Layout := [(10, fn)]
    let more : Layout := [(11, fn), (10, fn)]
    let call := Term.app (.var 0) .unit
    let before := bind (supply Code.var src) src [] src call
    let after := fun body => bind (supply Code.var more) more [] more body
    slots env [] [atName] = some src ∧ slots added [] [extra, atName] = some more ∧
    infer (fun _ => none) [] (types more) call = some .unit ∧
    run 1 before [] = some ([(.var 10, .unit)], none) ∧
    run 1 (after (Normalization.Modules.widen src more call)) [] = some ([(.var 10, .unit)], none) ∧
    run 1 (after call) [] = some ([(.var 11, .unit)], none) :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

-- An unrelated definition shifts the physical slot. Reusing the host
-- identity would silently turn a request into a local computation.
example :
    let ty := Ty.all .star (.all .star fn)
    let hosts : Layout := [(13,ty), (10,ty)]
    let body := Term.tlam .star (.tlam .star (.lam .unit .unit))
    let middle := fun key => UnitPlan.mk [] [(key,⟨ty,body⟩)]
    let callee := fun i => Term.tapp (.tapp (.var i) .unit) .unit
    let use := Term.app (callee 0) (.app (callee 1) .unit)
    let work := fun key => bind (supply Code.var hosts) hosts [middle key] [(10,ty),(13,ty)] use
    let inner := (ref 13 2, Code.unit)
    let outer := (ref 10 2, Code.unit)
    infer (fun _ => none) [] [ty, ty] use = some .unit ∧
    infer (fun _ => none) [] [] body = some ty ∧
    run 1 (work 12) [] = some ([inner], none) ∧
    run 2 (work 12) [.unit] = some ([inner, outer], none) ∧
    run 5 (work 10) [.unit] = some ([inner], some .unit) :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

end Example

end Kio.Backend.Interaction

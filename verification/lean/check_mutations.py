"""Check that each wrong operation computes its counterexample and fails its proof."""

import subprocess
import sys
from pathlib import Path


def check_mutation(lean, build, name, old, new, counterexample, *,
                   module="KioPrime/Types.lean", namespace="Kio.Prime",
                   theorem="theorem subst_sound", until="theorem subst_complete"):
    source = Path(module).read_text()
    if source.count(old) != 1:
        sys.exit(f"{name}: update the mutation to match the operation")
    mutated = source.replace(old, new)
    # First require the mutated operation to elaborate and compute this precise
    # bad answer. Then require the unchanged general proof to reject it.
    start = mutated.index(theorem)
    witness = mutated[:start] + counterexample + f"\nend {namespace}\n"
    work = build / name
    work.mkdir()
    for filename, code, should_pass in [
        ("Witness.lean", witness, True), ("Mutant.lean", mutated, False)
    ]:
        (work / filename).write_text(code)
        check = subprocess.run(
            [lean, "-DwarningAsError=true", filename], cwd=work, text=True,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        if should_pass:
            accepted = check.returncode == 0
        else:
            proof_start_line = mutated[:start].count("\n") + 1
            proof_end_line = mutated[:mutated.index(until)].count("\n")
            accepted = check.returncode == 1 and any(
                line.startswith(f"Mutant.lean:{n}:") and "error:" in line
                for line in check.stdout.splitlines()
                for n in range(proof_start_line, proof_end_line + 1)
            )
        if not accepted:
            sys.exit(f"{name}, {filename}: unexpected Lean result\n{check.stdout}")
    print(f"{name}: wrong result computed; {theorem} rejected the mutation")


def check_value_substitution(lean, build):
    module = "KioPrime/ValueReduction.lean"
    check_mutation(lean, build, "capture-term-type-variable",
                   "body.substituteValues (fun i => (replace i).liftType 0)",
                   "body.substituteValues replace",
                   """example :
    let body := Term.tlam .star (.var 0)
    let argument := Term.lam (.bound 0) (.var 0)
    let captured := Ty.binary .arrow (.bound 0) (.bound 0)
    infer (fun _ => none) [.star] [] (body.substituteValues (fun _ => argument)) =
      some (.all .star captured) := rfl
""",
                   module=module, theorem="theorem HasType.substituteValues",
                   until="private def replaceHead")
    check_mutation(lean, build, "capture-term-value-variable",
                   "| i+1 => (replace i).renameValue Nat.succ",
                   "| i+1 => replace i",
                   """example :
    let body := Term.lam .unit (.var 1)
    let captured := Ty.binary .arrow .unit .unit
    infer (fun _ => none) [] [.binary .product .unit .unit]
      (body.substituteValues (fun _ => Term.var 0)) = some captured := rfl
""",
                   module=module, theorem="private theorem substitute_underValue",
                   until="theorem HasType.substituteValues")


def check_type_substitution(lean, build):
    controls = {"module": "KioPrime/TypeReduction.lean",
                "theorem": "theorem HasType.substituteType", "until": "inductive TypeHeadStep"}
    check_mutation(lean, build, "capture-type-beta-argument",
                   "body.substituteType (slot + 1) (liftAt 0 arg)",
                   "body.substituteType (slot + 1) arg",
                   """example :
    let body := Term.tlam .star (.lam (.bound 1) (.var 0))
    let captured := Ty.binary .arrow (.bound 0) (.bound 0)
    infer (fun _ => none) [.star] [] (body.substituteType 0 (.bound 0)) =
      some (.all .star captured) := rfl
""", **controls)
    check_mutation(lean, build, "ignore-type-beta-written-argument",
                   ".tapp (f.substituteType slot arg) (substAt slot arg a)",
                   ".tapp (f.substituteType slot arg) a",
                   """example :
    let identity := Term.tlam .star (.lam (.bound 0) (.var 0))
    let body := Term.tlam .star (.tapp identity (.bound 1))
    let stale := Ty.binary .arrow (.bound 1) (.bound 1)
    infer (fun _ => none) [.star] [] (body.substituteType 0 .unit) =
      some (.all .star stale) := rfl
""", **controls)


def check_compatible_step(lean, build):
    check_mutation(lean, build, "swap-pair-children-on-right-step",
                   "CompatibleStep (.pair l r) (.pair l r')",
                   "CompatibleStep (.pair l r) (.pair r' l)",
                   """def left : Term := .lam .unit (.var 0)
def source : Term := .pair left (.letE .unit (.var 0))
def wrong : Term := .pair .unit left
def arrow : Ty := .binary .arrow .unit .unit
example : CompatibleStep source wrong := .pairRight (.valueHead .letE)
example : infer (fun _ => none) [] [] source = some (.binary .product arrow .unit) := rfl
example : infer (fun _ => none) [] [] wrong = some (.binary .product .unit arrow) := rfl
""",
                   module="KioPrime/CompatibleReduction.lean",
                   theorem="theorem CompatibleStep.preserves", until="inductive PureValue")


def check_progress(lean, build):
    check_mutation(lean, build, "require-value-inside-lambda",
                   "| lam : PureValue (.lam a body)",
                   "| lam : PureValue body → PureValue (.lam a body)",
                   """def identity : Term := .lam .unit (.var 0)
example : infer (fun _ => none) [] [] identity = some (.binary .arrow .unit .unit) := rfl
example : ¬ PureValue identity ∧ ∀ reduct, ¬ CompatibleStep identity reduct := by
  constructor
  · intro value
    change PureValue (.lam .unit (.var 0)) at value
    cases value with
    | lam body => cases body
  · intro reduct step
    change CompatibleStep (.lam .unit (.var 0)) reduct at step
    cases step with
    | valueHead head => cases head
    | typeHead head => cases head
    | lamBody body =>
      cases body with
      | valueHead head => cases head
      | typeHead head => cases head
""",
                   module="KioPrime/CompatibleReduction.lean",
                   theorem="theorem HasType.progress", until="end Kio.Prime")


def check_result_head(lean, build):
    check_mutation(lean, build, "treat-free-result-slot-as-fixed",
                   "| none, .slot _ => false", "| none, .slot _ => true",
                   """example : resultHasNoReturnedForall (.slot 0) none = true := rfl

example : hasNonForallHead ((Shape.slot 0).value
    (fun _ => .all .star (.binary .arrow (.bound 0) (.bound 0)))) = false := rfl
""",
                   module="KioSurface/Ordinary.lean", namespace="Kio.Surface.Ordinary",
                   theorem="theorem resultHasNoReturnedForall_iff",
                   until="theorem resolvedResultHasNoReturnedForall_iff")


def check_normalization(lean, build):
    check_mutation(lean, build, "forget-type-stage",
                   "def force (e : Expr) := app e (lam (var 0))", "def force (e : Expr) := e",
                   """example : erase (.tapp (.tlam .star .unit) .unit) =
    delay (lam (var 0)) := rfl
""",
                   module="KioPrime/Simulation.lean", namespace="Kio.Prime.Normalization",
                   theorem="theorem simulation", until="end Kio.Prime.Normalization")
    check_mutation(lean, build, "reverse-injection-handlers",
                   "lam (lam (app (s.select (var 1) (var 0)", "lam (lam (app (s.select (var 0) (var 1)",
                   """example : inject .left unit = lam (lam (app (var 0) unit)) := rfl
end Primitive
""",
                   module="KioPrime/Primitives.lean",
                   namespace="Kio.Prime.Normalization",
                   theorem="theorem injection", until="theorem dispatch")


def check_boundaries(lean, build):
    check_mutation(lean, build, "resume-inside-the-let-body",
                   "Context (fun x => .letE (c x) b)",
                   "Context (fun x => .letE b (c x))",
                   """example : Context (fun x => .letE .unit x) := .rhs .hole
example : infer (fun _ => none) [] [] (.letE .unit (.var 0)) = some .unit := rfl
example : infer (fun _ => none) [] [] (.var 0) = none := rfl
""",
                   module="KioPrime/Host.lean", namespace="Kio.Prime.Host",
                   theorem="theorem Context.extract", until="private def Active")
    check_mutation(lean, build, "capture-payload-in-projector",
                   "(v.liftType 0).substituteValues (fun i => .var (i+1))",
                   "(v.liftType 0).substituteValues (fun i => .var i)",
                   """example : infer (fun _ => none) [] [.unit]
    (expose (.bind .star (.body (.bound 0))) [.unit] (.var 0)) = none := rfl
""",
                   module="KioPrime/Nominal.lean", namespace="Kio.Prime.Nominal",
                   theorem="theorem exposeTyped", until="theorem projectPreserves")


def check_backend(lean, build):
    controls = dict(module="KioSurface/Backend.lean", namespace="Kio.Backend")
    check_mutation(lean, build, "reverse-arguments",
                   "stage rest (v :: acc)", "stage rest (acc ++ [v])",
                   """example :
    (stage [ret 1, ret 2] [] () : Outcome Unit Nat (List Nat)).answer =
      .ok [2, 1] := rfl
""", **controls, theorem="theorem staged", until="def application")
    check_mutation(lean, build, "skip-right-factory",
                   """prepare r fun b =>
    match x with
    | .inl p => a p
    | .inr q => b q""",
                   """match x with
    | .inl p => a p
    | .inr q => prepare r fun b => b q""",
                   """example :
    (dispatch (ret (.inl 1)) (.ready (fun x : Nat => ret x))
      (.compute (fun _ => ⟨[(7 : Nat)], (), .ok (fun y : Nat => ret y)⟩)) ()).trace = [ ] := rfl
""", **controls, theorem="theorem either_order", until="inductive Spine")
    check_mutation(lean, build, "wrong-arm",
                   "(p.1 + 1, p.2)", "(p.1, p.2)",
                   """example : indexed [fun _ => 0, fun _ => 1] (.next (.stop ())) =
    some 0 := rfl
""", **controls, theorem="theorem chain", until="def inject")
    check_mutation(lean, build, "overwrite-owner",
                   "if (resolve key env).isSome then", "if false then",
                   """example : claim [(0, 1)] 2 [0] = some [(0, 2), (0, 1)] := rfl
""", **controls, theorem="theorem reservation", until="def extend")
    tags = """example :
    let c : Encoding (List Bool) :=
      ⟨(false :: ·), (true :: ·), (fun
        | true :: xs => .inr xs
        | _ :: xs => .inl xs
        | [] => .inl []), (fun _ => rfl), (fun _ => rfl)⟩
"""
    check_mutation(lean, build, "peel-terminal",
                   "| 0, v => .stop v", "| 0, v => .next (.stop v)",
                   tags + """    decode (peel c 1 (encode c 1 1 [])) = (2, []) := rfl
""", **controls, theorem="theorem roundtrip", until="theorem dispatch_payload")
    loop = dict(module="KioSurface/BackendDispatch.lean", namespace="Kio.Backend")
    check_mutation(lean, build, "miss-advance",
                   "walk c n (i+1) y", "walk c n i y",
                   tags + "    walk c 2 0 [true, false] = (0, []) := rfl\n",
                   **loop, theorem="theorem walk_decode", until="abbrev Arm")
    check_mutation(lean, build, "factory-before-scrutinee",
                   "seqRun input fun v => prepare first fun f =>",
                   "prepare first fun f => seqRun input fun v =>",
                   tags + """    let input : Run Unit Nat (List Bool) := fun _ => ⟨[1], (), .ok [true]⟩
    let first : Factory Unit Nat (Arm Unit Nat (List Bool) Nat) :=
      .compute (fun _ => ⟨[2], (), .ok (fun _ => ret 0)⟩)
    (fused c input first [] (fun _ => ret 1) (ret 2) ()).trace = [2, 1] := rfl
""", **loop, theorem="theorem fused_call", until="def resumePair")
    check_mutation(lean, build, "reverse-inner-handlers",
                   "dispatch (ret (c.view tail)) l r", "dispatch (ret (c.view tail)) r l",
                   tags + """    let factory (n : Nat) : Factory Unit Nat (Arm Unit Nat (List Bool) Nat) :=
      .compute (fun _ => ⟨[n], (), .ok (fun _ => ret n)⟩)
    let last := resumePair c (factory 1) (factory 2)
    ((switchBody c last [fun _ => ret 0] [true, false]).getD (ret 3) ()).trace = [2, 1] := rfl
""", **loop, theorem="theorem stopped_chain", until="end Kio.Backend")
    check_mutation(lean, build, "wrong-declared-result",
                   "(p : V × V) : V := p.1", "(p : V × V) : V := p.2",
                   "example : erasedLeft (1, 2) = 2 := rfl",
                   **controls, theorem="theorem keep_left", until="theorem callback")
    check_mutation(lean, build, "swap-parameter-slots",
                   "| _, _, .env, slots => slots",
                   """| .pair (.param _) (.param _), _, .env, slots => (slots.2, slots.1)
  | _, _, .env, slots => slots""",
                   """example :
    let ctx := Shape.pair (.param 0) (.param 1)
    target Nat (.left (.env : Expr ctx ctx)) ((1 : Nat), (2 : Nat)) = (2 : Nat) := rfl
""", module="KioSurface/BackendTyped.lean", namespace="Kio.Backend.Typed",
                   theorem="theorem agreement", until="end Kio.Backend.Typed")
    check_mutation(lean, build, "replace-captured-host",
                   "  fn.body fn.saved x\n", "  fn.body guest x\n",
                   """example : invoke 2 ⟨1, fun host _ => host⟩ () = 2 := rfl
""", **controls, theorem="theorem retained", until="abbrev Heap")
    names = dict(module="KioSurface/BackendNames.lean", namespace="Kio.Backend")
    check_mutation(lean, build, "consult-only-first-owner",
                   "env.any fun p =>", "(env.take 1).any fun p =>",
                   """example :
    let overlaps := fun (x y : Nat) => x % 2 == y % 2
    busy overlaps [(3, 1), (3, 2)] 3 4 = false := rfl
""", **names, theorem="theorem project_reservation", until="def record")
    check_mutation(lean, build, "drop-surviving-assignments",
                   "record overlaps ((key, owner) :: env) more",
                   "record overlaps [(key, owner)] more",
                   """example :
    record (fun _ _ => true) [(3, 2)] [(4, 1)] = some [(4, 1)] := rfl
""", **names, theorem="theorem shared_history", until="end Kio.Backend")
    groups = dict(module="KioSurface/BackendStages.lean", namespace="Kio.Backend.Stages")
    check_mutation(lean, build, "drop-nullary-invocation",
                   "args.map Op.read ++ .invoke :: code later",
                   "if args.isEmpty then code later else args.map Op.read ++ .invoke :: code later",
                   """example : (target (σ := Nat) (E := Nat) (fun v _ s => ⟨[9], s, .ok v⟩)
    (ret 0) [[]] 0).trace = [] := rfl
""", **groups, theorem="theorem ordered", until="theorem append")
    check_mutation(lean, build, "invoke-with-reversed-arguments",
                   "apply v acc.reverse", "apply v acc",
                   """example : (target (σ := Nat) (E := Nat) (fun v args s => ⟨args, s, .ok v⟩)
    (ret 0) [[ret 1, ret 2]] 0).trace = [2, 1] := rfl
""", **groups, theorem="theorem reads", until="theorem ordered")
    check_mutation(lean, build, "read-next-group-early",
                   "args.map Op.read ++ .invoke :: code later",
                   "args.map Op.read ++ code later ++ [.invoke]",
                   """example : (target (σ := Nat) (E := Nat) (fun v _ s => ⟨[9], s, .ok v⟩)
    (ret 0) [[], [fun s => ⟨[1], s, .ok 2⟩]] 0).trace = [1, 9, 9] := rfl
""", **groups, theorem="theorem ordered", until="theorem append")
    allocation = dict(module="KioSurface/BackendAllocation.lean", namespace="Kio.Backend")
    check_mutation(lean, build, "ignore-native-exclusions",
                   "match (keys r).find? (available o env r)",
                   "match (keys r).find? (fun k => !busy o env k r.owner)",
                   """example : passNames (fun _ _ => true) (fun r => [r.preferred]) []
    [⟨0, 1, [], [1]⟩] = ([(1, 0)], []) := rfl
""", **allocation, theorem="theorem pass_correct", until="def Request.keys")
    check_mutation(lean, build, "forget-displaced-owners",
                   "passNames o Request.fallbacks preferred retry",
                   "passNames o Request.fallbacks preferred (retry.take 0)",
                   """example : allocate (fun _ _ => true) [(4, 2)]
    [⟨1, 4, [5], []⟩] = ([(4, 2)], []) := rfl
""", **allocation, theorem="theorem epoch_correct", until="theorem blocked_bound")
    wrappers = dict(module="KioSurface/BackendWrappers.lean", namespace="Kio.Backend")
    check_mutation(lean, build, "outer-result-first",
                   "descend body bs (b.exit :: pending) x", "descend body bs (pending ++ [b.exit]) x",
                   """example :
    let log (n : Nat) : Boundary Unit Nat Unit :=
      ⟨ret, fun v s => ⟨[n], s, .ok v⟩⟩
    (descend ret [log 1, log 2] [] () ()).trace = [1, 2] := rfl
""", **wrappers, theorem="theorem boundary_order", until="theorem forwarded_call")
    check_mutation(lean, build, "forget-later-visit",
                   "frame ++ collectReads owner rest", "frame",
                   """example :
    let layers := [(1, []), (2, []), (1, [(0, 1)])]
    agrees (fun _ => 0) [collectReads 1 layers] = true := rfl
""", **wrappers, theorem="theorem grouped_reads", until="end Kio.Backend")
    check_mutation(lean, build, "include-another-instance",
                   "if owner = key then frame ++", "if owner ≤ key then frame ++",
                   """example :
    agrees (fun _ => 0) [collectReads 1 [(2, [(0, 1)])]] = false := rfl
""", **wrappers, theorem="theorem grouped_reads", until="end Kio.Backend")
    check_mutation(lean, build, "skip-result",
                   "agrees h stack && valid a", "agrees h stack && (valid a || true)",
                   """example :
    (finish (E := Nat) (fun _ => 0) [] (fun _ => false) (.ok 1)).1 = .returned 1 := rfl
""", **controls, theorem="theorem return_guard", until="theorem cleanup")
    check_mutation(lean, build, "stale-frame",
                   "(reply, stack.tail)", "(reply, stack)",
                   """example :
    (finish (fun _ => 0) [[]] (fun _ : Nat => true) (.error 1)).2 = [[]] := rfl
""", **controls, theorem="theorem cleanup", until="theorem unwind")
    check_mutation(lean, build, "skip-reentry",
                   "if agrees h outer && admit then", "if admit then",
                   """example :
    (checked [[(0, 1)]] [] (fun _ => true) true (fun h => ⟨[(3 : Nat)], h, .ok 2⟩)
      (fun _ => 0)).1 = [3] := rfl
""", **controls, theorem="theorem reentry", until="theorem preservation")


def check_repl(lean, build):
    controls = dict(module="KioSurface/Repl.lean", namespace="Kio.Repl")
    check_mutation(lean, build, "keep-only-unloaded",
                   "roots.filter (· != target)", "roots.filter (· == target)",
                   "example : remaining [0, 1] 0 = [0] := rfl", **controls,
                   theorem="theorem unload", until="theorem safe_unload")
    check_mutation(lean, build, "erase-outer-scope",
                   "scope := wrapper :: s.scope", "scope := [wrapper]",
                   'example : (wrapped 1 ⟨0, [0], "x"⟩).scope = [1] := rfl',
                   **controls, theorem="theorem same_bindings", until="theorem same_references")
    check_mutation(lean, build, "invalid-is-impure",
                   "else if ordinaryOK then .impureUse else .rejected",
                   "else if ordinaryOK then .impureUse else .impureUse",
                   "example : judge false false = .impureUse := rfl",
                   **controls, theorem="theorem purity", until="inductive Form")
    check_mutation(lean, build, "invent-host-unit",
                   "x) (b.substituteValue x)", "x) (b.substituteValue .unit)",
                   "example : Step (.app (.lam .unit (.var 0)) (.app (.var 0) .unit)) .unit := "
                   "Step.beta ⟨_, .apply .external .unit⟩",
                   **controls, theorem="theorem compatible", until="theorem progress")


def check_editor(lean, build):
    module = "KioSurface/Editor.lean"
    check_mutation(lean, build, "edit-every-spelling",
                   "if s.resolve names = some key then fresh else s.text",
                   "if s.resolve names = some key then fresh else fresh",
                   'example : spelling (fun _ => "x") 1 "y" ⟨0, [0], "x"⟩ = "y" := rfl',
                   module=module, namespace="Kio.Editor",
                   theorem="theorem preserves_iff", until="theorem all_bindings")
    check_mutation(lean, build, "cut-one-unit-per-scalar",
                   "cut (n - width a) rest", "cut (n - 1) rest",
                   "example : cut (fun _ : Nat => 2) 2 [1] = none := rfl",
                   module=module, namespace="Kio.Editor.Ranges",
                   theorem="theorem split_at", until="def change")
    check_mutation(lean, build, "discard-unresolved-candidate",
                   "| hole, _ | _, hole => true", "| hole, _ | _, hole => false",
                   "example : matchesType hole (atom 1) = false := rfl",
                   module=module, namespace="Kio.Editor.Completion",
                   theorem="theorem common", until="/-- After explicit specialization")
    check_mutation(lean, build, "skip-ordinary-argument",
                   "matchesType packet domain && accepts rest packets goal",
                   "matchesType packet packet && matchesType domain domain && accepts rest packets goal",
                   "example : accepts (join 1 (atom 1) (atom 2)) [atom 2] (atom 2) = true := rfl",
                   module=module, namespace="Kio.Editor.Completion",
                   theorem="theorem stages", until="def ordinaryMenu")
    check_mutation(lean, build, "put-last-receiver-first",
                   "if step.first then inner :: others else others ++ [inner]",
                   "if step.first then inner :: others else inner :: others",
                   """example : lowered (fun _ args => args.headD 0) 2
    (⟨0, [1], [], false⟩ : Frame Nat Nat) = 2 := rfl""",
                   module=module, namespace="Kio.Editor.Rewrite",
                   theorem="theorem endpoint", until="theorem chain")


def check_operations(lean, build):
    op = dict(module="KioSurface/Operation.lean", namespace="Kio.Operation")
    check_mutation(lean, build, "keep-newest-fault",
                   "s.first.or (some f)", "(some f).or s.first",
                   """example : (advance ⟨1, some .initial⟩ (.fault .recursive)).1.first =
    some .recursive := rfl""", **op, theorem="theorem exact", until="def run")
    check_mutation(lean, build, "retain-fault-after-exit",
                   "⟨0, none⟩, s.first", "⟨0, s.first⟩, s.first",
                   """example : (advance ⟨1, some .initial⟩ .leave).1.first =
    some .initial := rfl""", **op, theorem="theorem exact", until="def run")
    check_mutation(lean, build, "publish-to-other-thread",
                   "if j = i then", "if j ≠ i then",
                   """example : (dispatch (fun _ => ⟨1, none⟩) 5 (.fault .initial) 6).first =
    some .initial := rfl""", **op, theorem="theorem isolation", until="theorem finish_root")
    check_mutation(lean, build, "undercount-successor",
                   "| .succ :: rest => count rest + 1", "| .succ :: rest => count rest",
                   "example : count [.succ] = 0 := rfl", **op,
                   theorem="theorem sufficient", until="theorem tight")


def check_machine(lean, build):
    machine = dict(module="KioSurface/BackendMachine.lean", namespace="Kio.Backend.Machine")
    check_mutation(lean, build, "discard-type-stage",
                   "| .delay b => .step b", "| .delay _ => .value",
                   "example : tick (.force (.delay .unit)) = .value := rfl",
                   **machine, theorem="theorem redex", until="theorem move")
    check_mutation(lean, build, "wrong-host-argument",
                   "then .ask f a id", "then .ask f .unit id",
                   """example : tick (.app (.var 0) (.var 1)) =
    .ask (.var 0) .unit id := rfl""",
                   **machine, theorem="theorem request", until="inductive Stop")
    check_mutation(lean, build, "lose-suspended-callee",
                   "fun v => wrap (k v)", "fun v => k v",
                   """example : tick (.app (.lam .unit) (.app (.var 1) .unit)) =
    .ask (.var 1) .unit id := rfl""",
                   **machine, theorem="theorem request", until="inductive Stop")
    check_mutation(lean, build, "accept-unrelated-implementation",
                   "decide (lower body = code)", "(decide (lower body = code) || true)",
                   """example : verify (fun _ => none) [] [] .unit .unit (.var 0) = true := rfl""",
                   **machine, theorem="theorem checked", until="theorem instantiate")
    check_mutation(lean, build, "skip-signature-match",
                   "decide (infer atoms ks ctx body = some decl)",
                   "(decide (infer atoms ks ctx body = some decl) || (infer atoms ks ctx body).isSome)",
                   """example : verify (fun _ => none) [] [] .unit .bottom .unit = true := rfl""",
                   **machine, theorem="theorem checked", until="theorem instantiate")


def check_returned_stage(lean, build):
    selecting = dict(module="KioSurface/Selecting.lean", namespace="Kio.Surface.Ordinary.Selecting")
    check_mutation(lean, build, "discard-open-codomain",
                   "closed l && closed r", "closed l && (closed r || true)",
                   "example : closed (.all .star (.pair .arrow .unit (.goal 0))) = true := rfl",
                   **selecting, theorem="theorem independent", until="theorem distinguish")
    check_mutation(lean, build, "reuse-expected-result",
                   "!s.probing && !s.installed", "!s.probing && (s.installed || true)",
                   "example : first ⟨0, false, true, true, false, 0, [true], 1⟩ = true := rfl",
                   **selecting, theorem="theorem eligible", until="theorem unresolved")
    check_mutation(lean, build, "expose-monomorphic-result",
                   "(knownForall v).isSome", "((knownForall v).isSome || true)",
                   """example : offer ⟨0, false, false, true, false, 0, [true], 1⟩ .goal
    (some .unit) = true := rfl""",
                   **selecting, theorem="theorem unresolved", until="theorem rigid")
    check_mutation(lean, build, "constrain-universal-head",
                   "| .forallType => false", "| .forallType => true",
                   """example : offer ⟨0, false, false, true, false, 0, [true], 1⟩ .forallType
    (some .unit) = true := rfl""",
                   **selecting, theorem="theorem rigid", until="theorem retry")

    check_mutation(lean, build, "expose-final-type-too-soon",
                   "| none, _ => none", "| none, other => other",
                   "example : header none none (some .unit) none = some .unit := rfl",
                   module="KioSurface/Visibility.lean", namespace="Kio.Surface.Ordinary.Visibility",
                   theorem="theorem delay", until="theorem whole")
    check_mutation(lean, build, "overwrite-written-macro-type",
                   "localArg.or ((early outer expected).or independent)",
                   "(early outer expected).or (localArg.or independent)",
                   """example : header (some .unit) (some (.all .star (.bound 0))) none none =
    some .unit := rfl""",
                   module="KioSurface/Visibility.lean", namespace="Kio.Surface.Ordinary.Visibility",
                   theorem="theorem localFirst", until="def inspect")
    check_mutation(lean, build, "choose-phantom-returned-binder",
                   "let arg ← (← selectType eqs)",
                   "let chosen ← selectType eqs\n        let arg := chosen.getD .unit",
                   """example : finishReturned (fun _ => none) [] (.var 0) (.all .star .unit)
    (some .unit) = some (.tapp (.var 0) .unit, .unit) := rfl
""",
                   module="KioSurface/ReturnedStage.lean", namespace="Kio.Surface.Ordinary",
                   theorem="theorem finishReturned_preserves",
                   until="theorem Elaborates.finish_value_call")


if __name__ == "__main__":
    exe, workspace = sys.argv[1:]
    check_value_substitution(exe, Path(workspace))
    check_type_substitution(exe, Path(workspace))
    check_compatible_step(exe, Path(workspace))
    check_progress(exe, Path(workspace))
    check_boundaries(exe, Path(workspace))
    check_normalization(exe, Path(workspace))
    reuse = dict(module="KioSurface/MacroReuse.lean", namespace="Kio.Surface.Reuse")
    check_mutation(exe, Path(workspace), "lose-macro-slot-number",
                   "| .slot i t => .slot i t.toPresented", "| .slot _ t => .slot 0 t.toPresented",
                   """example (t : Reflected) : field (.slot 0 t) = field (.slot 1 t) := rfl
""", **reuse, theorem="private theorem split", until="theorem guarded")
    check_mutation(exe, Path(workspace), "lose-captured-macro-term",
                   "t n => some (.capture t.bindings n)", "t _ => some (.capture t.bindings 0)",
                   """example (t : Reflected) :
    guard (.capture t 1) = guard (.capture t 2) := rfl
""", **reuse, theorem="private theorem split", until="theorem guarded")
    check_mutation(exe, Path(workspace), "replay-consumes-earlier-sibling",
                   "s.take n ++ [.node tag (s.drop n)]", "[.node tag s]",
                   """example (c : Caller) :
    Run c [.finish 2 1] [.argument 7] [.node 2 [.argument 7]] :=
  .finish .done
""", **reuse, theorem="mutual\n  theorem prepare", until="theorem unique")
    check_mutation(exe, Path(workspace), "reuse-wrong-macro-import",
                   "x.imports = y.imports", "x.imports.length = y.imports.length",
                   """example : agrees ⟨0, [(0, 1)], [], []⟩ ⟨0, [(0, 2)], [], []⟩ :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩
""", **reuse, theorem="theorem reuse", until="theorem caller_replay")
    admission = dict(module="KioSurface/Admission.lean", namespace="Kio.Admission")
    check_mutation(exe, Path(workspace), "skip-input-claims",
                   "p.inputs.all (fun node => (p.claim node).isNone)", "true",
                   """example : checked ⟨[1], fun _ => false, fun _ => some 0, [1], fun _ => []⟩ = true := rfl
""", **admission, theorem="theorem protects_inputs", until="theorem separate")
    check_mutation(exe, Path(workspace), "skip-ancestor-claims",
                   "(p.ancestors root).all", "([ ] : List Nat).all",
                   """example : checked ⟨[1, 2], fun _ => false, fun n => some (n-1),
  [], fun n => if n = 2 then [1] else []⟩ = true := rfl
""", **admission, theorem="theorem claim_at", until="theorem protects_inputs")
    check_mutation(exe, Path(workspace), "restore-foreign-directory",
                   "if inspect owner now then [.prepare, .copy] else fresh owner now",
                   "[.prepare, .copy]",
                   """example : restore 0 .foreign .foreign .hit = [.prepare, .copy] := rfl
""", **admission, theorem="theorem first_write", until="theorem current_owner")
    check_mutation(exe, Path(workspace), "reuse-first-inspection",
                   "++ fresh owner retry", "++ fresh owner (if inspect owner now then now else retry)",
                   """example : restore 5 (.marked 5) (.marked 6) .copyFailed =
  [.prepare, .copy, .prepare, .emit] := rfl
""", **admission, theorem="theorem retry_check", until="end Kio.Admission")

    enrichment = dict(module="KioSurface/Enrichment.lean", namespace="Kio.Enrichment")
    check_mutation(exe, Path(workspace), "range-admits-child",
                   "row < owner ++ [0]", "row < owner ++ [98]",
                   """example : selected [97] [97, 47, 97] = true := rfl
""", **enrichment, theorem="theorem interval", until="abbrev Table")
    check_mutation(exe, Path(workspace), "drop-purity",
                   "(all.purity.lookup path, all.fields.filter",
                   "(none, all.fields.filter",
                   """example :
  (scope [97] (⟨[([97], 1)], [], []⟩ : Facts Nat Nat Nat)).1 = none := rfl
""", **enrichment, theorem="theorem complete", until="theorem reuse")
    check_mutation(exe, Path(workspace), "drop-qualified-members",
                   "all.members.filter fun r => selected path r.1.1",
                   "all.members.filter fun r => selected path r.1.1 && r.1.2.length == 1",
                   """example :
  (scope [97] (⟨[], [], [(([97], [[112], [65]]), 1)]⟩ : Facts Nat Nat Nat)).2.2 = [] := rfl
""", **enrichment, theorem="theorem complete", until="theorem reuse")

    bounded = dict(module="KioSurface/BackendBounded.lean", namespace="Kio.Backend.Bounded")
    check_mutation(exe, Path(workspace), "wrong-decimal-ordinal",
                   "let digits := Nat.toDigits 10 count", "let digits := Nat.toDigits 10 (count + 1)",
                   """example : candidate ['A'] 3 '_' 2 = some ['A', '_', '4'] := rfl
""", **bounded, theorem="theorem recover", until="theorem fits")
    check_mutation(exe, Path(workspace), "forget-separator-width",
                   "limit - (1 + digits.length)", "limit - digits.length",
                   """example : candidate ['A', 'B', 'C'] 3 '_' 2 = some ['A', 'B', '_', '3'] := rfl
""", **bounded, theorem="theorem recover", until="theorem fits")
    check_mutation(exe, Path(workspace), "repeat-missing-separator",
                   "List.replicate count sep", "List.replicate i sep",
                   """example : candidate ['A'] 3 '_' 0 = some ['A'] := rfl
""", **bounded, theorem="theorem recover", until="theorem fits")

    spelling = dict(module="KioSurface/BackendSpelling.lean", namespace="Kio.Backend.Spelling")
    check_mutation(exe, Path(workspace), "drop-word-boundary",
                   "(y - 32) :: ·", "y :: ·",
                   """example : render false [97, 95, 98] = some [97, 98] := rfl
""", **spelling, theorem="theorem undoRest", until="theorem undoBody")
    check_mutation(exe, Path(workspace), "drop-initial-underscore",
                   "| 95 :: xs => (body typeName xs).map (95 :: ·)",
                   "| 95 :: xs => body typeName xs",
                   """example : render false [95, 97] = some [97] := rfl
""", **spelling, theorem="theorem inverse", until="theorem injective")
    check_mutation(exe, Path(workspace), "drop-final-underscore",
                   "then some (95 :: xs)", "then some xs",
                   """example : render false [97, 95] = some [97] := rfl
""", **spelling, theorem="theorem undoRest", until="theorem undoBody")

    nominal = dict(module="KioSurface/BackendNominal.lean",
                   namespace="Kio.Backend.Typed.Nominal")
    check_mutation(exe, Path(workspace), "nominal-ignore-bridge",
                   "bridge && exported d.outer", "bridge || exported d.outer",
                   """example : select false ⟨.all, .all, .all⟩ = some .both := rfl
""", **nominal, theorem="theorem exactSurface", until="abbrev Inventory")
    check_mutation(exe, Path(workspace), "nominal-scoped-export",
                   "| .all => true", "| .all | .only _ => true",
                   """example : select true ⟨.all, .only [0], .hidden⟩ = some .make := rfl
""", **nominal, theorem="theorem exactSurface", until="abbrev Inventory")
    check_mutation(exe, Path(workspace), "nominal-expose-both",
                   "| true, false => some .make", "| true, false => some .both",
                   """example : select true ⟨.all, .all, .hidden⟩ = some .both := rfl
""", **nominal, theorem="theorem exactSurface", until="abbrev Inventory")
    check_mutation(exe, Path(workspace), "nominal-wrong-method",
                   "nativeOp (constructor s) 0", "nativeOp (constructor s) 1",
                   """example : provided (V := Nat) (some .make) =
      .pair (.host 1) .unit := rfl
""", **nominal, theorem="theorem supports", until="theorem client")

    domains = dict(module="KioSurface/BackendDomains.lean",
                   namespace="Kio.Backend.Typed.Packets")
    check_mutation(exe, Path(workspace), "drop-checked-tail",
                   "| 1, x :: xs => [x :: xs]", "| 1, x :: _ => [[x]]",
                   """example : groups 1 [1, 2] = [[1]] := rfl
""", **domains, theorem="theorem nativeArgs", until="inductive Stage")
    check_mutation(exe, Path(workspace), "flatten-native-arguments",
                   "| 1, x :: xs => [x :: xs]", "| 1, x :: xs => (x :: xs).map (fun a => [a])",
                   """example : groups 1 [1, 2] = [[1], [2]] := rfl
""", **domains, theorem="theorem nativeArgs", until="theorem partition")
    check_mutation(exe, Path(workspace), "require-erased-argument",
                   "| .erased => []\n  | .value n xs", "| .erased => [[]]\n  | .value n xs",
                   """example : domains (Stage.erased (V := Nat)) = [[]] := rfl
""", **domains, theorem="theorem covered", until="inductive Layout")

    packets = dict(module="KioSurface/BackendPackets.lean",
                   namespace="Kio.Backend.Typed.Packets")
    check_mutation(exe, Path(workspace), "packet-delay-left",
                   "(flatten b y).map (x :: ·)", "(flatten b y).map (fun xs => xs ++ [x])",
                   """example : flatten (.pair .unit (.param 0)) (.pair .unit (.opaque 7)) =
      some [.opaque 7, .unit] := rfl
""", **packets, theorem="theorem represented", until="def adapt")
    check_mutation(exe, Path(workspace), "packet-reverse-parameters",
                   "(adapt (n+1) rest).map (x :: ·)", "(adapt (n+1) rest).map (fun xs => xs ++ [x])",
                   """example : adapt 2 [.opaque 1, .opaque 2] = some [.opaque 2, .opaque 1] := rfl
""", **packets, theorem="theorem repack", until="theorem noSlots")
    check_mutation(exe, Path(workspace), "packet-discard-trailing",
                   "1, inputs => some [packet inputs]",
                   "1, inputs => some [packet (inputs.take 1)]",
                   """example : adapt 1 [.opaque 0, .opaque 1] = some [.opaque 0] := rfl
""", **packets, theorem="theorem repack", until="theorem noSlots")
    check_mutation(exe, Path(workspace), "packet-lost-first-binder",
                   "(binders (n + 1) xs).map (x :: ·)",
                   "(binders (n + 1) xs).map (fun ys => ys ++ [x])",
                   """example : binders 2 (.pair (.opaque 1) (.opaque 2)) =
      some [.opaque 2, .opaque 1] := rfl
""", **packets, theorem="theorem recover", until="theorem staging")

    instances = dict(module="KioSurface/BackendInstances.lean",
                     namespace="Kio.Backend.Instances")
    check_mutation(exe, Path(workspace), "reuse-old-instance-index",
                   "(heap ++ [h], heap.length)", "(heap ++ [h], 0)",
                   """example : (allocate [⟨0, 5⟩] ⟨0, 6⟩).2 = 0 := rfl
""", **instances, theorem="theorem allocation", until="structure Code")
    check_mutation(exe, Path(workspace), "reverse-relay-nesting",
                   "load code heap f (bs ++ [code.layer h])",
                   "load code heap f (code.layer h :: bs)",
                   """private def emit (n : Nat) : Action Unit Nat Unit :=
  fun _ s => ⟨[n], s, .ok ()⟩
private def demo : Code Nat Unit Nat Unit :=
  ⟨fun h => emit h.host, fun h => ⟨emit h.host, emit h.host⟩⟩
example : (load demo [⟨0, 1⟩, ⟨0, 2⟩] (.relay 1 (.capture 0))
    [demo.layer ⟨0, 3⟩]).map (fun act => (act () ()).trace) =
      some [2, 3, 1, 3, 2] := rfl
""", **instances, theorem="theorem execute", until="theorem delivery")
    shared = dict(module="KioSurface/EditorShared.lean",
                  namespace="Kio.Editor.Completion.Shared")
    check_mutation(exe, Path(workspace), "ignore-partial-before-complete",
                   "xs.all (matchesType t)", "(xs.filter complete).all (matchesType t)",
                   """example : solve [join 0 hole (atom 1), atom 1] = true := rfl
""", **shared, theorem="theorem solve_iff", until="theorem order")
    check_mutation(exe, Path(workspace), "merge-different-scheme-variables",
                   "if i = j then [actual] else []", "if i = j then [actual] else [actual]",
                   """example : collect 1 (.bind 2) (atom 0) = [atom 0] := rfl
""", **shared, theorem="theorem project", until="def Eligible")
    check_mutation(exe, Path(workspace), "lose-second-scheme-constraint",
                   "collect i a x ++ collect i b y", "collect i a x ++ (collect i b y).drop 1",
                   """example : collect 0 (.node 1 (.bind 0) (.bind 0))
    (join 1 (atom 1) (atom 2)) = [atom 1] := rfl
""", **shared, theorem="theorem project", until="def Eligible")
    equiv = dict(module="KioSurface/Equiv.lean", namespace="Kio.Equiv")
    check_mutation(exe, Path(workspace), "equiv-drop-later-member",
                   "ok true => .ok ({g with rest := g.rest ++ [a]} :: gs)", "ok true => .ok (g :: gs)",
                   """example : place (E := Unit) (same (fun x : Nat => x)) ⟨1, 7⟩
    [⟨⟨0, 7⟩, []⟩] = .ok [⟨⟨0, 7⟩, []⟩] := rfl
""", **equiv, theorem="theorem insert", until="def ordered")
    check_mutation(exe, Path(workspace), "equiv-lose-comparison-fault",
                   "| .error e => .error e\n    | .ok next",
                   "| .error _ => .ok gs\n    | .ok next",
                   """example : group (fun _ _ : Nat => Except.error 2)
    [⟨1, 3⟩] [⟨⟨0, 1⟩, []⟩] = .ok [⟨⟨0, 1⟩, []⟩] := rfl
""", **equiv, theorem="theorem first_error", until="variable [DecidableEq K]")
    check_mutation(exe, Path(workspace), "equiv-skip-nonfinal-argument",
                   "some (x, .args (y :: ys))", "some (y, .args (x :: ys))",
                   """example : step (.args [.atom 0, .atom 1]) =
    some (.atom 1, .args [.atom 0]) := rfl
""", **equiv, theorem="theorem read", until="inductive Walk")

    refs = dict(module="KioSurface/BackendReferences.lean", namespace="Kio.Backend.References")
    check_mutation(exe, Path(workspace), "reference-binder-captures-global",
                   "key ∉ env.map Prod.fst → Emit", "True → Emit",
                   """example : Emit [(0, 17)] [] (.lam (.global 17)) (.lam 0 (.ref 0)) ∧
    link [(0, 17)] [] (.lam 0 (.ref 0)) = some (.lam (.bound 0)) :=
    ⟨.lam (by simp) trivial (.global (by simp)), rfl⟩
""", **refs, theorem="theorem resolves", until="def Scoped")
    check_mutation(exe, Path(workspace), "reference-stops-one-level-early",
                   "=> .bound (i + 1)", "=> .bound i",
                   """example : lookup [] 19 [23, 19] = some (.bound 0) := rfl
""", **refs, theorem="theorem inner", until="theorem resolves")
    check_mutation(exe, Path(workspace), "reference-wrong-owner",
                   "(key, owner) ∈ env → Emit", "(key, owner + 1) ∈ env → Emit",
                   """example : Emit [(0, 17)] [] (.global 16) (.ref 0) ∧
    link [(0, 17)] [] (.ref 0) = some (.global 17) :=
    ⟨.global (by decide), rfl⟩
""", **refs, theorem="theorem resolves", until="def Scoped")

    residual = dict(module="KioSurface/Residual.lean", namespace="Kio.Equiv.Residual")
    check_mutation(exe, Path(workspace), "residual-reuse-left-payload",
                   "put b y (some fresh)) (fresh + 1) l r",
                   "put b (min x y) (some fresh)) (fresh + 1) l r",
                   """example : compare (fun _ => none) (fun _ => none) 0
    (.bind 0 0 (.var 0)) (.bind 0 1 (.var 1)) = (false, 1) := rfl
""", **residual, theorem="theorem alpha (", until="def empty")
    check_mutation(exe, Path(workspace), "residual-overwrite-shadow",
                   "if y = x then prior else env y",
                   "if y = x then prior.or (env y) else env y",
                   """example : put (put (fun _ => none) 1 (some 2)) 1 none 1 = some 2 := rfl
""", **residual, theorem="theorem restored", until="inductive Name")
    check_mutation(exe, Path(workspace), "residual-reuse-level",
                   "(put b y (some fresh)) (fresh + 1) l r",
                   "(put b y (some fresh)) fresh l r",
                   """example : compare (fun _ => none) (fun _ => none) 0
    (.bind 0 0 (.bind 0 1 (.var 0))) (.bind 0 0 (.bind 0 1 (.var 1))) = (true, 0) := rfl
""", **residual, theorem="theorem alpha (", until="def empty")

    prefix = dict(module="KioSurface/BackendPrefix.lean", namespace="Kio.Backend.Prefix")
    check_mutation(exe, Path(workspace), "observe-final-payload",
                   "| 0, i, x => (i, x, [])", "| 0, i, x => (i, x, [x])",
                   """example (c : Encoding V) (v : V) :
    inspect c 0 3 v = (3, v, [v]) := rfl
""", **prefix, theorem="theorem reads", until="theorem selected")
    check_mutation(exe, Path(workspace), "skip-later-factory",
                   "(g.start x) g.ready (compiled", "(.ready last) g.ready (compiled",
                   """private inductive Packet where
  | atom | l (x : Packet) | r (x : Packet)
private def codec : Encoding Packet :=
  ⟨.l, .r, fun v => match v with
    | .l x => .inl x
    | .r x => .inr x
    | .atom => .inl .atom, fun _ => rfl, fun _ => rfl⟩
private def finish : Arm Unit Nat Packet Unit := fun _ => ret ()
private def stage : Group Unit Nat Packet Unit :=
  ⟨fun _ => .compute (fun s => ⟨[7], s, .ok finish⟩), []⟩
example : (compiled codec (ret ()) finish [stage] (.l .atom) ()).trace = [] ∧
    (calls codec finish [stage] (.l .atom) ()).trace = [7] := ⟨rfl, rfl⟩
""", **prefix, theorem="theorem factories", until="theorem complete")

    fusion = dict(module="KioSurface/MatchFusion.lean", namespace="Kio.Backend.Fusion")
    check_mutation(exe, Path(workspace), "miss-inner-binder",
                   "(outer j).body.free (inner i).param",
                   "(outer j).body.free ((inner i).param + 1)",
                   """private def inside : Arms Unit Nat Nat (fun _ : Unit => Nat)
    (Sigma (fun _ : Unit => Nat)) :=
  fun _ => ⟨0, id, leaf [] fun _ => ret ⟨(), 0⟩⟩
private def outside : Arms Unit Nat Nat (fun _ : Unit => Nat) Nat :=
  fun _ => ⟨1, id, leaf [0] fun xs => ret xs.head!⟩
example : safe inside outside ∧
    (choose (distribute inside outside) (fun _ => 7) ⟨(), 8⟩ ()).answer = .ok 8 ∧
    (choose outside (fun _ => 7) ⟨(), 0⟩ ()).answer = .ok 7 :=
  ⟨by intro i j; simp [inside, outside, leaf], rfl, rfl⟩
""", **fusion, theorem="theorem no_capture", until="theorem preserves")
    optimizer = dict(module="KioSurface/Optimization.lean", namespace="Kio.Backend.Optimization")
    check_mutation(exe, Path(workspace), "forget-trailing-effect",
                   "chosen.pure || after.all Operand.pure", "chosen.pure || after.length == 1",
                   """private def tick (i : Nat) : Operand Unit Nat Nat :=
  ⟨fun s => ⟨[i], s, .ok i⟩, false, by simp⟩
example : canPick (tick 1) [tick 2] = true ∧
    (skip [tick 2] (tick 1).run ()).trace = [2, 1] ∧
    (project [] (tick 1) [tick 2] ()).trace = [1, 2] := ⟨rfl, rfl, rfl⟩
""", **optimizer, theorem="theorem pick", until="theorem width")
    check_mutation(exe, Path(workspace), "lose-leading-effect",
                   "items.filter fun x => !x.pure", "items.filter fun x => x.pure",
                   """example :
    let tick : Operand Unit Nat Nat := ⟨fun s => ⟨[1], s, .ok 1⟩, false, by simp⟩
    (skip [tick] (ret 3) ()).trace = [] := rfl
""", **optimizer, theorem="theorem drop", until="theorem quiet")
    raw = dict(module="KioSurface/BackendErasure.lean",
               namespace="Kio.Backend.Typed.Erasure")
    check_mutation(exe, Path(workspace), "return-right-through-erasure",
                   ".left p => .fst (lower p)", ".left p => .snd (lower p)",
                   """example : lower (.left (.env :
    Expr (.pair (.param 0) (.param 1)) _)) = .snd .env := rfl
""", **raw, theorem="theorem correct", until="abbrev Subst")
    check_mutation(exe, Path(workspace), "ignore-published-result",
                   "decide (signature = .arrow g a)", "decide (signature = signature)",
                   """example : verify (.left (.env :
    Expr (.pair (.param 0) (.param 1)) _))
    (.arrow (.pair (.param 0) (.param 1)) (.param 1)) (.fst .env) = true := by decide
""", **raw, theorem="theorem published", until="def first ")
    check_mutation(exe, Path(workspace), "reuse-argument-type",
                   ".arrow x y => .arrow (subst s x) (subst s y)",
                   ".arrow x _ => .arrow (subst s x) (subst s x)",
                   """example : subst Shape.param (.arrow (.param 0) (.param 1)) =
    .arrow (.param 0) (.param 0) := rfl
""", **raw, theorem="theorem layout", until="private theorem pair_cast")
    check_mutation(exe, Path(workspace), "exchange-result-fields",
                   "return (← read c a x, ← read c b y)", "return (← read c a y, ← read c b x)",
                   """example :
    let c : Codec (fun _ => Nat) Nat :=
      ⟨fun _ => .opaque, fun _ v => match v with | .opaque i => some i | _ => none, fun _ _ => rfl⟩
    read c (.pair (.param 0) (.param 1)) (.pair (.opaque 7) (.opaque 8)) = some ((8 : Nat), (7 : Nat)) := rfl
""", **raw, theorem="theorem decode", until="theorem result")
    expansion = dict(module="KioSurface/AliasExpansion.lean", namespace="Kio.AliasExpansion",
                     theorem="theorem sound", until="theorem eventually")
    check_mutation(exe, Path(workspace), "alias-use-caller",
                   "next (.close d.body (xs.take d.params.length))", "next (.close d.body env)",
                   """example :
    observe [⟨[.base], .base, .formal 0⟩] 5
      (.close (.alias 0) [.close .neutral []]) [.close .rigid []] = some .neutral := rfl
""", **expansion)
    check_mutation(exe, Path(workspace), "alias-lose-suffix",
                   "next (.close d.body (xs.take d.params.length)) (xs.drop d.params.length)",
                   "next (.close d.body (xs.take d.params.length)) []",
                   """example :
    observe [⟨[], .arrow .base .base, .rigid⟩] 4
      (.close (.alias 0) []) [.close .rigid []] = some (.branch []) := rfl
""", **expansion)
    check_mutation(exe, Path(workspace), "alias-reverse-application",
                   "next (.close f env) (.close x env :: xs)",
                   "next (.close f env) (xs ++ [.close x env])",
                   """example :
    observe [] 5 (.close (.app .rigid .neutral) []) [.close .rigid []] =
      some (.branch [.branch [], .neutral]) := rfl
""", **expansion)
    check_mutation(exe, Path(workspace), "alias-partial-at-saturation",
                   "if xs.length < d.params.length then", "if xs.length ≤ d.params.length then",
                   """example :
    observe [⟨[], .base, .neutral⟩] 4 (.close (.alias 0) []) [] = some (.branch []) := rfl
""", **expansion)

    extraction = dict(module="KioSurface/Extraction.lean", namespace="Kio.Fold.Extraction",
                      theorem="theorem order", until="theorem emptyStart")
    check_mutation(exe, Path(workspace), "pending-product-tail",
                   "known .product r", "known .sum r",
                   """example : collect .product (.product 0 1 (.product 2 3 .unknown)) [] =
      some ⟨[1, 3, 0], none⟩ := rfl
""", **extraction)
    check_mutation(exe, Path(workspace), "reverse-fold-arguments",
                   "acc ++ args, none", "acc ++ args.reverse, none",
                   """example : collect .arguments (.path 0 [1, 2]) [] =
      some ⟨[2, 1], none⟩ := rfl
""", **extraction)
    check_mutation(exe, Path(workspace), "replace-binder",
                   "walk .binders r (acc ++ [x])", "walk .binders r (acc ++ [x+1])",
                   """example : collect .binders (.binder 0 1 (.atom 2)) [] =
      some ⟨[2], some 2⟩ := rfl
""", **extraction)
    check_mutation(exe, Path(workspace), "drop-fold-remainder",
                   "v, acc => ⟨acc, some (identity v)", "_, acc => ⟨acc, none",
                   """example : collect .binders (.atom 0) [] =
      some ⟨[], none⟩ := rfl
""", **extraction)

    fold = dict(module="KioSurface/Fold.lean", namespace="Kio.Fold")
    check_mutation(exe, Path(workspace), "count-zero-extra-step",
                   "| .values [] | .count 0 => none",
                   "| .values [] => none\n  | .count 0 => some (none, .count 0)",
                   """example : (next (.count 0 : Items Nat)).isSome = true := rfl
""", **fold, theorem="theorem cursor", until="structure Reply")
    check_mutation(exe, Path(workspace), "fold-overwrite-first",
                   "(seen.or reply.first)", "(reply.first.or seen)",
                   """example :
    (resume (fun (s : Nat) (_ : Option Nat) => some ⟨s, some .recursive⟩)
      (some .initial) 2 (.count 1)).map Reply.first = some (some .recursive) := by decide +kernel
""", **fold, theorem="theorem agrees", until="theorem order")
    check_mutation(exe, Path(workspace), "fold-omit-current",
                   "calls := (acc, arg) :: later.calls", "calls := later.calls",
                   """example :
    (resume (fun (s : Nat) (_ : Option Nat) => ret s)
      none 2 (.count 1)).map (fun r => r.calls.length) = some 0 := by decide +kernel
""", **fold, theorem="theorem order", until="theorem total")

    header = dict(module="KioPrime/Header.lean", namespace="Kio.Prime.Header")
    check_mutation(exe, Path(workspace), "header-not-a-prefix",
                   "| .only p => p.isPrefixOf consumer",
                   "| .only p => consumer.isPrefixOf p",
                   """example : visible [0, 1] (.only [0]) = false := rfl
""", **header, theorem="theorem intersects", until="theorem exposure")
    check_mutation(exe, Path(workspace), "header-admit-duplicate",
                   "| _ => false)) && admit more", "| _ => decide (origin = other))) && admit more",
                   """example : admit [(2, .item [0] 4), (2, .item [0] 4)] = true := by decide
""", **header, theorem="theorem admission", until="def find")
    check_mutation(exe, Path(workspace), "header-skip-last-entry",
                   "if n = m then some o else find n rest", "if n = m then some o else if rest.length > 1 then find n rest else none",
                   """example : find 1 [(2, .localItem 0), (1, .qualifier [2])] = none := rfl
""", **header, theorem="theorem member", until="theorem keep")
    check_mutation(exe, Path(workspace), "header-fetch-private",
                   "visible consumer d.access", "visible consumer d.access || decide (d.access = .hidden)",
                   """example : fetch (fun _ _ => some ⟨.hidden, 3, 2, true⟩) [0] [1] 0 =
    some ⟨.hidden, 3, 2, true⟩ := rfl
""", **header, theorem="theorem imported", until="theorem exported")
    check_mutation(exe, Path(workspace), "header-drop-provider",
                   "List Nat := p ++ [n]", "List Nat := p.take 0 ++ [n]",
                   """example : hostKey [0] 7 = hostKey [1] 7 := rfl
""", **header, theorem="theorem sameHost", until="def residual")
    check_mutation(exe, Path(workspace), "header-use-caller",
                   "some (hostKey p n)", "some (hostKey (p.take 0 ++ c) n)",
                   """example :
    residual (fun _ _ => some ⟨.all, 3, 2, true⟩) [(1, .item [0] 4)]
      (fun _ => none) [7] (.bare 1) = some [7, 4] := rfl
""", **header, theorem="theorem aliases", until="theorem shadow")

    component = dict(module="KioPrime/Component.lean",
                     namespace="Kio.Prime.Normalization.Component",
                     theorem="theorem ordered", until="def marked")
    check_mutation(exe, Path(workspace), "covariant-arrow-input",
                   ".node .arrow (shape slots a) (shape slots b)",
                   ".node .components (shape slots a) (shape slots b)",
                   """example :
    let s : SlotsOf (fun _ : Unit => 0) := fun _ _ => .unknown
    shape (P := Unit) s (.arrow (.param ()) (.bound 0)) =
      .node .components (.member (.inr ())) (.fixed 0) := rfl
""", **component)
    check_mutation(exe, Path(workspace), "covariant-abstract-argument",
                   ".node (.argument .unknown)", ".node (.argument (.imported .pos))",
                   """example :
    let s : SlotsOf (fun _ : Unit => 0) := fun _ _ => .unknown
    shape (P := Unit) s (.apply (.bound 0) (.param ())) =
      .node (.argument (.imported .pos))
        (.node .abstractHead (.fixed 0) (.fixed 0)) (.member (.inr ())) := rfl
""", **component)
    entries = dict(module="KioPrime/Declarations.lean",
                   namespace="Kio.Prime.Normalization.Declarations")
    check_mutation(exe, Path(workspace), "forget-signature",
                   "decide (infer k [] ctx d.body = some d.signature)",
                   "(infer k [] ctx d.body).isSome",
                   """example : accepts (fun _ => none) [] [⟨.bottom, .unit⟩] = true := rfl
""", **entries, theorem="theorem linked", until="theorem imports")
    check_mutation(exe, Path(workspace), "lose-older-binding",
                   "cons ((erase d.body).sub prev) prev", "cons ((erase d.body).sub prev) var",
                   """example : link var [⟨.unit, .unit⟩, ⟨.unit, .unit⟩] 1 = var 0 := rfl
""", **entries, theorem="theorem stable", until="def slot")
    check_mutation(exe, Path(workspace), "introduce-host-in-projector",
                   "(.binder (.both (.localVar 0) (rename Nat.succ payload)))",
                   "(.binder (.both (.decl 77) (rename Nat.succ payload)))",
                   "example : Contracts .inert (.binder (.both (.decl 77) .inert)) := .projectExists",
                   module="KioPrime/ExecutableReferences.lean", namespace="Kio.Prime.Execution.RefTree",
                   theorem="theorem Contracts.derives", until="inductive Move")
    check_mutation(exe, Path(workspace), "reverse-argument-tree",
                   "collect out (a :: b :: rest)", "collect out (b :: a :: rest)",
                   "example : collect [] [.concat (.leaf [1]) (.leaf [2])] = [2, 1] := by simp [collect]",
                   module="KioSurface/AliasArguments.lean", namespace="Kio.AliasArguments",
                   theorem="theorem collect_exact", until="def finish")
    check_mutation(exe, Path(workspace), "lose-right-sibling",
                   "split a n out (b :: siblings)", "split a n out siblings",
                   """example : items (split (.concat (.leaf [1, 2]) (.leaf [3])) 1 [] []).2 =
    [2] := by simp [split, count, finish, items]""",
                   module="KioSurface/AliasArguments.lean", namespace="Kio.AliasArguments",
                   theorem="theorem split_exact", until="def formal")
    check_mutation(exe, Path(workspace), "measure-recursive-edge-as-entry",
                   "match m.recursive fuel with", "match m.initial fuel with",
                   "example : (edge (F := Unit) ⟨fun _ => some 0, fun _ => none⟩ "
                   "1 1 ()).toOption.isSome = true := rfl",
                   module="KioSurface/StructuralRecursion.lean", namespace="Kio.StructuralRecursion",
                   theorem="theorem edgeAccepts", until="variable (m : Measures F)")
    check_mutation(exe, Path(workspace), "discard-first-operation-fault",
                   "a.first.or b.first", "b.first.or a.first",
                   "example : bind (signal (fun _ => ()) .recursive) "
                   "(fun _ => signal (fun _ => ()) .currentBound) = "
                   "signal (fun _ => ()) .currentBound := rfl",
                   module="KioSurface/StructuralRecursion.lean", namespace="Kio.StructuralRecursion",
                   theorem="theorem firstFault", until="def Computes")
    variance = {"module": "KioPrime/Variance.lean", "namespace": "Kio.Prime.Positivity"}
    check_mutation(exe, Path(workspace), "lose-double-reversal",
                   "| .neg, .neg => .pos\n  | _, _ => .inv",
                   "| .neg, .neg => .neg\n  | _, _ => .inv",
                   "example : compose .neg .neg = .neg := rfl",
                   **variance, theorem="theorem compose_iff", until="theorem join_iff")
    check_mutation(exe, Path(workspace), "assume-unknown-covariant",
                   "| .unknown => .inv", "| .unknown => .pos",
                   "example : check (positions []) .pos "
                   "(.node (.argument .unknown) (.fixed 0) (.member 0)) = true := rfl",
                   module="KioPrime/PositivityRules.lean", namespace="Kio.Prime.Positivity",
                   theorem="theorem unknown_slot", until="private theorem positions_mono")
    check_result_head(exe, Path(workspace))
    check_editor(exe, Path(workspace))
    check_repl(exe, Path(workspace))
    check_backend(exe, Path(workspace))
    check_returned_stage(exe, Path(workspace))
    check_machine(exe, Path(workspace))
    check_operations(exe, Path(workspace))
    check_mutation(exe, Path(workspace), "captured-index",
                   "substAt (slot+1) (liftAt 0 arg) body",
                   "substAt (slot+1) arg body",
                   "example : substAt 0 (.bound 0) (.all .star (.bound 1)) ="
                   " .all .star (.bound 0) := rfl")
    check_mutation(exe, Path(workspace), "reversed-children",
                   ".binary op (substAt slot arg l) (substAt slot arg r)",
                   ".binary op (substAt slot arg r) (substAt slot arg l)",
                   "example : substAt 0 .unit (.binary .product (.atom 1) (.atom 2)) ="
                   " .binary .product (.atom 2) (.atom 1) := rfl")
    check_mutation(exe, Path(workspace), "skip-nested-scheme",
                   "| .binary _ l r => admissibleSchemes l && admissibleSchemes r",
                   "| .binary _ l _ => admissibleSchemes l",
                   "example : admissibleSchemes (.binary .product .unit "
                   "(.all (.constructor .star) .unit)) = true := rfl",
                   module="KioPrime/Kinding.lean", theorem="theorem admissibleSchemes_iff",
                   until="end Kio.Prime")
    check_mutation(exe, Path(workspace), "ignore-application-argument-kind",
                   "if (← kindOf atoms kinds arg) = k then some (substAt 0 arg body) else none",
                   "if (← kindOf atoms kinds arg) = k then some (substAt 0 arg body) "
                   "else some (substAt 0 arg body)",
                   """example :
    let k := Kind.constructor .star
    let residual := Ty.all k (.binary .arrow (.binary .apply (.bound 0) .unit) .unit)
    infer (fun _ => none) [.star] [.all k residual] (.tapp (.var 0) (.bound 0)) = some residual := rfl
""",
                   module="KioPrime/Typing.lean", theorem="theorem infer_sound",
                   until="theorem infer_iff")

    check_mutation(exe, Path(workspace), "inactive-arm-result",
                   "(product (arrow a c) (arrow b c))) c",
                   "(product (arrow a c) (arrow b a))) c",
                   """example :
    let ctx := [eliminationScheme, sum .unit .bottom,
      arrow .unit .bottom, arrow .bottom .unit]
    infer (fun _ => none) [] ctx
      (eliminate (.var 0) .unit .bottom .bottom (.var 1) (.var 2) (.var 3)) = some .bottom := rfl
""",
                   module="KioPrime/Sums.lean", namespace="Kio.Prime.Sums",
                   theorem="theorem elimination_iff", until="theorem dispatch_preserves")

    surface = {"module": "KioSurface/Macros.lean", "namespace": "Kio.Surface"}
    check_mutation(exe, Path(workspace), "invent-callback-result",
                   "(complete atoms ks (.unit :: ctx) none body).map Prod.snd",
                   "((complete atoms ks (.unit :: ctx) none body).map Prod.snd).orElse "
                   "fun _ => some .unit",
                   "example : (Body.lambda (.explicit (.var 0))).independentResult "
                   "(fun _ => none) [] [] = some .unit := rfl",
                   theorem="theorem Body.independentResult_iff", until="inductive Failure",
                   **surface)
    check_mutation(exe, Path(workspace), "eager-fill",
                   "let x ← execute header next",
                   "let x ← execute (match c with | .target => header | .fixed t => some t) next",
                   "example : (execute none (.relate (.fixed .unit) "
                   "(.inspect (.give .unit) (.give .unit)))).isSome = true := rfl",
                   theorem="theorem execute_characterization", until="theorem read_after_relations",
                   **surface)
    check_mutation(exe, Path(workspace), "dropped-fill",
                   "let some expect := adopt (anchors header x.fills)",
                   "let some expect := adopt header.toList",
                   "example : (match prepareMacro none (.relate (.fixed .bottom) (.give .unit)) with "
                   "| .ok (_, none) => true | _ => false) = true := rfl",
                   theorem="theorem prepareMacro_iff", until="def elaborate",
                   **surface)

    equations = {"module": "KioSurface/Equations.lean", "namespace": "Kio.Surface.Equations"}
    check_mutation(exe, Path(workspace), "ignore-link",
                   "if previous i = previous a then previous b else previous i",
                   "if previous i = previous a then previous i else previous b",
                   "example : representative [(0,1)] 0 ≠ representative [(0,1)] 1 := by decide",
                   theorem="theorem representative_links", until="theorem representative_factors",
                   **equations)
    check_mutation(exe, Path(workspace), "invent-child-view",
                   "(header i).map knownView",
                   "some (knownView ((header i).getD .unit))",
                   "example : (view (fun _ => none) (.slot 0)).isSome = true := rfl",
                   theorem="theorem view_agrees", until="def consistent", **equations)

    ordinary = {"module": "KioSurface/Ordinary.lean", "namespace": "Kio.Surface.Ordinary",
                "theorem": "theorem elab_sound", "until": "theorem elab_complete"}
    check_mutation(exe, Path(workspace), "guess-universal-argument",
                   "supplied == some t && admissibleSchemes t",
                   "(supplied.isNone || supplied == some t) && admissibleSchemes t",
                   "example : supportedArgument none (.all .star (.binary .arrow "
                   "(.bound 0) (.bound 0))) = true := rfl",
                   module=ordinary["module"], namespace=ordinary["namespace"],
                   theorem="theorem supportedArgument_iff", until="def Frame.wholeArgument")
    check_mutation(exe, Path(workspace), "let-inherits-tail",
                   "let (rhs,t) ← elaborate atoms ks ctx written init",
                   "let (rhs,t) ← elaborate atoms ks ctx (written.orElse (fun _ => expected)) init",
                   "example : (elaborate (fun _ => none) [] [] (some (.binary .arrow .unit .unit)) "
                   "(.letE none (.body (.lambda (.explicit (.var 0)))) "
                   "(.body (.explicit (.var 0))))).isOk = true := rfl", **ordinary)
    check_mutation(exe, Path(workspace), "missing-specialization",
                   ".ok (.app (.tapp f t) q, result)", ".ok (.app f q, result)",
                   "example : (match elaborate (fun _ => none) [] "
                   "[.all .star (.binary .arrow (.bound 0) (.bound 0))] none "
                   "(.call (.var 0) none (.body (.explicit .unit))) with "
                   "| .ok (.app (.var 0) .unit, .unit) => true | _ => false) = true := rfl",
                   **ordinary)
    check_mutation(exe, Path(workspace), "ignore-callback-equations",
                   "elaborate atoms ks (.unit :: ctx) goal body",
                   "elaborate atoms ks (.unit :: ctx) (goal.bind (fun _ => header)) body",
                   "example : (match elaborate (fun _ => none) [] [] none "
                   "(.callback (.marked callbackScheme "
                   "(.relate (.fixed (.binary .arrow .unit .unit)) (.give .invoke))) none "
                   "(.body (.lambda (.explicit (.var 0))))) with | .error .typing => true "
                   "| _ => false) = true := rfl", **ordinary)

    check_mutation(exe, Path(workspace), "capture-type-lambda-argument",
                   "elaborate atoms (k :: ks) (ctx.map (liftAt 0)) target body",
                   "elaborate atoms (k :: ks) ctx target body",
                   "example : (match elaborate (fun _ => none) [.star] [.bound 0] none "
                   "(.typeLambda .star none (.body (.explicit (.var 0)))) with "
                   "| .ok (_, .all .star (.bound 0)) => true | _ => false) = true := rfl",
                   **ordinary)

    check_mutation(exe, Path(workspace), "reverse-source-hole-priority",
                   "map (fun b => (h, b))) written", "map (fun b => (h, b))) written.reverse",
                   "example : diagnose [10, 20] (.binary (.binder 40 (.slot 20)) "
                   "(.binder 30 (.slot 10))) = some (20, 40) := rfl",
                   module="KioSurface/Annotation.lean", namespace="Kio.Surface.Annotation",
                   theorem="theorem diagnose_iff", until="theorem admitted_iff")

    implementation = {"module": "KioSurface/Implementation.lean",
                      "namespace": "Kio.Surface.Implementation"}
    check_mutation(exe, Path(workspace), "manufacture-first-header",
                   "let a ← execute header first", "let a ← execute (some (header.getD .unit)) first",
                   "example : sequenceSharedActions none strictReader (resultSupplier .unit) = "
                   "some (some .unit) := rfl",
                   module="KioSurface/Macros.lean", namespace="Kio.Surface",
                   theorem="private theorem strict_first_without_evidence",
                   until="private theorem returned_evidence_before_read")
    check_mutation(exe, Path(workspace), "ignore-discarded-observation",
                   "chain (analyze env rhs) fun v => analyze (v :: env) body",
                   "(analyze env rhs).bind fun entry => analyze (entry.1 :: env) body",
                   "example : analyze [.primitive .typeView, .proof, .type (.candidate .target)] "
                   "(.letE (.app (.var 0) (.pair (.var 1) (.var 2))) .unit) = "
                   "some (.unit, false) := rfl",
                   **implementation, theorem="theorem evaluates_iff", until="theorem discarded_observation")
    check_mutation(exe, Path(workspace), "return-parent-from-fill",
                   "yieldVal (.context (base ++ [c]))", "yieldVal (.context (base ++ List.replicate 0 c))",
                   "example : applyPrimitive (.primitive .fillResult) "
                   "(.pair .proof (.pair (.context []) (.type (.candidate .target)))) = "
                   "some (.context [], false) := rfl",
                   **implementation, theorem="theorem select_context", until="end Kio.Surface.Implementation")

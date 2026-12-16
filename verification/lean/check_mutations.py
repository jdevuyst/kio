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
""", **loop, theorem="theorem fused_call", until="end Kio.Backend")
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


def check_returned_stage(lean, build):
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
    check_mutation(exe, Path(workspace), "introduce-host-in-projector",
                   "(.binder (.both (.localVar 0) (rename Nat.succ payload)))",
                   "(.binder (.both (.decl 77) (rename Nat.succ payload)))",
                   "example : Contracts .inert (.binder (.both (.decl 77) .inert)) := .projectExists",
                   module="KioPrime/ExecutableReferences.lean", namespace="Kio.Prime.Execution.RefTree",
                   theorem="theorem Contracts.derives", until="inductive Move")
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

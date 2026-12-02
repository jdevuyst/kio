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


if __name__ == "__main__":
    exe, workspace = sys.argv[1:]
    check_value_substitution(exe, Path(workspace))
    check_type_substitution(exe, Path(workspace))
    check_compatible_step(exe, Path(workspace))
    check_progress(exe, Path(workspace))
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

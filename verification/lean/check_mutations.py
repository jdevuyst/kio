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


def check_unfolding(lean, build):
    unfolding = dict(module="KioPrime/Unfolding.lean",
                     namespace="Kio.Prime.Normalization.Unfolding")
    check_mutation(lean, build, "silent-definition-step",
                   "def mark (e : Expr) := Normalization.force (delay e)", "def mark (e : Expr) := e",
                   "example : mark (var 0) = var 0 := rfl", **unfolding,
                   theorem="theorem unmark", until="variable {c")
    check_mutation(lean, build, "capture-prior-definition",
                   "(cons value δ i).map (rename Nat.succ)", "cons value δ i",
                   "example : extendTable none (fun _ => some (var 0)) 1 = some (var 0) := rfl",
                   **unfolding, theorem="theorem enter", until="theorem declare")
    check_mutation(lean, build, "unfold-wrong-slot",
                   "lookup : δ i = some e", "lookup : δ (i + 1) = some e",
                   """example : Reduce (cons none (fun _ => some Primitive.unit)) (var 0) Primitive.unit :=
  .lookup rfl
""", **unfolding, theorem="theorem simulate", until="def definitions")
    check_mutation(lean, build, "drop-previous-definition",
                   "extendTable (some (erase d.body)) prev",
                   "extendTable (some (erase d.body)) (fun i => prev (i+1))",
                   """example : definitions (cons (some Primitive.unit) (fun _ => none)) [⟨.unit, .unit⟩] 1 = none := rfl
""", **unfolding, theorem="theorem expansion_ok", until="theorem normalizes")
    check_mutation(lean, build, "host-unfolds-itself",
                   "| .var _ => none", "| .var i => some (.var i)",
                   "example : imports var 0 = some (var 0) := rfl", **unfolding,
                   theorem="theorem ClosedImports.push", until="theorem ClosedImports.initial")


def check_linkage(lean, build):
    linkage = dict(module="KioPrime/Linkage.lean", namespace="Kio.Prime.Normalization.Linkage")
    check_mutation(lean, build, "leak-constructor-witness",
                   "(lam (wrap (n+1) (var 0)))", "(lam (var 0))",
                   "example : makeBox 2 = delays 2 Primitive.unit := rfl",
                   **linkage, theorem="theorem constructor", until="theorem expose")
    check_mutation(lean, build, "skip-witness-stage",
                   "delays (n+1) (lam (wrap", "delays n (lam (wrap",
                   "example : makeBox 1 = lam (wrap 1 (var 0)) := rfl",
                   **linkage, theorem="theorem constructor", until="theorem expose")
    check_mutation(lean, build, "expose-payload-type",
                   "p@(.bind _ _) => Nominal.answer p", "p@(.bind _ _) => inner p",
                   "example : view (.bind .star (.body (.bound 0))) = .bound 0 := rfl",
                   **linkage, theorem="theorem constructor", until="theorem expose")
    check_mutation(lean, build, "capture-visible-parameter",
                   "liftAt 0 (raiseBy n t)", "liftAt 1 (raiseBy n t)",
                   "example : raiseBy 2 (.bound 0) = .bound 0 := rfl",
                   **linkage, theorem="private theorem skip", until="theorem recent")
    check_mutation(lean, build, "unlinked-import",
                   "(cons e env)", "(cons (app (lam (app (var 0) (var 0))) (lam (app (var 0) (var 0)))) env)",
                   """example (pick : Nat → Option Unit) (b : Body (fun _ : Unit => 0))
    (other : Env) (h : Provides pick other b t e) :
    Bindings pick other b [t] (cons (app (lam (app (var 0) (var 0))) (lam (app (var 0) (var 0)))) var) :=
  .prepend (.external []) h""",
                   **linkage, theorem="theorem ready", until="open Declarations Positivity")


def check_normalization(lean, build):
    values = dict(module="KioPrime/IntrinsicValues.lean",
                  namespace="Kio.Prime.Normalization.Intrinsic")
    check_mutation(lean, build, "forget-saved-result-type",
                   "delay (delay (delay (lam (choose (var 0)))))",
                   "delay (delay (lam (choose (var 0))))",
                   "example : eitherValue = delay branchValue := rfl",
                   **values, theorem="theorem Binding.typed", until="theorem injection_call")
    check_mutation(lean, build, "always-demand-on-true",
                   "logicalValue (on : Sums.Side) := lam (short on",
                   "logicalValue (_on : Sums.Side) := lam (short .left",
                   "example : logicalValue .right = logicalValue .left := rfl",
                   **values, theorem="theorem logical_call", until="end Kio.Prime.Normalization.Intrinsic")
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
    check_mutation(lean, build, "extra-hidden-stage",
                   "| .body _ => 0", "| .body _ => 1",
                   "example : (Payload.bind .star (.body (.bound 0))).count = 2 := rfl",
                   module="KioPrime/Nominal.lean", namespace="Kio.Prime.Nominal",
                   theorem="theorem Opens.length", until="private theorem typedHead")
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


def check_nominal_key(lean, build):
    rules = dict(module="KioSurface/NominalKey.lean", namespace="Kio.Backend.NominalKey")
    check_mutation(lean, build, "omit-name-width",
                   "header tag word.length ++ word", "header tag 0 ++ word",
                   """example : piece 67 [97] ++ [98] = piece 67 [97,98] ++ [] := rfl""",
                   **rules, theorem="theorem component", until="theorem exactName")
    check_mutation(lean, build, "omit-first-module",
                   "modules.flatMap (piece 67)", "modules.tail.flatMap (piece 67)",
                   """example : encode [[97]] [84] = encode [[98]] [84] := rfl""",
                   **rules, theorem="theorem exactName", until="private theorem recovered")


def check_returned_binders(lean, build):
    rules = dict(module="KioSurface/ReturnedBinders.lean",
                 namespace="Kio.Surface.Ordinary.ReturnedBinders")
    check_mutation(lean, build, "substitute-past-a-binder",
                   "replay atoms ks (substAt 0 x b) xs",
                   "replay atoms ks (substAt 1 x b) xs",
                   """example : replay (fun _ => none) [] (.all .star (.bound 0)) [.unit] =
    some (.bound 0) := rfl""",
                   **rules, theorem="theorem valid", until="def brackets")
    check_mutation(lean, build, "reverse-returned-arguments",
                   "(List.range n).reverse.mapM", "(List.range n).mapM",
                   """example : candidates selector (arrows .unit .bottom .unit) =
    some [.bottom,.unit] := rfl""",
                   **rules, theorem="theorem solve", until="structure Route")
    check_mutation(lean, build, "ignore-repeated-type",
                   "guard (replay atoms ks source xs == some target)",
                   "guard (replay atoms ks source xs).isSome",
                   """example : brackets (fun _ => none) []
    (.all .star (.binary .arrow (.bound 0) (.bound 0)))
    (.binary .arrow .unit .bottom) = some [.unit] := by decide""",
                   **rules, theorem="theorem checked", until="def arrows")
    check_mutation(lean, build, "brackets-moved-into-callback",
                   "(invoke (applyTypes input r.inside)) r.middle",
                   "(invoke (applyTypes input (r.inside ++ r.middle))) []",
                   """example : term (.var 0) (.var 2) ⟨selector, .unit, [], [.unit], []⟩ =
    call (.var 0) .unit (invoke (.tapp (.var 2) .unit)) := rfl""",
                   **rules, theorem="theorem sound", until="end Kio.Surface.Ordinary.ReturnedBinders")


def check_package_calls(lean, build):
    rules = dict(module="KioSurface/PackageCalls.lean", namespace="Kio.Backend.PackageCalls")
    check_mutation(lean, build, "reverse-type-substitution",
                   "subst outer (inner i)", "subst inner (outer i)",
                   """example : compose (fun _ => .unit) (fun _ => .pair .unit .unit) 1 = .unit := rfl""",
                   **rules, theorem="theorem twice", until="def bindArgs")
    check_mutation(lean, build, "transpose-forwarded-values",
                   "xs.foldr push", "xs.reverse.foldr push",
                   """example : bindArgs 0 [7, 11] 0 = 11 := rfl""",
                   **rules, theorem="theorem bindings", until="theorem forward")
    setup = """private def machine : Output Nat Nat Nat Nat :=
  ⟨fun _ _ => 0, fun x => (true, x), fun _ _ => stop⟩
private def page : Page (Nat ⊕ Nat) := ⟨[], [(5, .load 0), (6, .load 1)]⟩
"""
    check_mutation(lean, build, "adjacent-function",
                   "readKey k (ps.flatMap Page.code)", "readKey (k+1) (ps.flatMap Page.code)",
                   setup + """example :
    ((native machine 0 [page] 1).op (.inr 5) [8, 4] 0).answer = .ok 4 := rfl""",
                   **rules, theorem="theorem entered", until="theorem rules")
    check_mutation(lean, build, "suppress-both-calls",
                   "match lookup key with",
                   "match (lookup key).filter (fun _ => false) with",
                   setup + """example :
    ((native machine 0 [page] 1).op (.inr 5) [8, 4] 0).answer = .error none := rfl""",
                   **rules, theorem="theorem entered", until="theorem rules")


def check_formation(lean, build):
    rules = dict(module="KioSurface/Formation.lean", namespace="Kio.Backend.Formation")
    setup = """private def native : Layout Shape := ⟨id, .arrow, .choice, fun _ _ => rfl, fun _ _ => rfl⟩
private def empty : NativeOps Nat Shape := fun _ _ _ => False
"""
    check_mutation(lean, build, "wrong-slot",
                   "env[i]? = some t", "env[i+1]? = some t",
                   setup + """example : ¬ accepts native empty [.unit] (.load 0) .unit := by
  simp [accepts]""",
                   **rules, theorem="mutual\n  theorem formed", until="def arity")
    check_mutation(lean, build, "drop-operand",
                   "| .done, ts => ts = []", "| .done, _ => True",
                   setup + """example : supplies native empty [] .done [.unit] := by
  simp [supplies]""",
                   **rules, theorem="theorem complete", until="open Delivery Files")
    check_mutation(lean, build, "extra-operand",
                   "| .store _ _, [] => False", "| .store _ _, [] => True",
                   setup + """example : supplies native empty [.unit] (.store (.load 0) .done) [] := by
  simp [supplies]""",
                   **rules, theorem="theorem complete", until="open Delivery Files")
    check_mutation(lean, build, "index-by-key",
                   "if owner = i then some key", "if owner = key then some i",
                   """example : keyAt 2 [(2,5),(7,2)] = some 5 := rfl""",
                   **rules, theorem="theorem inverse", until="def Exact")
    check_mutation(lean, build, "missing-issued-owner",
                   "↔ site i = true ∧ i ∈ g.active.map Request.owner",
                   "→ site i = true ∧ i ∈ g.active.map Request.owner",
                   """example : Exact ⟨[⟨4,9,[],[]⟩],[]⟩ (fun _ => true)
    (P := Nat) (fun _ => none) := by simp [Exact]""",
                   **rules, theorem="theorem assign", until="theorem linked")
    check_mutation(lean, build, "other-body",
                   "readKey key (ps.flatMap Page.code)", "readKey (key+1) (ps.flatMap Page.code)",
                   setup + """private def one : Page (Nat ⊕ Nat) :=
  ⟨[(0, ([.unit], .unit))], [(0, .load 0)]⟩
example : ¬ hosted native empty [one] (.inr 0) [.unit] .unit := by
  simp [hosted, one, readKey]""",
                   **rules, theorem="theorem linked", until="end Kio.Backend.Formation")


def check_propagation(lean, build):
    rules = dict(module="KioSurface/Propagation.lean", namespace="Kio.Backend.Propagation")
    check_mutation(lean, build, "invent-at-leaf",
                   "row.2.any (consult view start now)", "row.2.all (consult view start now)",
                   """private def empty : Facts := ⟨fun _ => false⟩
example : sweep .live [(0, [])] empty 0 = true := rfl""",
                   **rules, theorem="private theorem soundVisit", until="private theorem soundRows")
    check_mutation(lean, build, "lose-caller",
                   "i == row.1 || now i", "i == row.1 + 1 || now i",
                   """private def second : Facts := ⟨fun i => i == 1⟩
example : sweep .snapshot [(0,[1])] second 0 = false := rfl""",
                   **rules, theorem="private theorem soundVisit", until="def stable")
    check_mutation(lean, build, "premature-stability",
                   "a r.1 == b r.1", "a r.1 == b (r.1 + 2)",
                   """private def second : Facts := ⟨fun i => i == 1⟩
example : stable [(0,[1])] second (sweep .snapshot [(0,[1])] second) = true := rfl""",
                   **rules, theorem="theorem fixed", until="def missing")


def check_recovery(lean, build):
    rules = dict(module="KioSurface/Recovery.lean", namespace="Kio.Backend.Recovery")
    check_mutation(lean, build, "ignore-outer-shadow",
                   "if x = y then some id else s x", "if x = y then s x <|> some id else s x",
                   """example : observed 1 (fun _ => some 1) (.inner 2 "x" (.read "x")) = true := rfl""",
                   **rules, theorem="theorem lexical ", until="theorem local_capture ")
    check_mutation(lean, build, "ignore-function-shadow",
                   "if x ∈ ps then none else s x", "if x ∈ ps then s x else none",
                   """example : observed 1 (fun _ => some 1) (.mask ["x"] (.read "x")) = true := by decide""",
                   **rules, theorem="theorem lexical ", until="theorem local_capture ")
    check_mutation(lean, build, "ignore-tail-name",
                   "if path test = some name", "if path test ≠ none",
                   """example : continuation (fun _ => some "other") (fun _ => true)
    [some "tail"] ["__either__"] [.value (.leaf 1), .value (.leaf 2), .value (.leaf 3)] =
      some ("tail", .leaf 2, .leaf 3) := by decide""",
                   **rules, theorem="theorem exactly ", until="end Kio.Backend.Recovery")
    check_mutation(lean, build, "allow-one-computed-handler",
                   "immediate left ∧ immediate right", "(immediate left ∨ immediate right)",
                   """example : continuation (fun _ => some "tail") (fun t => t == .leaf 2)
    [some "tail"] ["__either__"] [.value (.leaf 1), .value (.leaf 2), .value (.leaf 3)] =
      some ("tail", .leaf 2, .leaf 3) := by decide""",
                   **rules, theorem="theorem exactly ", until="end Kio.Backend.Recovery")
    check_mutation(lean, build, "reverse-components",
                   "| .pair x y => some (x, y)", "| .pair x y => some (y, x)",
                   """example : expose 1 (.pair (.leaf 0) (.leaf 1)) =
    some (.leaf 1, [.leaf 0]) := rfl""",
                   **rules, theorem="theorem exactCut", until="def wrappers")
    check_mutation(lean, build, "stop-at-wrapper",
                   "| .wrap inner => components inner", "| .wrap _ => none",
                   """example : expose 1 (.wrap (.pair (.leaf 0) (.leaf 1))) = none := rfl""",
                   **rules, theorem="theorem wrapped", until="abbrev Effects")
    check_mutation(lean, build, "evaluate-packet-twice",
                   "| none => project f n p", "| none => seqRun (eval f p) fun _ => project f n p",
                   """private def record : Effects Unit Nat Unit :=
  fun i s => ⟨[i], s, .ok (.pair .unit .unit)⟩
example : (prepared record 1 (.leaf 7) ()).trace = [7, 7] := rfl""",
                   **rules, theorem="theorem recovered", until="theorem consumed")
    check_mutation(lean, build, "incomplete-type-arguments",
                   "n != 0 && n != types", "n > types",
                   """example : classify 2 0 [.ty, .value (.leaf 0)] =
    some (1, [.leaf 0]) := rfl""",
                   **rules, theorem="theorem accepted", until="theorem typed")


def check_purity(lean, build):
    rules = dict(module="KioSurface/Purity.lean", namespace="Kio.Backend.Purity")
    check_mutation(lean, build, "forget-closure-capture",
                   "!strong || analyze true (push true scope) b",
                   "!strong || analyze true (fun _ => true) b",
                   "example : analyze true (fun _ => false) (.fn (.ref 1)) = true := rfl",
                   **rules, theorem="theorem free", until="inductive Value")
    call = ".call (.ref 0) .literal"
    for name, old, new, expr in [
            ("trust-let-host", "scope x && analyze strong (push strong scope) b",
             "scope x && analyze strong (push true scope) b", f".bind (.ref 0) ({call})"),
            ("trust-callback-argument", "analyze true scope f && analyze true scope x",
             "analyze true scope f && analyze strong scope x", f".call (.fn ({call})) (.ref 0)"),
            ("trust-callee", "analyze true scope f && analyze true scope x",
             "analyze strong scope f && analyze true scope x", call),
    ]:
        check_mutation(lean, build, name, old, new,
                       f"""example : analyze false (fun _ => false) ({expr}) = true := rfl
example : run 5 (fun _ => .host) ({expr}) = .request := rfl""",
                       **rules, theorem="theorem quiet", until="inductive Evaluates")

    local = dict(module="KioSurface/LocalEvaluation.lean", namespace="Kio.Backend.Purity")
    check_mutation(lean, build, "capture-type-slot",
                   ".tlam _ b => .fn (translate (Nat.succ ∘ pos) b)",
                   ".tlam _ b => .fn (translate pos b)",
                   """example : analyze true (fun _ => false)
    (translate id (.tlam .star (.var 0))) = true := rfl""",
                   **local, theorem="theorem strong", until="inductive Ready")
    check_mutation(lean, build, "ignore-specialization",
                   ".tapp f _ => .call (translate pos f) .literal",
                   ".tapp f _ => .pair (translate pos f) .literal",
                   """example : analyze false (fun _ => false)
    (translate id (.tapp (.tlam .star (.app (.var 0) .unit)) .unit)) = true := rfl""",
                   **local, theorem="theorem ready", until="theorem Ready.substitute")
    check_mutation(lean, build, "trust-provider-label",
                   "(!flag || admitted scope (refs (translate id d.body)))", "true",
                   """example : certify [⟨.binary .arrow .unit .unit,
    .lam .unit (.app (.var 1) (.var 0))⟩] [true] (fun _ => false) =
      some (push true (fun _ => false)) := rfl""",
                   **local, theorem="private theorem definitions", until="theorem delivered")
    check_mutation(lean, build, "trust-import-position",
                   "(locate needs ports)", "(locate needs (needs ++ ports))",
                   """private def fn := Ty.binary .arrow .unit .unit
example : inspect (push false (push true (fun _ => false)))
    [(1, fn), (2, fn)] [(2, fn), (1, fn)] (.app (.var 1) .unit) = true := rfl""",
                   **local, theorem="theorem delivered", until="end Kio.Backend.Purity")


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
    check_mutation(lean, build, "let-fallback-take-direct-name",
                   "let (preferred, retry) := passNames o (fun r => [r.preferred]) env rs",
                   "let (preferred, retry) := passNames o (fun r => r.preferred :: r.fallbacks) env rs",
                   """example : allocate (fun _ _ => true) []
    [⟨1, 4, [5, 6], [4]⟩, ⟨2, 5, [6], []⟩] = ([(6, 2), (5, 1)], []) := rfl
""", **allocation, theorem="theorem preferred_lookup", until="theorem epoch_correct")
    check_mutation(lean, build, "forget-displaced-owners",
                   "passNames o Request.fallbacks preferred retry",
                   "passNames o Request.fallbacks preferred (retry.take 0)",
                   """example : allocate (fun _ _ => true) [(4, 2)]
    [⟨1, 4, [5], []⟩] = ([(4, 2)], []) := rfl
""", **allocation, theorem="theorem epoch_correct", until="theorem blocked_bound")
    observations = dict(module="KioSurface/BackendObservations.lean",
                        namespace="Kio.Backend.Observations",
                        theorem="theorem fields", until="theorem detects")
    check_mutation(lean, build, "omit-forwarded-alternative",
                   "if u then [b.1, b.2]", "if u then [b.2]",
                   "example : walk (.sum (0,1) (2,3) .callable) = (true, [0,1,3]) := rfl",
                   **observations)
    check_mutation(lean, build, "forget-original-payload",
                   "[a.1, a.2] ++ xs ++ if u", "[a.1] ++ xs ++ if u",
                   "example : walk (.sum (0,1) (2,3) .callable) = (true, [0,2,3]) := rfl",
                   **observations)
    check_mutation(lean, build, "lose-nested-replacement",
                   "(u || v, [a.1", "(u, [a.1",
                   """example : (walk (.visible 5 6
    (.product (0,1) (2,3) .leaf .callable))).2 = [5,0,1,2,3] := rfl""",
                   **observations)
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


def check_saved(lean, build):
    controls = dict(module="KioSurface/Saved.lean", namespace="Kio.Saved")
    check_mutation(lean, build, "reuse-by-text-length",
                   "if key = text", "if key.length = text.length",
                   'example : fetch id "b" [("a", "a")] = "a" := by decide +kernel',
                   **controls, theorem="theorem same_tree", until="abbrev History")
    check_mutation(lean, build, "skip-edited-dependency",
                   "previous = some c.files", "previous.isSome = true",
                   """
def src : Files := [([1], "entry"), ([2], "old")]
def now : Check Nat Nat :=
  ⟨[([1], "entry"), ([2], "broken")], true, some 0, fun problem => problem.getD 0⟩
def validate : Walk String Nat := fun _ files => if files = src then none else some 13
def empty : History (fun s => s) := fun _ => ⟨[], .empty⟩
example : Recorded id validate (some src) := .success empty (by decide +kernel)
example : shared id validate empty (some src) now = 0 ∧
    conclude now (validate id now.files) = 13 := by decide +kernel
""", **controls, theorem="theorem same_check", until="structure Turn")
    check_mutation(lean, build, "share-private-state",
                   "if n = client then next", "if n ≠ client then next",
                   "example : update (fun _ => 0) 0 1 2 = 1 := rfl",
                   **controls, theorem="theorem private_prompt", until="def trace")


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


def check_carrier(lean, build):
    carrier = dict(module="KioSurface/BackendCarrier.lean", namespace="Kio.Backend.Carrier")
    check_mutation(lean, build, "erase-outer-argument",
                   "then args.flatMap (captures i)", "then []",
                   """example : captures 1 (.named 7 [.var 1, .var 0]) = [] := by simp [captures, mentions]""",
                   **carrier, theorem="theorem visible ", until="def pack ")
    check_mutation(lean, build, "retain-closed-argument",
                   "if i == k then [] else [.var k]", "if i == k then [.var i] else [.var k]",
                   """example : (captures 1 (.var 1)).length = 1 := by simp [captures]""",
                   **carrier, theorem="theorem visible ", until="def pack ")
    check_mutation(lean, build, "forget-enclosing-order",
                   "some (min i j)", "some (max i j)",
                   """example : dep (.quant 1 (.node .fn (.bound 1) (.bound 0))) = none := rfl""",
                   **carrier, theorem="theorem combine", until="theorem minimum")
    check_mutation(lean, build, "treat-local-as-captured",
                   "if dep t = some i then none else dep t", "if dep t = some i then dep t else none",
                   "example : dep (.quant 1 (.bound 1)) = some 1 := rfl",
                   **carrier, theorem="theorem minimum", until="theorem independent")
    check_mutation(lean, build, "reverse-capture-order",
                   "left.fields ++ right.fields", "right.fields ++ left.fields",
                   """example : (factor (.node .fn (.node .prod (.bound 0) (.outside 1))
    (.outside 2))).fields = [.outside 2, .outside 1] := rfl""",
                   **carrier, theorem="theorem compositional", until="theorem apply_stage")
    check_mutation(lean, build, "collapse-unused-stage",
                   ": Plan := bindAt i (factor body)", " : Plan := let _ := i\u003b factor body",
                   "example : (stage 0 (.outside 1)).shape = .hole := rfl",
                   **carrier, theorem="theorem apply_stage", until="inductive Kind")
    check_mutation(lean, build, "keep-domain-as-residual",
                   "some (.arrow _ r), n + 1 => drop (some r) n",
                   "some (.arrow d _), n + 1 => drop (some d) n",
                   """example : drop (some (.arrow .star (.arrow .star .star))) 1 =
    some .star := rfl""", **carrier, theorem="theorem residual", until="def tree")


def check_projections(lean, build):
    driver = dict(module="KioSurface/ProjectionExamples.lean", namespace="ProjectionExamples")
    check_mutation(lean, build, "projection-reuse-first-value",
                   "| n + 2, i + 1, e => readSlot (n + 1) i (.snd e)",
                   "| n + 2, i + 1, e => readSlot (n + 1) i (.fst e)",
                   "example : readSlot 2 1 .env = some (.fst .env) := rfl",
                   **driver, theorem="private theorem observe ", until="private theorem item ")
    check_mutation(lean, build, "projection-accept-only-types",
                   "some body => verify term (.arrow (domain args) (.param ret)) body",
                   "some _ => verify term (.arrow (domain args) (.param ret)) (lower term)",
                   "example : entry [0,0] 0 1 [0,0] 0 1 = true := by decide",
                   **driver, theorem="theorem selected ", until="theorem invoked ")
    packet = dict(module="KioSurface/BackendPackets.lean", namespace="Kio.Backend.Typed.Packets",
                  theorem="theorem projection", until="end Kio.Backend.Typed.Packets")
    check_mutation(lean, build, "projection-truncate-tail",
                   "| 0, 1 => p", "| 0, 1 => .fst p",
                   """example : selector .env 1 2 = .fst (.snd .env) := rfl
""", **packet)
    check_mutation(lean, build, "projection-wrong-path",
                   "selector (.snd p) i", "selector (.fst p) i",
                   """example : selector .env 1 2 = .fst .env := rfl
""", **packet)
    check_mutation(lean, build, "projection-wrong-type",
                   "| .pair a _, 0, _ + 2 => some a", "| .pair _ b, 0, _ + 2 => some b",
                   """example : slot (.pair .unit (.param 0)) 0 2 = some (.param 0) := rfl
""", **packet)


def check_goal_union(lean, build):
    union = dict(module="KioSurface/GoalUnion.lean", namespace="Kio.Surface.GoalUnion")
    check_mutation(lean, build, "goal-younger-owner",
                   "link s (min (s.root a) (s.root b)) (max (s.root a) (s.root b))",
                   "link s (max (s.root a) (s.root b)) (min (s.root a) (s.root b))",
                   "example : (join (start fun _ => false) 1 0).root 0 = 1 := rfl",
                   **union, theorem="theorem valid ", until="variable {T")
    check_mutation(lean, build, "goal-weaken",
                   "then s.mono x || s.mono y", "then s.mono x && s.mono y",
                   "example : (join (start fun i => i == 1) 1 0).mono 0 = false := rfl",
                   **union, theorem="theorem combine ", until="theorem equation ")
    check_mutation(lean, build, "goal-late-snapshot",
                   "e.undo.or (some e.now)", "some e.now",
                   "example : rollback ([1, 2].foldl write ⟨none, none⟩) = some 1 := rfl",
                   **union, theorem="theorem restore ", until="theorem transaction ")


def check_body(lean, build):
    body = dict(module="KioSurface/BackendBody.lean", namespace="Kio.Backend.Body",
                theorem="mutual\n  theorem body ", until="end Kio.Backend.Body")
    machine = """private def sample : Native Nat Unit Nat Nat :=
  ⟨fun _ e => e 0, fun x => (x == 0, x+5),
    fun p xs _ => ⟨[p], (), .ok (xs.headD p)⟩⟩
private def run (term : Expr Nat) := execute sample (fun i => i+1) (emit id term) ()
"""
    check_mutation(lean, build, "body-reverse-operands", "ret saved.reverse", "ret saved",
                   machine + """example : (run (.apply 3 (.cons (.read 0) (.cons (.read 1) .nil)))).answer
    = .ok 2 := rfl
""", **body)
    check_mutation(lean, build, "body-forget-payload",
                   "then execute m (push payload e) l", "then execute m e l",
                   machine + """example : (run (.choose (.apply 0 .nil) (.read 0) (.read 1))).answer
    = .ok 1 := rfl
""", **body)
    check_mutation(lean, build, "body-drop-sequence",
                   ".discard (emit tag x) (emit tag b)", "let _ := emit tag x; emit tag b",
                   machine + """example : (run (.seq (.apply 9 .nil) (.read 0))).trace = [] := rfl
""", **body)


def check_growth(lean, build):
    check_mutation(lean, build, "wrong-typed-provider",
                   "e.substituteValues slots",
                   "e.substituteValues (fun i => slots (i+1))",
                   """example :
    read Term.var (.tlam .star (.lam .unit (.app (.var 1) (.var 0)))) =
      .tlam .star (.lam .unit (.app (.var 2) (.var 0))) := rfl""",
                   module="KioPrime/LinkedGrowth.lean", namespace="Kio.Prime.Host",
                   theorem="private theorem reads ", until="private theorem steps ")
    slots = dict(module="KioPrime/Imports.lean", namespace="Kio.Prime.Normalization.Modules")
    check_mutation(lean, build, "lose-import-on-growth",
                   "  sites.mapM (port decode w env c)\n",
                   "  if env.length > 1 then none else sites.mapM (port decode w env c)\n",
                   """example :
    let world : Header.World := fun _ _ => some ⟨.all, 7, 0, false⟩
    let env : Header.Header := [(2, .item [1] 0)]
    let larger : Header.Header := (3, .qualifier [4]) :: env
    let sites : List Site := [(fun _ => none, .bare 2)]
    Header.admit env = true ∧ Header.admit larger = true ∧
      importSlots Ty.atom world env [] sites = some [(7, .atom 0)] ∧
      importSlots Ty.atom world larger [] sites = none := ⟨rfl,rfl,rfl,rfl⟩""",
                   **slots, theorem="theorem preservedImports ", until="theorem slotAt ")
    check_mutation(lean, build, "identify-import-by-signature",
                   "=> some (d.identity, decode d.signature)", "=> some (d.signature, decode d.signature)",
                   """example :
    let world : Header.World := fun _ _ => some ⟨.all, 7, 0, false⟩
    let env : Header.Header := [(3, .qualifier [2])]
    importSlots (fun _ => .unit) world env [] [(fun _ => none, .member 3 1)] =
      some [(0, .unit)] := rfl""",
                   **slots, theorem="theorem slotAt ", until="theorem retained ")
    check_mutation(lean, build, "decode-import-by-identity",
                   "=> some (d.identity, decode d.signature)", "=> some (d.identity, decode d.identity)",
                   """example :
    let world : Header.World := fun _ _ => some ⟨.all, 7, 0, false⟩
    let env : Header.Header := [(2, .item [1] 0)]
    importSlots Ty.atom world env [] [(fun _ => none, .bare 2)] =
      some [(7, .atom 7)] := rfl""",
                   **slots, theorem="theorem slotAt ", until="theorem retained ")
    growth = dict(module="KioPrime/Growth.lean", namespace="Kio.Prime.Normalization.Modules")
    check_mutation(lean, build, "forget-provider-relocation",
                   "(locate needs now))).sub b", "(locate needs old))).sub b",
                   """example :
    let needs : Layout := [(1,.unit)]
    let env := cons (.var 9) (.var)
    (erase ((Term.var 0).renameValue (locate needs needs))).sub env = .var 9 := rfl""",
                   **growth, theorem="theorem client ", until="theorem block ")
    check_mutation(lean, build, "insert-at-the-wrong-end",
                   "Preserves old a (p :: now) (cons value b)",
                   "Preserves old a (p :: now) (fun i => if i = 0 then value else b i)",
                   """example :
    let b : Nat → Expr := .var
    let shifted := fun i => if i = 0 then Expr.var 9 else b i
    shifted ([(2,Ty.unit),(1,Ty.unit)].idxOf (1,Ty.unit)) = .var 1 := rfl""",
                   **growth, theorem="theorem fresh ", until="theorem shared ")
    check_mutation(lean, build, "reuse-old-import-slots",
                   "e.renameValue (locate needs more)",
                   "(let _ := (needs, more); e)",
                   """example :
    let t := Ty.binary .arrow .unit .unit
    let old : Layout := [(0,t)]
    let added : Layout := [(1,t), (0,t)]
    let e := Term.lam .unit (.app (.var 1) (.var 0))
    let wrong := widen old added e
    infer (fun _ => none) [] (types added) wrong = some t ∧
      wrong = .lam .unit (.app (.var 1) (.var 0)) := by
  constructor <;> rfl""",
                   **growth, theorem="theorem consumerExtension ", until="def reindex ")
    check_mutation(lean, build, "reuse-module-import-slots",
                   "(ds.map Prod.fst).zip (move f ds)",
                   "(ds.map Prod.fst).zip (move (let _ := f; id) ds)",
                   """example :
    let t := Ty.binary .arrow .unit .unit
    let widened : Layout := [(1,t), (0,t)]
    let ds : Code := [(2, ⟨t, .var 0⟩), (3, ⟨t, .var 1⟩)]
    let wrong := reindex (locate [(0,t)] widened) ds
    accepts (fun _ => none) (types widened) (wrong.map Prod.snd) = true ∧
      (wrong[1]?).map (fun d => d.2.body) = some (.var 1) := by
  constructor <;> rfl""",
                   **growth, theorem="private theorem relocateBlock ", until="inductive AddsImports ")


def check_family_arguments(lean, build):
    scope = dict(module="KioPrime/Instantiation.lean", namespace="Kio.Prime.Normalization.Instantiation")
    reading = dict(scope, theorem="theorem meaning ", until="theorem explicitArgs ")
    check_mutation(lean, build, "reverse-caller-application",
                   ".apply (argument a f) (argument a t)", ".apply (argument a t) (argument a f)",
                   """example :
  argument (fun _ => trivial) (.binary .apply (.bound 1) (.bound 0)) =
    (.apply (.bound 0) (.bound 1) : Tree (fun _ : Unit => 1) Unit) := rfl""", **reading)
    check_mutation(lean, build, "forget-caller-parameter",
                   "| .bound i => .bound i", "| .bound _ => .bound 0",
                   """example :
  argument (fun _ => trivial) (.all .star (.bound 1)) =
    (.all (.bound 0) : Tree (fun _ : Unit => 1) Unit) := rfl""", **reading)
    check_mutation(lean, build, "force-caller-atom",
                   ".constant (a i)", ".constant (fun _ => a i [])",
                   """example :
  let a : Env := fun _ xs => xs.headD top
  let x : Index (fun _ : Unit => 1) → Candidate := fun _ => top
  evaluate x (fun _ : Unit => trivial) (fun _ => trivial)
    (argument a (.atom 0)) [both top top] = top := rfl""", **reading)

    check_mutation(lean, build, "capture-outer-constructor",
                   "if i < d then i else i+n", "if i ≤ d then i else i+n",
                   """example :
    lift 2 (.bound 0 : Tree (fun _ : Unit => 1) Unit) = .bound 0 := rfl""",
                   **scope, theorem="theorem lifted ", until="def supply ")
    check_mutation(lean, build, "lose-local-witness",
                   "if i < d then i else i+n", "if i < d then i+n else i+n",
                   """example :
    lift 1 (.hide 2 (.bound 0) : Tree (fun _ : Unit => 1) Unit) =
      .hide 2 (.bound 1) := rfl""",
                   **scope, theorem="theorem lifted ", until="def supply ")
    check_mutation(lean, build, "skip-hidden-binders",
                   "replace arg localIndex (d+n) a", "replace arg localIndex d a",
                   """example :
    replace (fun n (_ : Unit) => .bound n) (fun _ i => i) 0
      (.hide 2 (.param ()) : Tree (fun _ : Unit => 1) Unit) =
        (.hide 2 (.bound 0) : Tree (fun _ : Unit => 1) Unit) := rfl""",
                   **scope, theorem="private theorem across ", until="private theorem past ")

    spine = dict(module="KioPrime/Component.lean", namespace="Kio.Prime.Normalization.Component")
    check_mutation(lean, build, "forget-constructor-arguments",
                   "x ⟨m, fun i => evaluate x params ρ (args i)⟩",
                   "x ⟨m, fun i _ => evaluate x params ρ (args i) []⟩",
                   """example :
    let x : Index (fun _ : Unit => 1) → Candidate :=
      fun t => t.2 0 [both top top]
    let p : Unit → Family := fun _ args => args.headD top
    evaluate x p (fun _ => trivial) (.member () fun _ => .param ()) [] = top := rfl
""", **spine, theorem="theorem forward", until="theorem spine_head")
    check_mutation(lean, build, "reverse-constructor-prefix",
                   "xs.foldl Tree.apply head", "xs.reverse.foldl Tree.apply head",
                   """example :
    let x : Index (fun _ : Unit => 1) → Candidate := fun _ => top
    let p : Unit → Family := fun _ args => args.headD top
    let args := [.constant trivial, .product (.constant trivial) (.constant trivial)]
    evaluate x p (fun _ => trivial) (specializeHead (.param ()) args) [] =
      both top top := rfl
""", **spine, theorem="theorem specialized", until="theorem forward")


def check_payloads(lean, build):
    row = dict(module="KioPrime/Payloads.lean", namespace="Kio.Prime.Normalization.Payloads")
    syntax = dict(row, theorem="theorem agrees ", until="def hide ")
    check_mutation(lean, build, "payload-parameter-capture",
                   "raiseBy n (args j)", "raiseBy 0 (args j)",
                   """example :
  let f : Field (fun _ : Unit => 0) (fun _ => none) Unit 1 0 := .param ()
  code (fun _ => .bound 0) f = .bound 0 := rfl""", **syntax)
    check_mutation(lean, build, "payload-member-drift",
                   "application (.atom i)", "application (.atom (i+1))",
                   """example :
  let f : Field (fun _ : Unit => 0) (fun _ => some ()) Unit 0 0 :=
    .member 1 () rfl (fun i => Fin.elim0 i)
  code (fun _ => .unit) f = .atom 2 := rfl""", **syntax)
    check_mutation(lean, build, "payload-variance-direction",
                   ".arrow (equation a l) (equation a r)", ".arrow (equation a r) (equation a l)",
                   """example :
  let f : Field (fun _ : Unit => 0) (fun _ => none) Bool 0 0 :=
    .arrow (.param true) (.param false)
  equation (fun _ => trivial) f = .arrow (.param false) (.param true) := rfl""", **syntax)
    check_mutation(lean, build, "payload-binder-kinds",
                   "ks.foldr Nominal.Payload.bind", "ks.foldr (fun _ => Nominal.Payload.bind .star)",
                   """example : (hide [.constructor .star] .unit).scheme .unit =
  .all .star (.binary .arrow .unit .unit) := rfl""",
                   **row, theorem="theorem signature ", until="structure Row ")


def check_installation(lean, build):
    rules = dict(module="KioPrime/Installation.lean",
                 namespace="Kio.Prime.Normalization.Installation",
                 theorem="theorem block", until="theorem shapeIndependent")
    setup = """private def findSlot (n : Nat) := if n = 0 then some () else none
private abbrev count (_ : Unit) := 0
private def table : Payloads.Table count findSlot :=
  fun _ => ⟨0, rfl, [.star], .bound ⟨0, by decide⟩⟩
private def make : Request count := ⟨3, (), Fin.elim0, .construct⟩
private def get : Request count := ⟨4, (), Fin.elim0, .project⟩
"""
    check_mutation(lean, build, "drop-witness-stage",
                   "makeBox (table r.member).witnesses.length", "makeBox ((table r.member).witnesses.length - 1)",
                   setup + """example : operation table make = operation table get := rfl""",
                   **rules)
    check_mutation(lean, build, "reverse-installed-slots",
                   "rs.foldr", "rs.reverse.foldr",
                   setup + """example : install table [make, get] Expr.var 0 =
    operation table get := rfl""",
                   **rules)
    check_mutation(lean, build, "omit-projector-handler",
                   ".binary .arrow t (view p)", ".binary .arrow t t",
                   setup + """example : (port table get).2 =
    .binary .arrow (.atom 0) (.atom 0) := rfl""",
                   **rules)


def check_components(lean, build):
    layers = dict(module="KioPrime/Components.lean", namespace="Kio.Prime.Normalization.Components")
    check_mutation(lean, build, "lose-later-payload-dependency",
                   "Within used a ∧ Within used b", "Within used a ∨ Within used b",
                   """example : Within (fun _ => False) (.binary .product .unit (.atom 7)) :=
  .inl True.intro""",
                   **layers, theorem="theorem unchanged ", until="structure Ready ")
    check_mutation(lean, build, "forget-prior-nominal",
                   "used i ∨ ∃ m, pick i = some m", "used i ∧ ∃ m, pick i = some m",
                   """example : ¬ add (fun i => i = 0) (fun _ => (none : Option Unit)) 0 := by
  simp [add]""",
                   **layers, theorem="theorem preserve ", until="inductive Supply ")
    check_mutation(lean, build, "overwrite-prior-nominal",
                   "∀ i, used i → pick i = none",
                   "∀ i, ¬ used i → pick i = none",
                   """example : Fresh (fun i => i = 0) (fun i => if i = 0 then some () else none) :=
  fun _ h => by simp [h]""",
                   **layers, theorem="theorem preserve ", until="inductive Supply ")


def check_providers(lean, build):
    data = dict(module="KioPrime/Providers.lean",
                namespace="Kio.Prime.Normalization.Modules.Providers")
    check_mutation(lean, build, "wrong-provider-name",
                   "r.name == (path, name)", "r.name == (path, name + 1)",
                   """example :
    let x : Row := ⟨([3],2), ⟨.all,7,0,false⟩, .unit⟩
    world [x] [3] 1 = some x.declaration := rfl""",
                   **data, theorem="theorem published ", until="theorem grows ")
    check_mutation(lean, build, "reverse-provider-block",
                   "rows.map fun r => (r.declaration.identity, r.entry decode)",
                   "(rows.map (fun r => r.declaration.identity)).zip (rows.reverse.map (Row.entry decode))",
                   """example :
    let x : Row := ⟨([3],2), ⟨.all,7,0,false⟩, .lam .unit (.var 0)⟩
    let y : Row := ⟨([3],3), ⟨.all,8,0,false⟩, .lam .unit .unit⟩
    let decode := fun (_ : Nat) => Ty.binary .arrow .unit .unit
    let entries := assemble [] [block decode [x,y]]
    accepts (fun _ => none) [] entries = true ∧
      available [] [block decode [x,y]] = [(8,decode 0), (7,decode 0)] ∧
      entries.map Entry.body = [y.body, x.body] := ⟨rfl, rfl, rfl⟩""",
                   **data, theorem="private theorem installed ", until="theorem supplied ")


def check_modules(lean, build):
    modules = dict(module="KioPrime/Modules.lean", namespace="Kio.Prime.Normalization.Modules")
    check_mutation(lean, build, "same-type-wrong-import",
                   "dst.idxOf port", "(dst.map Prod.snd).idxOf port.2",
                   "example : locate [(0,.unit)] [(1,.unit),(0,.unit)] 0 = 0 := rfl",
                   **modules, theorem="theorem origin ", until="def Keeps ")
    check_mutation(lean, build, "move-local-reference",
                   "move (up f) ds", "move f ds",
                   """example :
    (move (fun _ => 1) [(0,⟨.unit,.unit⟩),(1,⟨.unit,.var 0⟩)]).map (·.body) =
      [.unit, .var 1] := rfl""",
                   **modules, theorem="theorem accepted ", until="def after ")


def check_splice(lean, build):
    splices = dict(module="KioSurface/Splice.lean", namespace="Kio.Surface.Splice")
    check_mutation(lean, build, "ufcs-position",
                   "| .forward | .reverseFirst => true", "| .forward | .reverse => true",
                   "example : splice .reverse [[1]] = some [[none, some 1]] := rfl",
                   **splices, theorem="theorem positions ", until="theorem missing ")
    check_mutation(lean, build, "ufcs-duplicate",
                   "| [] => some [[none]]", "| [] => some [[none,none]]",
                   "example : splice (A := Nat) .forward [] = some [[none,none]] := rfl",
                   **splices, theorem="theorem missing ", until="theorem empty ")
    check_mutation(lean, build, "ufcs-empty",
                   "| [] :: _ => none", "| [] :: _ => some [[none]]",
                   "example : splice (A := Nat) .reverse [[]] = some [[none]] := rfl",
                   **splices, theorem="theorem empty ", until="def Marked ")
    check_mutation(lean, build, "ufcs-over-type",
                   "| .call callee xs =>", "| .types e t => (e, [[t]])\n  | .call callee xs =>",
                   "example : (split (.types (.root 1) 2)).2 = [[2]] := rfl",
                   **splices, theorem="theorem outside ", until="structure Invocation ")
    check_mutation(lean, build, "ufcs-reverse-blocks",
                   "some ⟨rest.reverse, x, bs⟩", "some ⟨rest.reverse, x, bs.reverse⟩",
                   "example : (attach [[1]] [2,3]).map (·.blocks) = some [3,2] := rfl",
                   **splices, theorem="theorem finalPacket ", until="theorem separate ")
    blocks = dict(module="KioSurface/Blocks.lean", namespace="Kio.Surface.Blocks")
    check_mutation(lean, build, "product-order",
                   "| x :: y :: rest => .tuple x y rest", "| x :: y :: rest => .tuple y x rest",
                   "example : unpack (pack [1,2]) = [2,1] := rfl",
                   **blocks, theorem="theorem lossless ", until="theorem independent ")
    check_mutation(lean, build, "block-application-order",
                   "earlier.foldl", "earlier.reverse.foldl",
                   """example : project (P := Nat) false [.expr 1,.expr 2,.expr 3] =
    some (.discard 2 (.discard 1 (.finish 3))) := rfl""",
                   **blocks, theorem="theorem trailing ", until="structure Ops ")
    check_mutation(lean, build, "step-as-let",
                   "| .action p x false => .sourceLet p x body",
                   "| .action p x false => .localBind p x body",
                   """example : project true [.action 0 1 false,.expr 2] =
    some (.localBind 0 1 (.finish 2)) := rfl""",
                   **blocks, theorem="theorem order ", until="theorem correct ")


def check_alias_relocation(lean, build):
    controls = dict(module="KioSurface/AliasRelocation.lean",
                    namespace="Kio.AliasExpansion.Relocation",
                    theorem="theorem expansion", until="theorem agreement")
    check_mutation(lean, build, "alias-old-position",
                   ".alias i => .alias (slot i)", ".alias i => .alias i",
                   """example :
    observe [⟨[],.base,.neutral⟩, ⟨[],.base,.rigid⟩] 4
      (.close (term Nat.succ (.alias 0)) []) [] = some .neutral := rfl
""", **controls)
    check_mutation(lean, build, "alias-move-formal",
                   ".formal i => .formal i", ".formal i => .formal (slot i)",
                   """example :
    observe [] 4 (.close (term Nat.succ (.formal 0))
      [.close .rigid [], .close .neutral []]) [] = some .neutral := rfl
""", **controls)
    check_mutation(lean, build, "alias-stale-environment",
                   "(env.map (saved slot))", "env",
                   """example :
    observe [⟨[],.base,.neutral⟩, ⟨[],.base,.rigid⟩] 5
      (saved Nat.succ (.close (.formal 0) [.close (.alias 0) []])) [] =
      some .neutral := rfl
""", **controls)


def check_alias_members(lean, build):
    scope = dict(module="KioPrime/AliasScope.lean", namespace="Kio.Prime.AliasMembers.Scope")
    check_mutation(lean, build, "positional-count",
                   "n == m && positional ps args", "(n == m || n != m) && positional ps args",
                   """example : positional [(0,.star),(1,.star)] [.bare 1,.bare 0] = true := rfl""",
                   **scope, theorem="theorem identity", until="inductive Head")
    check_mutation(lean, build, "alias-renamed-source",
                   ".bare _, .item p s => some (p,s)", ".bare n, .item p _ => some (p,n)",
                   """example : target ⟨[(3,.item [1] 2)],[]⟩ [0] (.bare 3) = some ([1],3) := rfl""",
                   **scope, theorem="theorem lookup", until="theorem localTarget")
    check_mutation(lean, build, "alias-late-type",
                   "k.1 != c || k.2 ∈ env.localTypes", "k.1 != c || k.1 == c || k.2 ∈ env.localTypes",
                   """example : target ⟨[(4,.qualifier [0])],[]⟩ [0] (.qualified 4 [] 2) =
    some ([0],2) := rfl""",
                   **scope, theorem="theorem localTarget", until="structure Extension")

    alias = dict(module="KioPrime/AliasMembers.lean", namespace="Kio.Prime.AliasMembers")
    check_mutation(lean, build, "count-kinds-only",
                   "decide (pair.2 = params)", "decide (pair.2.length = params.length)",
                   """example : retain [.star] (some (([0],1),[.constructor .star])) =
    some (([0],1),[.constructor .star]) := rfl""",
                   **alias, theorem="private theorem edge", until="private inductive Ends")
    check_mutation(lean, build, "alias-leaf-only",
                   "if k = x then some a", "if k.2 = x.2 then some a",
                   """example : save (fun _ => none) ([0],1) none ([1],1) = some none := rfl""",
                   **alias, theorem="private theorem publish", until="private theorem correct")
    check_mutation(lean, build, "accept-alias-cycle",
                   "else (none, m)", "else (some (x,bs), m)",
                   """example :
    let x : Key := ([0],1)
    let w : Table := fun _ => some (.alias x [])
    (walk w x (fun _ => none) []).1 = some (x,[]) := by
  dsimp only
  rw [walk]
  simp""",
                   **alias, theorem="private theorem correct", until="theorem resolve")
    check_mutation(lean, build, "skip-alias-entry",
                   "todo.foldl (fun acc", "todo.tail.foldl (fun acc",
                   """example :
    let x : Key := ([0],1)
    let w : Table := fun _ => some (.alias x [])
    populate w [x] (fun _ => none) [x] x = none := rfl""",
                   **alias, theorem="private theorem complete", until="def terminal")
    check_mutation(lean, build, "alias-bridge-owner",
                   "site bridge decls r.1.1 r.1.2", "site bridge decls [] r.1.2",
                   """example :
    let w : Kio.Prime.AliasMembers.Table := fun k =>
      if k.2 = 0 then some (.alias ([1],1) []) else some (.nominal [])
    via (some (.imported [0] 0 ⟨.all,0,0,false⟩)) w [([0],0)]
      (fun p => p.isEmpty) (fun _ _ => some ⟨.all,.all,.all⟩) =
      some (([1],1),.both) := by
  dsimp only
  simp only [via, Kio.Prime.AliasMembers.through, Kio.Prime.AliasMembers.terminal,
    Kio.Prime.AliasMembers.populate, List.foldl_cons, List.foldl_nil]
  rw [Kio.Prime.AliasMembers.walk]
  simp [Kio.Prime.AliasMembers.walk, Kio.Prime.AliasMembers.save,
    Kio.Prime.AliasMembers.retain, Option.filter, site, select, exported]""",
                   module="KioSurface/BackendNominal.lean",
                   namespace="Kio.Backend.Typed.Nominal",
                   theorem="theorem terminalSurface",
                   until="theorem sameOwner")


def check_opening(lean, build):
    check_mutation(lean, build, "duplicate-type-application",
                   "(head, u :: args)", "(head, u :: u :: args)",
                   "example : (peel (.tapp (.var 0) .unit)).2 = [.unit, .unit] := rfl",
                   module="KioPrime/Opening.lean", namespace="Kio.Prime.Nominal",
                   theorem="theorem peelApplied", until="theorem reassemble")
    check_mutation(lean, build, "forget-witness-reversal",
                   "some (args.take hidden).reverse", "some (args.take hidden)",
                   """example : collect (applyTypes (.var 0) [.unit, .bottom]) 2 2 =
    some [.bottom, .unit] := rfl""",
                   module="KioPrime/Opening.lean", namespace="Kio.Prime.Nominal",
                   theorem="theorem collected", until="theorem focus")
    check_mutation(lean, build, "premature-witness-collection",
                   "if args.length = arity then", "if args.length ≤ arity then",
                   "example : collect (.tapp (.var 0) .unit) 2 1 = some [.unit] := rfl",
                   module="KioPrime/Opening.lean", namespace="Kio.Prime.Nominal",
                   theorem="theorem collectAt", until="theorem collected")
    check_mutation(lean, build, "include-universal-in-hidden-list",
                   "(spine.reverse.take arity).reverse", "spine.take arity",
                   "example : recover [.unit, .bottom] 1 = [.unit] := rfl",
                   module="KioPrime/Opening.lean", namespace="Kio.Prime.Nominal",
                   theorem="theorem witnesses", until="theorem constructorSuffix")
    at = dict(module="KioPrime/Opening.lean", namespace="Kio.Prime.Nominal",
              theorem="theorem opensExactly", until="def pending")
    check_mutation(lean, build, "reverse-delivered-witnesses",
                   "Term.app (applyTypes h us) v", "Term.app (applyTypes h us.reverse) v",
                   """example : delivered [.unit, .bottom] (.var 1) (.var 0) =
  .app (.tapp (.tapp (.var 0) .bottom) .unit) (.var 1) := rfl""", **at)
    check_mutation(lean, build, "replace-delivered-payload",
                   "Term.app (applyTypes h us) v", "Term.app (applyTypes h us) (v.renameValue Nat.pred)",
                   """example : delivered [.unit] (.var 1) (.var 2) =
  .app (.tapp (.var 2) .unit) (.var 0) := rfl""", **at)
    check_mutation(lean, build, "drop-exposed-witness",
                   "(expose p us v)", "(expose p us.tail v)",
                   """example : invoke (.bind .star (.body .unit)) [.unit] (.var 1) .unit (.var 0) =
  .app (.tapp (expose (.bind .star (.body .unit)) [] (.var 1)) .unit) (.var 0) := rfl""", **at)


def check_resumption(lean, build):
    client = dict(module="KioPrime/Resumption.lean", namespace="Kio.Prime.Host")
    check_mutation(lean, build, "type-binder-hides-host",
                   "| n, .tlam _ body | n, .tapp body _ => localOnly n body",
                   "| n, .tlam _ body => localOnly (n+1) body\n  | n, .tapp body _ => localOnly n body",
                   "example : localOnly 0 (.tlam .star (.var 0)) = true := rfl",
                   **client, theorem="theorem trim ", until="theorem localResult ")
    check_mutation(lean, build, "skip-captured-host",
                   "| n, .lam _ body => localOnly (n+1) body",
                   "| _, .lam _ _ => true",
                   "example : localOnly 0 (.lam .unit (.var 1)) = true := rfl",
                   **client, theorem="theorem trim ", until="theorem localResult ")
    check_mutation(lean, build, "omit-linked-substitution",
                   "0 => d.body.substituteValues env", "0 => d.body",
                   """example :
    install (fun _ => .unit) ⟨.unit, .var 0⟩ 0 = .var 0 := rfl""",
                   **client, theorem="theorem installAll ", until="def linked ")
    check_mutation(lean, build, "shift-an-older-definition-twice",
                   "i+1 => env i", "i+1 => env (i+1)",
                   "example : install Term.var ⟨.unit, .unit⟩ 1 = .var 1 := rfl",
                   **client, theorem="theorem installAll ", until="def linked ")
    check_mutation(lean, build, "install-in-reverse",
                   "ds.foldl install Term.var", "ds.reverse.foldl install Term.var",
                   """example :
    let op := Ty.binary .arrow .unit .unit
    let ports : Layout := [(10,op), (11,op)]
    let u : UnitPlan := ⟨ports, [(12,⟨op,.var 1⟩), (13,⟨op,.var 0⟩)]⟩
    let actual := linked ports [u] [(13,op)] (.app (.var 0) .unit)
    actual = .app (.var 0) .unit ∧
      infer (fun _ => none) [] (types ports) actual = some .unit := by
  constructor <;> rfl""",
                   **client, theorem="theorem eraseLinked ", until="theorem freshClient ")
    check_mutation(lean, build, "reverse-result-types",
                   "answers.map (infer k [] ctx) = ts.map some",
                   "answers.reverse.map (infer k [] ctx) = ts.map some",
                   """example :
    let pair := Ty.binary .product .unit .unit
    let ctx := [Ty.binary .arrow pair .unit, Ty.binary .arrow .unit pair]
    Responses (fun _ => none) ctx [(.var 1, .unit), (.var 0, .pair .unit .unit)]
      [.unit, .pair .unit .unit] := ⟨[_, .unit], rfl, rfl⟩""",
                   **client, theorem="theorem Responses.pair ", until="theorem Responses.count ")
    check_mutation(lean, build, "accept-a-reply-at-the-input-type",
                   "Value r → HasType k [] imports r b", "Value r → HasType k [] imports r a",
                   """example :
    Exchange (fun _ => none) [.binary .arrow .unit .bottom] (.app (.var 0) .unit) .unit :=
  .answer (c := fun t => t) (a := .unit) (b := .bottom) .hole .item .unit (.var rfl) .unit .unit""",
                   **client, theorem="theorem maintained ", until="inductive Endpoint ")


def check_goal_work(lean, build):
    scope = dict(module="KioSurface/GoalWork.lean", namespace="Kio.Surface.Ordinary.Selecting.GoalWork")
    check_mutation(lean, build, "cross-equality-arguments",
                   "(x,a) :: (y,b) :: rest", "(x,b) :: (y,a) :: rest",
                   """example : parts .unit .bottom .unit .bottom [] =
  [(.unit,.bottom),(.bottom,.unit)] := rfl""",
                   **scope, theorem="theorem exactSolutions", until="theorem sameAnswer")
    check_mutation(lean, build, "reflexive-flip",
                   "then e.swap else e", "then (e.1,e.1) else e",
                   "example : orient (fun _ => true) (.unit,.bottom) = (.unit,.unit) := rfl",
                   **scope, theorem="theorem reorder", until="theorem independent")
    check_mutation(lean, build, "treat-unsolved-as-unit",
                   "| .goal _ | .infer _ => none", "| .goal _ => some .unit | .infer _ => none",
                   "example : rigid (.goal 1) = some .unit := rfl",
                   **scope, theorem="theorem fixed", until="inductive Conflict")
    check_mutation(lean, build, "reflexive-occurrence",
                   "v ≠ .goal i → Conflict", "v = .goal i → Conflict",
                   "example : Conflict (.goal 2,.goal 2) := .cycle (by simp [refs]) rfl",
                   **scope, theorem="theorem rejected", until="theorem exclusive")


def check_goal_commits(lean, build):
    transaction = dict(module="KioSurface/GoalCommits.lean",
                       namespace="Kio.Surface.Ordinary.Selecting.GoalCommits")
    start = """private def zero : Store :=
  ⟨fun _ => none, id, by intro x y h; simp [children] at h⟩
"""
    check_mutation(lean, build, "write-sibling-goal",
                   "if i = e.1 then some", "if i = e.1 + 1 then some",
                   start + "example : write zero (0, .unit) 1 = some .unit := rfl",
                   **transaction, theorem="theorem edge", until="theorem usable")
    check_mutation(lean, build, "compute-using-other-goal",
                   "rebuild (expand s.table s.rank) v", "rebuild (fun i => expand s.table s.rank (i+1)) v",
                   start + "example : rhs zero (.goal 0) = .goal 1 := rfl",
                   **transaction, theorem="theorem current", until="theorem solution")
    check_mutation(lean, build, "substitute-an-unknown-early",
                   "knownForall (rhs s v)", "knownForall (rebuild (fun _ => .unit) (rhs s v))",
                   start + """example : observe zero (.all .star (.goal 1)) = some (.all .star .unit) := rfl
""", **transaction, theorem="theorem witness", until="theorem kept")
    check_mutation(lean, build, "publish-failed-goal",
                   "GoalUnion.rollback\n    ((changes i)", "GoalUnion.Entry.now\n    ((changes i)",
                   start + "example : undo zero (fun _ => [.bottom]) 2 = some .bottom := rfl",
                   **transaction, theorem="theorem restored", until="theorem retry")


def check_zonk(lean, build):
    zonk = dict(module="KioSurface/Zonk.lean", namespace="Kio.Surface.Ordinary.Selecting.Zonk")
    check_mutation(lean, build, "expand-the-adjacent-goal",
                   "| .goal i => env i", "| .goal i => env (i+1)",
                   """example :
    rebuild (fun i => if i = 1 then .unit else .bottom) (.goal 0) = .unit := rfl""",
                   **zonk, theorem="theorem pointwise ", until="theorem stable ")
    check_mutation(lean, build, "stop-expansion-at-a-scheme",
                   "| .all k b => .all k (rebuild env b)", "| .all k b => .all k b",
                   """example :
    rebuild (fun _ => .unit) (.all .star (.goal 0)) = .all .star (.goal 0) := rfl""",
                   **zonk, theorem="theorem openOnly ", until="theorem idempotent ")
    check_mutation(lean, build, "forget-the-last-binding",
                   "slot s (rank i + 1) i", "slot s (rank i) i",
                   "example : expand (fun _ => some .unit) id 0 = .goal 0 := rfl",
                   **zonk, theorem="theorem unfoldSlot ", until="theorem rebuildFree ")
    check_mutation(lean, build, "invent-solution-for-open-goal",
                   "| none => .goal i", "| none => .unit",
                   "example : slot (fun _ => none) 1 0 = .unit := rfl",
                   **zonk, theorem="theorem unfoldSlot ", until="theorem rebuildFree ")


def check_goal_occurs(lean, build):
    occurrence = dict(module="KioSurface/GoalOccurs.lean", namespace="Kio.Surface.GoalOccurs")
    check_mutation(lean, build, "goal-direct-only",
                   "(g x).any (search g needle n (x :: path))",
                   "(g x).any (search g needle n (x :: path)) && false",
                   "example : search (fun _ => [0]) 0 1 [] 1 = false := rfl",
                   **occurrence, theorem="theorem path ", until="def assign ")
    check_mutation(lean, build, "goal-wrong-slot",
                   "if x = needle then refs else g x",
                   "if x = needle+1 then refs else g x",
                   "example : assign (fun i => if i = 1 then [0] else []) 0 [] 1 = [] := rfl",
                   **occurrence, theorem="theorem necessary ", until="theorem sufficient ")


def check_numbers(lean, build):
    numbers = dict(module="KioSurface/BackendNumbers.lean", namespace="Kio.Backend.Numbers")
    check_mutation(lean, build, "unsigned-negative-zero",
                   "minus && m != 0", "minus",
                   "example : fits false true 256 0 = false := rfl",
                   **numbers, theorem="theorem integral ", until="def digits ")
    check_mutation(lean, build, "decimal-shift",
                   "(p.1 * 10^t, p.2 - t)", "(p.1 * 10^t, p.2 + t)",
                   "example : extend (1, 0) 1 = (10, 1) := rfl",
                   **numbers, theorem="theorem point ", until="def clamp ")


def check_discharge(lean, build):
    scope = dict(module="KioSurface/Discharge.lean", namespace="Kio.Equiv.Discharge")
    check_mutation(lean, build, "equiv-blame-first-arm",
                   ".error (.arm i e)", ".error (.arm (i * 0) e)",
                   """example : evaluate 0 [.ok 1, .error 3] = .error (.arm 0 3) := rfl""",
                   **scope, theorem="theorem armAt ", until="theorem fault_first ")
    check_mutation(lean, build, "equiv-blame-comparison-on-arm",
                   ".error (.comparison e)\n    | .ok gs", ".error (.arm 0 e)\n    | .ok gs",
                   """example : run (fun _ _ => .error 3) [.ok 1, .ok 2] = .error (.arm 0 3) := rfl""",
                   **scope, theorem="theorem comparison ", until="theorem success ")


def check_replay(lean, build):
    replay = dict(module="KioSurface/EquivReplay.lean", namespace="Kio.Equiv.Replay")
    check_mutation(lean, build, "equiv-only-first-reference",
                   "sites.filterMap", "(sites.take 1).filterMap",
                   """example : scan (fun _ _ => none) [(1,.localItem 1)] []
    (fun _ => some 1) [(fun _ => none, .bare 0), (fun _ => none, .bare 1)] = [] := rfl""",
                   **replay, theorem="theorem found ", until="theorem retain ")
    check_mutation(lean, build, "equiv-lose-transitive-callee",
                   "j ∈ refs i (s i) ∨ j ∈ rest", "j ∈ rest",
                   """example : Walk (fun _ => ()) (fun _ _ => [1]) [] [0] [0] :=
  .visit (by simp) (fun _ => Iff.rfl) .stop""",
                   **replay, theorem="theorem finish ", until="def record ")
    check_mutation(lean, build, "equiv-swap-recorded-body",
                   "then some (s i) else none", "then some (s 0) else none",
                   """example : record id [1] 1 = some 0 := rfl""",
                   **replay, theorem="theorem replay ", until="end Kio.Equiv.Replay")


def check_backend_opening(lean, build):
    scope = dict(module="KioSurface/BackendOpening.lean", namespace="Kio.Backend.Opening")
    check_mutation(lean, build, "omit-opening-stage",
                   "stages n (.force f)", "stages n f",
                   "example : stages 2 (.var 1) = .var 1 := rfl",
                   **scope, theorem="theorem applied", until="theorem fused")
    check_mutation(lean, build, "advance-opening-payload",
                   "Code.app (stages n h) x", "Code.app h (stages n x)",
                   "example : direct 1 (.var 1) .unit = .app (.var 1) (.force .unit) := rfl",
                   **scope, theorem="theorem fused", until="theorem replayOpening")
    check_mutation(lean, build, "discard-opening-argument",
                   "Code.app (stages n h) x", "Code.app (stages n h) (if n == 0 then x else .unit)",
                   "example : direct 1 (.var 1) (.var 2) = .app (.force (.var 1)) .unit := rfl",
                   **scope, theorem="theorem fused", until="theorem replayOpening")


def check_delivery(lean, build):
    scope = dict(module="KioSurface/BackendDelivery.lean", namespace="Kio.Backend.Delivery")
    check_mutation(lean, build, "print-other-file",
                   "(k, print k p)", "(k, print (k+1) p)",
                   "example : save (fun k (_ : Page Unit) => [k]) [(0, ⟨[],[]⟩)] = [(0,[1])] := rfl",
                   **scope, theorem="theorem restored", until="structure LayoutOk")
    check_mutation(lean, build, "read-other-file",
                   "(disk k).bind (parse k)", "(disk k).bind (parse (k+1))",
                   """example : load (fun k _ => if k = 0 then some (⟨[], []⟩ : Page Unit) else none)
  (fun _ => some []) [0] = [] := rfl""",
                   **scope, theorem="theorem restored", until="structure LayoutOk")
    check_mutation(lean, build, "skip-routed-page",
                   "route p == path", "route p == path + 1",
                   "example : block (fun _ => 0) [(1,2)] 0 = [] := rfl",
                   **scope, theorem="theorem grouped", until="def split")
    check_mutation(lean, build, "drop-first-definition",
                   "(block body bs k)", "(block body (bs.drop 1) k)",
                   """example : ((split (fun _ => some Signatures.via) id [(0,0)] [(0,0)]
  (fun _ => 0) (fun _ => 0) [0]).flatMap (fun p => p.2.code)).length = 0 := rfl""",
                   **scope, theorem="theorem partition", until="def Delivered")


def check_lexical(lean, build):
    scope = dict(module="KioSurface/BackendLexical.lean", namespace="Kio.Backend.Lexical")
    check_mutation(lean, build, "retain-protected-head",
                   "a ∈ heads ∨ a ∈ s.map Prod.fst", "a ∈ heads.drop 1 ∨ a ∈ s.map Prod.fst",
                   "example : choose [1] [] 1 9 = 1 := rfl", **scope,
                   theorem="theorem push", until="theorem bare")
    check_mutation(lean, build, "outer-shadow-wins",
                   "then b else rename x rest", "then (if b = a then b else rename x rest) else rename x rest",
                   "example : rename 1 [(1, 9), (1, 1)] = 1 := rfl", **scope,
                   theorem="theorem bare", until="theorem inserted")
    check_mutation(lean, build, "reuse-occupied-suffix",
                   "!used.contains x", "used.contains x",
                   "example : firstFree [2] [2, 3] = some 2 := rfl",
                   **scope, theorem="theorem reserve", until="inductive Lower")
    check_mutation(lean, build, "initializer-in-inner-scope",
                   "Lower names heads g s init init'", "Lower names heads g ((a, choose heads s a k) :: s) init init'",
                   """example :
  Lower [1] [] [] [(1, 1)] (some (.call (.lam (.bound 0)) (.bound 0)))
    (.call (.lam 9 (.ref 9)) (.ref 9)) :=
  .bind (a := 1) (k := 9) (by decide) (by decide) (by decide)
    (.use (x := 1) (by decide)) (.use (x := 1) (by decide))
example : link [] [1] (.call (.lam 9 (.ref 9)) (.ref 9)) = none := rfl
""", **scope, theorem="theorem program", until="end Kio.Backend.Lexical")


def check_plans(lean, build):
    plans = dict(module="KioSurface/BackendPlans.lean", namespace="Kio.Backend.Plans")
    check_mutation(lean, build, "reuse-on-hash-alone",
                   "(plans[i]?.map identity) = some (identity p)", "(plans[i]?.map identity).isSome",
                   """example :
    intern id [2] [0] (3 : Nat) = ([2], 0) := rfl""",
                   **plans, theorem="theorem fetch ", until="theorem stable ")
    check_mutation(lean, build, "drop-node-from-factory-key",
                   "4294967296 + node", "4294967296 + (node % 128)",
                   """example : key 1 0 = key 1 128 := rfl""",
                   **plans, theorem="theorem unique ", until="abbrev Entry ")
    check_mutation(lean, build, "register-at-wrong-plan",
                   "k = key e.1 e.2.1", "k = key (e.1 + 1) e.2.1",
                   """example :
    register (fun _ => none) (0, 3, true) (key 0 3) = none := rfl""",
                   **plans, theorem="theorem retrieve ", until="theorem divided ")


def check_callbacks(lean, build):
    scope = dict(module="KioSurface/BackendCallbacks.lean", namespace="Kio.Backend.Callbacks",
                 theorem="theorem rules ", until="theorem returned ")
    witness = """def first (X : Type) : Ops Unit X Unit Unit Nat :=
  ⟨fun _ _ => 0, fun a => (a == 0,a), fun _ xs => ret (xs.headD 0)⟩
def test : Interface Unit Unit Unit Unit Unit Nat Nat :=
  ⟨first _, first _, id, (), Eq, fun _ => Eq, Eq, fun a => (a,a), fun a => (a,a)⟩
"""
    check_mutation(lean, build, "callback-receiver-after-argument",
                   "Agree i.heap (related y) (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [b,v])",
                   "Agree i.heap (related y) (i.source.op i.call [a,u]) (i.native.op (i.tag i.call) [v,b])",
                   witness + """example : ¬ related test (.arrow .unit .unit) 1 1 := by
  intro h
  rw [related] at h
  have bad := (h 2 2 rfl () () rfl).2.2
  exact (by decide : (1 : Nat) ≠ 2) bad""", **scope)
    check_mutation(lean, build, "callback-lost-choice-tag",
                   "p.1 = q.1 ∧ (if p.1", "True ∧ (if p.1",
                   witness + """example : related { test with unit := fun _ _ => True }
    (.choice .unit .unit) 0 1 := by
  rw [related]
  exact ⟨trivial,trivial⟩""", **scope)


def check_signatures(lean, build):
    signatures = dict(module="KioSurface/BackendSignatures.lean", namespace="Kio.Backend.Signatures")
    check_mutation(lean, build, "publish-the-parameter-as-the-result",
                   ": Signature := (d.parameters, d.result)", ": Signature := (d.parameters, .param 0)",
                   """example :
    (declare (P := Unit) ⟨[.param 1], .param 1, .read 0⟩).2 = .param 0 := rfl""",
                   **signatures, theorem="theorem published ", until="inductive Action ")
    check_mutation(lean, build, "publish-the-argument-instead-of-the-call",
                   "(tag : P → Q) (d : Export P) : Code Q := emit tag d.value",
                   "(_tag : P → Q) (_d : Export P) : Code Q := .load 0",
                   """example :
    compileBody (P := Unit) id ⟨[], .unit, .apply () .nil⟩ = .load 0 := rfl""",
                   **signatures, theorem="theorem published ", until="inductive Action ")
    check_mutation(lean, build, "reverse-generic-callback-slots",
                   "invoke (.read 0) (.read 1)⟩", "invoke (.read 1) (.read 0)⟩",
                   """example : via.value = invoke (.read 1) (.read 0) := rfl""",
                   **signatures, theorem="theorem applyVia ", until="theorem applyTwice ")
    check_mutation(lean, build, "retain-result-before-specialization",
                   "subst σ sig.2)", "sig.2)",
                   """example :
    (specialize (fun _ => .unit) ([], .param 0)).2 = .param 0 := rfl""",
                   **signatures, theorem="theorem published ", until="inductive Action ")


def check_families(lean, build):
    families = dict(module="KioSurface/BackendFamilies.lean", namespace="Kio.Backend.Families")
    check_mutation(lean, build, "partition-owner-instead-of-key",
                   "part p.1", "part p.2",
                   "example : entries (· == 4) [(3,4)] = [(3,4)] := rfl",
                   **families, theorem="theorem sameBusy ", until="theorem samePick ")
    check_mutation(lean, build, "partition-request-by-id",
                   "fun r => part r.preferred", "fun r => part r.owner",
                   "example : requests (· == 4) [⟨3,4,[],[]⟩] = [] := rfl",
                   **families, theorem="theorem pass ", until="theorem grouped ")
    check_mutation(lean, build, "forget-retirement-in-partition",
                   "⟨e.keep, requests", "⟨fun _ => true, requests",
                   """example :
    replay (fun _ _ => true) [(4,3)]
      [restrict (· == 4) ⟨fun _ => false, []⟩] = some [(4,3)] := rfl""",
                   **families, theorem="theorem history ", until="end Kio.Backend.Families")


def check_compact(lean, build):
    data = dict(module="KioSurface/BackendBounded.lean", namespace="Kio.Backend.Bounded")
    check_mutation(lean, build, "drop-compact-initial",
                   "min cap (28 * suffixes)", "min cap (27 * suffixes)",
                   "example : compact 100 1 0 27 = none := rfl",
                   **data, theorem="theorem enumerate ", until="theorem assignedCompact ")
    check_mutation(lean, build, "reuse-compact-digit",
                   "i % 38 :: digits n (i / 38)", "i % 38 :: digits n i",
                   "example : digits 2 1 = [1, 1] := rfl",
                   **data, theorem="private theorem places ", until="theorem enumerate ")


def check_sites(lean, build):
    data = dict(module="KioSurface/BackendDomains.lean",
                namespace="Kio.Backend.Typed.Packets")
    check_mutation(lean, build, "merge-member-kinds",
                   "| .projector t m => [3,t,m]", "| .projector t m => [2,t,m]",
                   """example : siteKey ([0], .ctor 1 2) = siteKey ([0], .projector 1 2) := rfl""",
                   **data, theorem="theorem identity ", until="abbrev Entry ")
    check_mutation(lean, build, "wrong-checked-result",
                   "some (stages.flatMap domains, result)",
                   "some (stages.flatMap domains, result + 1)",
                   """example :
    readSite (V := Nat) [(([], .host 0), some ([], 3))] ([], .host 0) =
      some ([], 4) := rfl""",
                   **data, theorem="theorem lookupSite ", until="theorem checkedSite ")


def check_history(lean, build):
    data = dict(module="KioSurface/BackendHistory.lean", namespace="Kio.Backend.History")
    check_mutation(lean, build, "retain-renewed-owner",
                   "!g.renewed.contains p.2", "true",
                   """example : survivors ⟨[⟨2,0,[],[]⟩], [2]⟩ [(1,2)] = [(1,2)] := rfl""",
                   **data, theorem="theorem retained ", until="theorem request ")
    check_mutation(lean, build, "retain-illegal-key",
                   "!r.excluded.contains p.1", "true",
                   """example : survivors ⟨[⟨2,0,[],[1]⟩], []⟩ [(1,2)] = [(1,2)] := rfl""",
                   **data, theorem="theorem retained ", until="theorem request ")
    check_mutation(lean, build, "reserve-withdrawn-name",
                   "allocate o (survivors g env) (incoming g env)",
                   "allocate o env (incoming g env)",
                   """example :
    let a : Generation := ⟨[⟨1,0,[],[]⟩], []⟩
    let b : Generation := ⟨[⟨2,0,[],[]⟩], []⟩
    run (fun _ _ => true) [] [a,b] = none := rfl""",
                   **data, theorem="theorem inventory ", until="theorem allocated ")
    check_mutation(lean, build, "forget-name-exhaustion",
                   "  allocate o (survivors g env) (incoming g env)",
                   "  ((allocate o (survivors g env) (incoming g env)).1, ([] : List Request))",
                   """example :
    let g : Generation := ⟨[⟨2,0,[],[0]⟩], []⟩
    run (fun _ _ => true) [] [g] = some [] := rfl""",
                   **data, theorem="theorem inventory ", until="theorem allocated ")
    check_mutation(lean, build, "skip-replacement",
                   "let saved := survivors g env\n  g.active.filter",
                   "let saved := env\n  g.active.filter",
                   """example : incoming ⟨[⟨2,0,[],[1]⟩], []⟩ [(1,2)] = [] := rfl""",
                   **data, theorem="theorem request ", until="private theorem owners ")
    check_mutation(lean, build, "history-ignores-last-removal",
                   "(k,n) ∈ env → ∀ g ∈ changes,", "(k,n) ∈ env → ∀ g ∈ changes.dropLast,",
                   """example :
    continuous [(1,2)] [⟨[⟨3,1,[],[]⟩], []⟩] 2 ∧
    run (fun _ _ => true) [(1,2)] [⟨[⟨3,1,[],[]⟩], []⟩] = some [(1,3)] ∧
    link [(1,3)] [] (.ref 1) = some (.global 3) := by
  exact ⟨by simp [continuous], rfl, rfl⟩""",
                   **data, theorem="theorem client ", until="theorem available_name ")


def check_package(lean, build):
    package = dict(module="KioSurface/BackendPackage.lean", namespace="Kio.Backend.Package")
    check_mutation(lean, build, "confuse-key-with-owner",
                   "(table p.2).map", "(table p.1).map",
                   "example : render some id [(3,8)] = [(3,3)] := rfl",
                   **package, theorem="theorem retrieve ", until="theorem pair ")
    check_mutation(lean, build, "exchange-public-domain-and-result",
                   "Shape.arrow d.input d.output", "Shape.arrow d.output d.input",
                   """example :
    declare ⟨_,_,first⟩ = .arrow (.param 0) (.pair (.param 0) (.param 1)) := rfl""",
                   **package, theorem="theorem checked ", until="theorem retained ")
    check_mutation(lean, build, "return-wrong-export-slot",
                   "(d : Export) := lower d.body", "(_d : Export) := Code.snd .env",
                   "example : compileBody ⟨_,_,first⟩ = .snd .env := rfl",
                   **package, theorem="theorem checked ", until="theorem retained ")


def check_files(lean, build):
    files = dict(module="KioSurface/BackendFiles.lean", namespace="Kio.Backend.Files")
    check_mutation(lean, build, "filename-unframed",
                   "x.length :: (x ++ tail)", "x ++ tail",
                   "example : field [70] [69] = field [] [70, 69] := rfl",
                   **files, theorem="theorem cut ", until="inductive Tree ")
    check_mutation(lean, build, "directory-unterminated",
                   "| .endDir, tail => 69 :: tail", "| .endDir, tail => tail",
                   "example : wire (.dir [65] (.file [66] [] .endDir) .endDir) [] = "
                   "wire (.dir [65] .endDir (.file [66] [] .endDir)) [] := rfl",
                   **files, theorem="theorem splitTree ", until="abbrev Writes ")
    check_mutation(lean, build, "write-to-wrong-file",
                   "entries.foldl (fun old file => if file.1 = key then",
                   "entries.foldl (fun old file => if file.1 + 1 = key then",
                   "example : writeAll [(0,[1])] 1 = some [1] := rfl",
                   **files, theorem="theorem written ", until="theorem schedule ")


def check_loops(lean, build):
    loop = dict(module="KioSurface/Loop.lean", namespace="Kio.Surface.Loop")
    one = dict(**loop, theorem="theorem one", until="def observe")
    example = """private def p : Program Nat Nat Nat Nat :=
  ⟨fun q => (q, .give q), fun f v => f+v⟩
"""
    check_mutation(lean, build, "loop-lose-resume",
                   "fun v => .yield (.inl (.later fun _ => (p.resume f v, k)))",
                   "fun v => let _ := p.resume f v; k v",
                   example + """example : finish (turn p (lower p (.member 1 [2]))).2 = .inr 1 := rfl
""", **one)
    check_mutation(lean, build, "loop-grow-stack",
                   "| .give v => .enter fun _ => k v",
                   "| .give v => .enter fun _ => .enter fun _ => k v",
                   example + """example : let s := lower p (.resume 2 1 [])
          kind s + depth (turn p s).2 = 3 := rfl
""", **one)
    check_mutation(lean, build, "loop-hold-driver",
                   "max used peak", "used + peak",
                   example + """example : (drive p 2 (lower p (.member 1 [2]))).2.2 = 3 := rfl
""", **loop, theorem="theorem prefixSafe", until="inductive Activity")
    check_mutation(lean, build, "loop-miss-wait",
                   "| .wait a => peak p (base + 1) a", "| .wait a => peak p base a",
                   example + """example : peak p 0 (.wait (.run 0 (.member 0 []))) = 0 := rfl
""", **loop, theorem="theorem nesting", until="end Kio.Surface.Loop")


def check_booleans(lean, build):
    branch = dict(module="KioSurface/BackendBoolean.lean", namespace="Kio.Backend.Boolean")
    check_mutation(lean, build, "if-factory-order",
                   "prepare l fun yes =>\n      prepare r fun no =>",
                   "prepare r fun no =>\n      prepare l fun yes =>",
                   """private def factory (n : Nat) : Handler Unit Nat Nat :=
  .compute fun s => ⟨[n], s, .ok (ret n)⟩
example : (recovered (fun _ => ret true) (.ready ()) (factory 1) (factory 2) ()).trace = [2,1] := rfl
""", **branch, theorem="theorem order", until="def short")
    check_mutation(lean, build, "if-invoke-wrong-arm",
                   "| false => no", "| false => if false then no else yes",
                   """example : (branch (σ := Unit) (E := Nat) (ret false) (ret 1) (ret 2) ()).answer =
  .ok 1 := rfl
""", **branch, theorem="theorem order", until="def short")
    check_mutation(lean, build, "logic-invoke-skipped-arm",
                   "if on then branch (read v) run (ret v)", "if on then branch (read v) run run",
                   """example : (short (σ := Unit) (E := Nat) true (fun _ => ret false)
  (.ready 17) (.ready (ret 18)) ()).answer = .ok 18 := rfl
""", **branch, theorem="theorem retains", until="theorem literal")
    check_mutation(lean, build, "logic-reread-left",
                   "else branch (read v) (ret v) run", "else branch (read v) (produce left) run",
                   """example : (short (E := Nat) false (fun _ => ret true)
  (.compute fun n => ⟨[n], n+1, .ok n⟩) (.ready (ret 3)) 0).answer = .ok 1 := rfl
""", **branch, theorem="theorem retains", until="theorem literal")
    check_mutation(lean, build, "logic-spurious-reuse",
                   "| _, .saved | _, .low => .conj", "| _, .saved | _, .low | _, .other => .conj",
                   """example : (native (σ := Unit) (E := Nat) (classify .low .other) false
  (ret false) (ret true) ()).answer = .ok false := rfl
""", **branch, theorem="theorem operators", until="end Kio.Backend.Boolean")
    check_mutation(lean, build, "logic-lost-effect",
                   "| .disj => if b then ret true else no", "| .disj => if b then ret true else ret false",
                   """example : (native (σ := Unit) (E := Nat) (classify .high .other) false
  (ret true) (fun s => ⟨[1], s, .ok false⟩) ()).trace = [] := rfl
""", **branch, theorem="theorem operators", until="end Kio.Backend.Boolean")


def check_receivers(lean, build):
    rx = dict(module="KioSurface/BackendReceivers.lean", namespace="Kio.Backend.Receivers")
    check_mutation(lean, build, "disjoint-unrestricted",
                   "a.nominal.isNone || b.nominal.isNone ||", "a.nominal.isNone && b.nominal.isNone ||",
                   """example : compete ⟨⟨2, false⟩, none⟩ ⟨⟨2, false⟩, some 4⟩ = false := rfl""",
                   **rx, theorem="theorem shared", until="theorem stable")
    check_mutation(lean, build, "disjoint-siblings",
                   "!a.left && decide", "a.left && decide",
                   """example : ancestor ⟨0, true⟩ ⟨1, false⟩ = true := rfl""",
                   **rx, theorem="theorem outside", until="theorem free")
    check_mutation(lean, build, "getter-overshoot",
                   "hops (p.rights - 1)", "hops p.rights",
                   """example : rendered (.product .other .other) (locate 1 2) = none := by\n  simp [rendered, locate, rights, along, show hops 1 = [1] from by rw [hops]; decide +kernel]""",
                   **rx, theorem="theorem getter", until="def row")
    check_mutation(lean, build, "split-last-product",
                   "decide (i + 1 < arity)", "decide (i < arity)",
                   """example : locate 1 2 = ⟨1, true⟩ := rfl""",
                   **rx, theorem="theorem slot", until="theorem projected")


def check_branches(lean, build):
    branches = dict(module="KioSurface/BackendBranches.lean", namespace="Kio.Backend.Branches")
    check_mutation(lean, build, "skip-matching-label",
                   "if tag = r.label then", "if tag ≠ r.label then",
                   "example : jump 0 (number 0 [⟨7,8⟩]) = none := rfl",
                   **branches, theorem="theorem label", until="inductive Program")
    check_mutation(lean, build, "wrong-decoder-bound",
                   "decide (n = bs.length + 1 ∧ rows", "decide (n = bs.length ∧ rows",
                   """example : accepts [⟨1,2⟩] ⟨3,4⟩
    (.table 1 (number 0 [⟨1,2⟩, ⟨3,4⟩])) = true := rfl""",
                   **branches, theorem="theorem sound", until="end Kio.Backend.Branches")
    check_mutation(lean, build, "reverse-wire-arms",
                   "decide (rows = bs ++ [last])", "decide (rows = [last] ++ bs)",
                   """example : accepts [⟨1,2⟩] ⟨3,4⟩ (.vector [⟨3,4⟩, ⟨1,2⟩]) = true := rfl""",
                   **branches, theorem="theorem sound", until="end Kio.Backend.Branches")
    check_mutation(lean, build, "wrong-terminal-slot",
                   "final = last)", "final.binder = last.binder)",
                   """example : accepts [⟨1,2⟩] ⟨3,4⟩ (.binary [⟨1,2⟩] ⟨3,5⟩) = true := rfl""",
                   **branches, theorem="theorem sound", until="end Kio.Backend.Branches")


def check_interaction(lean, build):
    at = dict(module="KioSurface/BackendInteraction.lean", namespace="Kio.Backend.Interaction")
    loop = dict(**at, theorem="theorem replay ", until="private theorem response ")
    check_mutation(lean, build, "ignore-surplus-replies",
                   ".returned v, [] => some ([], some (quoteV v))",
                   ".returned v, _ => some ([], some (quoteV v))",
                   """example :
    let call := Work.call (.loaded (.host 1 0)) (.loaded .unit)
    run 2 call [.unit, .host 2 0] = some ([(.var 1, .unit)], some .unit) := rfl""",
                   **at, theorem="theorem surplus ", until="theorem withhold ")
    check_mutation(lean, build, "erase-host-advances",
                   """.request i d x back, r :: rs => do
        let (tail, out) ← run n (back r) rs
        return ((ref i d, quoteV x)""",
                   """.request i _ x back, r :: rs => do
        let (tail, out) ← run n (back r) rs
        return ((ref i 0, quoteV x)""",
                   """example :
    run 2 (.call (.loaded (.host 1 2)) (.loaded .unit)) [.unit] =
      some ([(.var 1, .unit)], some .unit) := rfl""", **loop)
    check_mutation(lean, build, "substitute-unit-for-reply",
                   "r :: rs => do\n        let (tail, out) ← run n (back r) rs",
                   "_ :: rs => do\n        let (tail, out) ← run n (back .unit) rs",
                   """example :
    run 2 (.call (.loaded (.host 0 0)) (.loaded .unit)) [.host 1 0] =
      some ([(.var 0, .unit)], some .unit) := rfl""", **loop)
    check_mutation(lean, build, "reverse-host-observations",
                   "return ((ref i d, quoteV x) :: tail, out)",
                   "return (tail ++ [(ref i d, quoteV x)], out)",
                   """example :
    let touch := fun i => Work.call (.loaded (.host i 0)) (.loaded .unit)
    run 3 (.pair (touch 1) (touch 2)) [.unit, .unit] =
      some ([(.var 2, .unit), (.var 1, .unit)], some (.pair .unit .unit)) := rfl""", **loop)
    check_mutation(lean, build, "swallow-pending-call",
                   ".request i d x _, [] => some ([(ref i d, quoteV x)], none)",
                   ".request _ _ _ _, [] => some ([], some .unit)",
                   """example :
    run 1 (.call (.loaded (.host 0 0)) (.loaded .unit)) [] =
      some ([], some .unit) := rfl""", **loop)
    check_mutation(lean, build, "omit-client-relocation",
                   "locate needs (available ys us)", "locate needs needs",
                   """example :
    let t := Ty.binary .arrow .unit .unit
    let w := client [(0,t), (1,t)] [] [(1,t)] (.app (.var 0) .unit)
    run 2 w [.unit] = some ([(.var 0, .unit)], some .unit) := rfl""",
                   **at, theorem="theorem linked ", until="theorem preserve ")
    check_mutation(lean, build, "discard-external-bindings",
                   "(assemble ys us).foldl install ops",
                   "(let _ := ops; (assemble ys us).foldl install Code.var)",
                   """example :
    let t := Ty.binary .arrow .unit .unit
    let u : UnitPlan :=
      ⟨[(10,t), (11,t)], [(12, ⟨t, .lam .unit (.app (.var 2) (.var 0))⟩)]⟩
    let ops := Normalization.Expr.cons (Code.var 5) Code.var
    let w := bind ops [(20,t), (10,t), (11,t)] [u] [(12,t)] (.app (.var 0) .unit)
    run 2 w [] = some ([(.var 2, .unit)], none) := rfl""",
                   **at, theorem="theorem preserve ", until="theorem moreImports ")
    check_mutation(lean, build, "select-host-by-slot",
                   "| some p => ops p.1", "| some _ => ops i",
                   """example :
    let t := Ty.binary .arrow .unit .unit
    let slots : Layout := [(11,t), (10,t)]
    let work := bind (supply Code.var slots) slots [] [(10,t)] (.app (.var 0) .unit)
    run 1 work [] = some ([(.var 1, .unit)], none) := rfl""",
                   **at, theorem="theorem stable ", until="theorem byName ")
    check_mutation(lean, build, "offset-all-host-identities",
                   "| some p => ops p.1", "| some p => ops (p.1 + 1)",
                   """example :
    let t := Ty.all .star (.binary .arrow .unit .unit)
    let use := Term.app (.tapp (.var 0) .unit) .unit
    let work := fun xs => bind (supply Code.var xs) xs [] [(10,t)] use
    let bad := some ([(.force (.var 11), Code.unit)], none)
    run 1 (work [(10,t), (11,t)]) [] = bad ∧ run 1 (work [(11,t), (10,t)]) [] = bad :=
  ⟨rfl, rfl⟩""",
                   **at, theorem="theorem importedCall ", until="theorem interaction ")


def check_closures(lean, build):
    cl = dict(module="KioSurface/BackendClosures.lean", namespace="Kio.Backend.Closures")
    check_mutation(lean, build, "closure-rebind-host",
                   "(.closure b env)", "(.closure b (fun _ => .host 0 0))",
                   """example :
  readback (prepare (fun _ => .host 4 0) (.lam (.var 1))) = .lam (.var 1) := rfl""",
                   **cl, theorem="theorem lexical", until="theorem bind_saved")
    check_mutation(lean, build, "closure-skip-argument",
                   ", v => .next (prepare (extend v saved) b)", ", _ => .next (prepare saved b)",
                   """example : call (.closure (.var 0) (fun _ => .host 4 0)) .unit =
  .next (.loaded (.host 4 0)) := rfl""",
                   **cl, theorem="theorem invoke_saved", until="theorem advance_saved")
    check_mutation(lean, build, "closure-invent-value-slot",
                   "| .poly b saved => .next (prepare saved b)",
                   "| .poly b saved => .next (prepare (extend .unit saved) b)",
                   """example : advanceStage (.poly (.var 0) (fun _ => .host 4 0)) =
  .next (.loaded .unit) := rfl""",
                   **cl, theorem="theorem advance_saved", until="theorem step")
    check_mutation(lean, build, "closure-abandon-caller",
                   "frame (restart v)", "restart v",
                   """example : waitFor .advance Action.returned (.request 1 0 .unit Work.loaded) =
  .request 1 0 .unit Work.loaded := rfl""",
                   **cl, theorem="theorem frame", until="theorem invoke_saved")
    check_mutation(lean, build, "relay-calls-itself",
                   "(extend (delivery i) (fun _ => f))",
                   "(extend (delivery i) (extend (source i) (fun _ => f)))",
                   """example : quoteV (relay 1 (source 0)) = quoteV (relay 1 (source 1)) := rfl
end Relay""",
                   **cl, theorem="theorem saved", until="def capture")


def check_machine(lean, build):
    machine = dict(module="KioSurface/BackendMachine.lean", namespace="Kio.Backend.Machine")
    staging = dict(module="KioSurface/BackendMachine.lean", namespace="Kio.Backend.Machine.Staging")
    check_mutation(lean, build, "skip-leading-advance",
                   "| n+1, f => .force (advanceBy n f)", "| n+1, f => advanceBy n f",
                   "example : call 1 1 .unit .unit = .app (.delay (.lam .unit)) .unit := rfl",
                   **staging, theorem="theorem consume ", until="theorem next ")
    check_mutation(lean, build, "skip-leading-delay",
                   "| n+1, body => .delay (closeOver n body)", "| n+1, body => closeOver n body",
                   "example : call 1 1 .unit .unit = .app (.force (.lam .unit)) .unit := rfl",
                   **staging, theorem="theorem consume ", until="theorem next ")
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
    check_linkage(exe, Path(workspace))
    check_unfolding(exe, Path(workspace))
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
    check_mutation(exe, Path(workspace), "escape-in-ordinary-alphabet",
                   "then tag :: exact full", "then (tag + 32) :: exact full",
                   "example : keyed 75 id [97] [97] true = keyed 75 id [107,97] [107,97] false := rfl",
                   **spelling, theorem="private theorem origin ", until="theorem member ")
    check_mutation(exe, Path(workspace), "drop-readable-module-boundaries",
                   "keyed 75 exact ([95].intercalate ys)", "keyed 75 exact (ys.flatten)",
                   """example : moduleKey id [[97,98],[99]] [[97,98],[99]] =
    moduleKey id [[97],[98,99]] [[97],[98,99]] := rfl""",
                   **spelling, theorem="theorem modules ", until="end Kio.Backend.Spelling")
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
""", **refs, theorem="theorem resolves_used", until="theorem resolves (")
    check_mutation(exe, Path(workspace), "reference-stops-one-level-early",
                   "=> .bound (i + 1)", "=> .bound i",
                   """example : lookup [] 19 [23, 19] = some (.bound 0) := rfl
""", **refs, theorem="theorem inner", until="def Scoped")
    check_mutation(exe, Path(workspace), "reference-wrong-owner",
                   "(key, owner) ∈ env → Emit", "(key, owner + 1) ∈ env → Emit",
                   """example : Emit [(0, 17)] [] (.global 16) (.ref 0) ∧
    link [(0, 17)] [] (.ref 0) = some (.global 17) :=
    ⟨.global (by decide), rfl⟩
""", **refs, theorem="theorem resolves_used", until="theorem resolves (")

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
    check_saved(exe, Path(workspace))
    check_repl(exe, Path(workspace))
    check_nominal_key(exe, Path(workspace))
    check_formation(exe, Path(workspace))
    check_package_calls(exe, Path(workspace))
    check_returned_binders(exe, Path(workspace))
    check_propagation(exe, Path(workspace))
    check_recovery(exe, Path(workspace))
    check_purity(exe, Path(workspace))
    check_backend(exe, Path(workspace))
    check_returned_stage(exe, Path(workspace))
    check_machine(exe, Path(workspace))
    check_closures(exe, Path(workspace))
    check_interaction(exe, Path(workspace))
    check_branches(exe, Path(workspace))
    check_receivers(exe, Path(workspace))
    check_booleans(exe, Path(workspace))
    check_goal_union(exe, Path(workspace))
    check_body(exe, Path(workspace))
    check_growth(exe, Path(workspace))
    check_family_arguments(exe, Path(workspace))
    check_payloads(exe, Path(workspace))
    check_installation(exe, Path(workspace))
    check_components(exe, Path(workspace))
    check_providers(exe, Path(workspace))
    check_modules(exe, Path(workspace))
    check_splice(exe, Path(workspace))
    check_alias_relocation(exe, Path(workspace))
    check_alias_members(exe, Path(workspace))
    check_opening(exe, Path(workspace))
    check_resumption(exe, Path(workspace))
    check_goal_work(exe, Path(workspace))
    check_goal_commits(exe, Path(workspace))
    check_zonk(exe, Path(workspace))
    check_goal_occurs(exe, Path(workspace))
    check_numbers(exe, Path(workspace))
    check_discharge(exe, Path(workspace))
    check_replay(exe, Path(workspace))
    check_backend_opening(exe, Path(workspace))
    check_delivery(exe, Path(workspace))
    check_lexical(exe, Path(workspace))
    check_plans(exe, Path(workspace))
    check_callbacks(exe, Path(workspace))
    check_signatures(exe, Path(workspace))
    check_families(exe, Path(workspace))
    check_compact(exe, Path(workspace))
    check_sites(exe, Path(workspace))
    check_history(exe, Path(workspace))
    check_package(exe, Path(workspace))
    check_files(exe, Path(workspace))
    check_loops(exe, Path(workspace))
    check_projections(exe, Path(workspace))
    check_carrier(exe, Path(workspace))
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

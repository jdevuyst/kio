/- Bounded instance of E-LetPatternCheck / E-LetSynth and
   E-FnCheck / E-FnSynth (specs/formal/elaboration.md §§4, 6).
   Both identities have distinct, fixed nominal carriers. A written type in
   this domain is always the correct and fully concrete one. -/
namespace PatternLet

inductive Leaf where
  | omitted | hole | concrete
  deriving DecidableEq

structure Row where
  leftLeaf : Leaf
  rightLeaf : Leaf
  leftParamTyped : Bool
  rightParamTyped : Bool
  deriving DecidableEq

/-- The pattern yields an expected product exactly when both leaves are
    concrete. Each lambda reads its parameter type from that product. -/
inductive CompletePattern : Leaf → Leaf → Prop where
  | typed : CompletePattern .concrete .concrete

/-- Without an expected product, each identity must synthesize its own
    arrow. Its parameter annotation fixes the type of the body variable. -/
inductive SynthesizesPair : Bool → Bool → Prop where
  | annotated : SynthesizesPair true true

inductive Admitted : Row → Prop where
  | check {r : Row} (h : CompletePattern r.leftLeaf r.rightLeaf) : Admitted r
  | synth {r : Row} (h : SynthesizesPair r.leftParamTyped r.rightParamTyped) : Admitted r

def admit (r : Row) : Bool :=
  (decide (r.leftLeaf = .concrete) && decide (r.rightLeaf = .concrete)) ||
    (r.leftParamTyped && r.rightParamTyped)

theorem admit_iff (r : Row) : admit r = true ↔ Admitted r := by
  rcases r with ⟨left, right, x, y⟩
  constructor
  · intro h
    simp only [admit, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at h
    rcases h with ⟨hl, hr⟩ | ⟨hx, hy⟩
    · cases hl
      cases hr
      exact .check .typed
    · cases hx
      cases hy
      exact .synth .annotated
  · intro h
    cases h with
    | check h => cases h; simp [admit]
    | synth h => cases h; simp [admit]

private def leaves := [Leaf.omitted, .hole, .concrete]
private def flags := [false, true]

private theorem leaf_mem (l : Leaf) : l ∈ leaves := by cases l <;> decide
private theorem flag_mem (b : Bool) : b ∈ flags := by cases b <;> decide

def rows : List Row :=
  leaves.flatMap fun l => leaves.flatMap fun r =>
    flags.flatMap fun x => flags.map fun y => ⟨l, r, x, y⟩

theorem rows_complete (r : Row) : r ∈ rows := by
  rcases r with ⟨l, r, x, y⟩
  simp only [rows, List.mem_flatMap, List.mem_map]
  exact ⟨l, leaf_mem _, r, leaf_mem _, x, flag_mem _, y, flag_mem _, rfl⟩

theorem rows_unique : rows.Nodup := by decide

theorem row_counts : rows.length = 36 ∧ (rows.filter admit).length = 12 := by decide

private def leafName : Leaf → String
  | .omitted => "omitted"
  | .hole => "hole"
  | .concrete => "concrete"

private def paramName (typed : Bool) := if typed then "typed" else "bare"

private def name (r : Row) : String :=
  String.intercalate "-" [leafName r.leftLeaf, leafName r.rightLeaf,
    paramName r.leftParamTyped, paramName r.rightParamTyped]

private def leafText (leaf : Leaf) (binder carrier : String) : String :=
  binder ++ match leaf with
  | .omitted => ""
  | .hole => ": _"
  | .concrete => s!": {carrier} -> {carrier}"

private def paramText (typed : Bool) (binder carrier : String) : String :=
  binder ++ if typed then s!": {carrier}" else ""

private def source (r : Row) : String :=
  let left := leafText r.leftLeaf "f" "Left"
  let right := leafText r.rightLeaf "g" "Right"
  let x := paramText r.leftParamTyped "x" "Left"
  let y := paramText r.rightParamTyped "y" "Right"
  String.intercalate "\n" ["mod api;", "type { Left: . }", "type { Right: . }",
    "fn probe(a: Left, b: Right) -> Left & Right {",
    s!"  let .({left}, {right}) = (.({x})" ++ " { x }, " ++
      s!".({y})" ++ " { y });",
    "  (f(a), g(b))", "}", "equiv preserves_pair(a: Left, _other: Left, b: Right) {",
    "  probe(a, b);", "  (a, b)", "}", ""]

def emit (r : Row) (root : System.FilePath) : IO Unit := do
  let dir := root / name r
  if ← dir.pathExists then throw (IO.userError s!"duplicate case: {dir}")
  IO.FS.createDirAll (dir / "src")
  IO.FS.writeFile (dir / "src" / "api.kio") (source r)
  IO.FS.writeFile (dir / "probe.pkg.kio")
    "pkg probe;\nbridge { api }\nbuild { target kio-prime { out \"image/\" } }\n"
  IO.FS.writeFile (dir / "expected.exit") (if admit r then "0\n" else "14\n")

end PatternLet

#print axioms PatternLet.admit_iff
#print axioms PatternLet.rows_complete
#print axioms PatternLet.rows_unique
#print axioms PatternLet.row_counts

def main (args : List String) : IO Unit := do
  let [dir] := args | throw (IO.userError "expected a case output directory")
  for row in PatternLet.rows do
    PatternLet.emit row (System.FilePath.mk dir)

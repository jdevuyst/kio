"""Compare the production goal union and first-write undo log with Lean."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def solver(src):
    code = "#[derive(Clone, Copy, PartialEq, Eq, Debug)]\n"
    code += definition(src, "pub(crate) enum GoalSolutionPolicy {")
    code += definition(src, "impl GoalSolutionPolicy {")
    code += "impl GoalDelta {\n"
    for operation in ("begin_equation", "write_solution", "write_policy_meet", "finish_equation"):
        code += method(src, f"fn {operation}(")
    code += "}\nimpl Store {\n"
    code += method(src, "fn orient_goal_pair(")
    # The suffix checks already solved heads for an inadmissible scheme.
    # These comparisons use two open representatives, with no concrete type.
    meet = method(src, "fn meet_goal_policies(")
    prefix, check = meet.split("        for goal in [left, right] {")
    if "self.require_solution_policy(goal, &zonked, Some(delta), span)?" not in check:
        sys.exit("review policy enforcement after a goal union")
    return code + prefix + "        Ok(())\n    }\n}\n"


if __name__ == "__main__":
    source = Path(__file__).resolve().parents[3] / "kio-rs/src/pass/typecheck_core/goals.rs"
    table, build = map(Path, sys.argv[1:])
    compare(table, build, "goal_union", "solver.rs", solver(source.read_text(encoding="utf-8")),
            flags=("-O",))

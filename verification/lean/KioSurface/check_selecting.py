"""Compare the expected-result scheduling branch with the Lean decisions."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def between(text, left, right):
    if text.count(left) != 1 or text.count(right) != 1:
        sys.exit(f"review selection from {left} to {right}")
    return text[text.index(left):text.index(right)]


def extract(apply, types):
    walks = "".join(definition(types, key) for key in (
        "pub fn type_contains_infer<P>", "fn type_tree_contains<P:",
        "pub(crate) fn type_contains_goal<P>"))
    poll = method(apply, "fn poll_selecting_call(")
    guard = between(poll, "if selecting.next_candidate == 0",
                    "let result = selecting.call.result_type(frontier.goal_owner());")
    policy = between(poll, "let constrain_before_operands = match head",
                     "let span = selecting.call.call_site;")
    # The harness supplies the already unfolded result and expectation.
    # Keep the actual forall filter and both production tree traversals.
    forall = definition(apply, "fn expected_forall_type<'m>(")
    tail = "Ok(matches!(head, Type::Forall { .. }).then_some(head))"
    if not forall.endswith(tail + "\n}\n"):
        sys.exit("review expected_forall_type after unfolding")
    if policy.strip().splitlines()[-1].strip() != "if constrain_before_operands {":
        sys.exit("review the expected equation handoff")
    return walks + """
mod call {
    use super::*;
    fn expected_forall_type(_: (), expected: &Ty, _: (), _: ()) -> Result<Option<Ty>, ()> {
        use crate::ast::Type;
        let head = expected.clone();
        """ + tail + """
    }
    pub fn decide(selecting: &Selecting, head: &Ty, expected: &Option<Ty>) -> Result<bool, ()> {
        let (frontier, tcx) = ((), ());
        """ + guard + policy + """
                return Ok(true);
            }
        }
        Ok(false)
    }
}
"""


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/pass/typecheck_core"
    body = extract((src / "apply.rs").read_text(encoding="utf-8"),
                   (src / "types.rs").read_text(encoding="utf-8"))
    compare(table, work, "selecting", "branch.rs", body)
    print("Lean and Rust agree on 49,152 result-context decisions.")


if __name__ == "__main__":
    main()

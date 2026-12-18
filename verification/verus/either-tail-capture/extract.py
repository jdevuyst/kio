"""Render proof functions from the production structural recovery statements."""
from pathlib import Path
import re
import sys

subject = Path(__file__).resolve().parent
repo = subject.parents[2]
source = Path(sys.argv[1]).read_text() if len(sys.argv) > 1 else (
    repo / "kio-rs/src/pass/structural_recovery.rs"
).read_text()
template = (subject / "guard.rs").read_text()


def exactly(pattern, code, label):
    matches = re.findall(pattern, code, re.MULTILINE | re.DOTALL)
    if len(matches) != 1:
        raise SystemExit(f"cannot identify one production {label}")
    return matches[0]


scan = exactly(
    r"impl<'expr> EitherTailCaptureScan<'expr, '_> \{\n(.*?)^\}",
    source, "scanner",
)
pieces = {
    "PATH": exactly(r"^            Expr::Path [^\n]* => \{\n(.*?)^            \}", scan, "path arm"),
    "FUNCTION": exactly(r"^                \} else \{\n(.*?)^                \}\n^            \}", scan, "ordinary function arm"),
    "LET": exactly(r"^            Expr::Let \{.*?^            \} => \{\n(.*?)^            \}", scan, "let arm"),
    "SEQUENCE": exactly(r"^            Expr::Seq [^\n]* => \{\n(.*?)^            \}", scan, "sequence arm"),
    "CANDIDATE": exactly(r"\bimmediate_either_continuation\(expr\) \{\n(.*?)^                \} else \{", scan, "candidate branch"),
}
pieces["CALLEE"], pieces["ARGUMENT"] = exactly(
    r"^            Expr::Call [^\n]* => \{\n^                ([^\n]+)\n"
    r"^                for arg in args \{\n(.*?)^                \}\n^            \}",
    scan, "call traversal",
)
pieces["QUERY"] = exactly(
    r"^    fn either_tail_is_captured\(.*?\{\n(.*?)^    \}", source, "memo query",
)
chain = exactly(
    r"^fn either_chain_args<'a>\(\n.*?^\) -> Option<[^\n]*\{\n(.*?)^\}",
    source, "continuation packet",
)
first, second = exactly(
    r"^    Some\(\((value_arg\(values, \d+\))\?, (value_arg\(values, \d+\))\?\)\)\n\Z",
    chain, "continuation handler slots",
)
pieces["HANDLER_ARGS"] = (
    f"if let Some(first) = {first} {{\n"
    f"    if let Some(second) = {second} {{\n"
    "        return Some((first, second));\n    }\n}\nNone"
)
predicate, forwarded = exactly(
    r"^fn immediate_either_continuation\(.*?^    let \(param, body\) = as_unary_fn\(handler\)\?;\n"
    r"^    let \(left, right\) = either_chain_args\(body, param\)\?;\n"
    r"^    \(([^\n]+)\)\n^        \.then_some\((\([^\n]+\))\)\n^\}",
    source, "immediate-handler forwarding",
)
# admitted_packet projects the shape and binder checks before slot selection.
pieces["IMMEDIATE"] = (
    "if let Some((param, values)) = admitted_packet(node) {\n"
    "    if let Some((left, right)) = either_handler_args(values) {\n"
    f"        if {predicate} {{ return Some({forwarded}); }}\n"
    "    }\n}\nNone"
)
guard_shape, guard_type, guard_capture = exactly(
    r"^        if let Some\(\(_, inner_fl, inner_fr\)\) = (immediate_either_continuation\(fr\))"
    r"\n^            && let (Type::Sum \{.*?\} = right_ty)"
    r"(?:\n^            && ([^\n]*))?\n^        \{",
    source, "flattening selector",
)
pieces["GUARD"] = (
    "if let Some(_) = " + guard_shape + " {\n"
    "    if let " + " ".join(guard_type.split()) + " {\n"
    "        return " + (guard_capture or "true") + ";\n"
    "    }\n"
    "}\n"
    "false"
)
collector = exactly(
    r"^    fn collect_either_arms\(\n.*?^    \) \{\n(.*?)^    \}",
    source, "arm collector",
)
prefix, descend, terminal = exactly(
    r"\A(.*?)^        if let Some\(\(_, inner_fl, inner_fr\)\) = .*?^        \{\n"
    r"(.*?)^        \} else \{\n(.*?)^        \}\n\Z",
    collector, "arm collector branches",
)
# Lower the let chain without rewriting the arm construction, push, or
# recursive operands. The early return skips the terminal arm on descent.
pieces["COLLECT_ARMS"] = (
    prefix
    + f"if let Some((_, inner_fl, inner_fr)) = {guard_shape} {{\n"
    + f"    if let {' '.join(guard_type.split())} {{\n"
    + f"        if {guard_capture or 'true'} {{\n"
    + descend
    + "            return;\n        }\n    }\n}\n"
    + terminal
)
# Project the recursive calls to their operands and the ambient local stack.
# Keep binder and operand identities, omitting only non-executable fields.
arm = exactly(
    r"^    fn arm_from_handler\(\n.*?^    \) -> EnrichedArm<Enriched> \{\n(.*?)^    \}",
    source, "handler body construction",
)
arm = re.sub(
    r"^ +(?:let span = handler.span\(\);|(?:source_trivia|occurrence|diagnostic): "
    r"Default::default\(\),|meta: Meta::new\(span\),|ext: \(\),)\n",
    "", arm, flags=re.MULTILINE,
)
arm = arm.replace("param.to_owned()", "*param")
arm = arm.replace("Some((param, body)) = as_unary_fn(handler)", "Literal::Unary(param, body) = &handler.literal")
arm = arm.replace("self.recover_expr(handler)", "self.recover_expr(&handler.node)")
arm = arm.replace(", span)", ")")
arm = re.sub(r"args: vec!\[CallArg::Value\((.*)\)\],", r"arg: \1,", arm)
arm = arm.replace("                body,\n", "                body: Expr::Direct(body),\n")
arm = re.sub(r"body: self.recover_expr\((.*)\),", r"body: Expr::Direct(self.recover_expr(\1)),", arm)
start = arm.index("        } else if matches!")
test, thunk, tail = exactly(
    r"^        \} else if (.*?)\n            && let Some\(body\) = as_nullary_fn\(handler\)\n"
    r"        \{\n(.*?)^        \} else \{\n(.*?)^        \}\n\Z",
    arm[start:], "unit handler selection",
)
pieces["ARM"] = (
    arm[:start] + "        } else {\n"
    + f"if {test} {{\n    if let Literal::Nullary(body) = &handler.literal {{\n"
    + "return " + thunk.strip() + ";\n    }\n}\n" + tail + "}\n"
)

pieces["MASK"] = exactly(
    r"^                    (let shadowed: Vec<_> = sig.*?collect\(\);)",
    pieces["FUNCTION"], "function parameter iterator",
)

for label, statements in pieces.items():
    text = "\n".join("        " + row.lstrip() for row in statements.splitlines())
    text = text.replace("std::ptr::from_ref(expr)", "node_id(expr)")
    if label == "QUERY":
        scan_construction = exactly(
            r"EitherTailCaptureScan \{\n        active: HashMap::new\(\),"
            r"\n        captures: &mut self.either_tail_captures,\n"
            r"        #\[cfg\(test\)\]\n        visits: &mut self.either_tail_scan_visits,\n"
            r"        \}\n        \.visit\(continuation\);",
            text, "empty-scope scan construction",
        )
        text = text.replace(scan_construction, "self.scan_from_empty(continuation);")
        text = text.replace("std::ptr::from_ref(continuation)", "node_id(continuation)")
        text = text.replace(
            "if let Some(&captured) = self.either_tail_captures.get(&key) {",
            "if let Some(captured) = self.either_tail_captures.get(&key) {\n            let captured = *captured;",
        )
        text = text.replace("self.either_tail_captures[&key]", "*self.either_tail_captures.get(&key).unwrap()")
    if label == "PATH":
        text = text.replace(
            "if let [segment] = segments.as_slice()\n        && let Some(key)",
            "if let Some(segment) = segment {\n            if let Some(key)",
        ) + "\n        }"
    if label == "FUNCTION":
        text = text.replace(
            "\n".join("        " + row.lstrip() for row in pieces["MASK"].splitlines()),
            "        let shadowed = self.mask_parameters(sig);",
        ).replace("self.active.extend(shadowed);", "self.active.extend_all(shadowed);")
    if label == "CANDIDATE":
        text = text.replace("        self.visit(left);", "        assert(self.active@.contains_key(param));\n        self.visit(left);\n        assert(self.captures@[key] == reads(left.0, self.active@).contains(key));")
        text = text.replace("        self.active.remove(param);", """        assert(self.captures@[key] == (
            reads(left.0, self.active@).contains(key) || reads(right.0, self.active@).contains(key)
        ));
        self.active.remove(param);
        assert(self.active@ =~= before.remove(param));""")
        text = text.replace("        self.active.extend(previous.map(|key| (param, key)));", """        let restore = previous.map(|key| -> (pair: (NameId, NodeId))
            ensures pair == (param, key)
            { (param, key) }
        );
        assert(restore == if before.contains_key(param) {
            Some((param, before[param]))
        } else { None });
        self.active.extend(restore);""")
    marker = exactly(rf"^ +/\* PRODUCTION_{label} \*/$", template, f"proof insertion point {label}")
    template = template.replace(marker, text)
sys.stdout.write(template)

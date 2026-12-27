//! Project traversal and capture decisions without reimplementing the walk.
use crate::{Result, compact, once, unique};
use fancy_regex::Regex;

fn statements(code: &str) -> String {
    code.lines()
        .map(|l| format!("        {}", l.trim_start()))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("std::ptr::from_ref(expr)", "node_id(expr)")
}

fn arm(source: &str) -> Result<String> {
    let chunk = unique(
        source,
        r"(?ms)^    fn arm_from_handler\(\n.*?^    \) -> EnrichedArm<Enriched> \{\n(.*?)^    \}",
    )?;
    // Discard only source metadata. Preserve all recursive operands.
    let metadata = Regex::new(
        r"(?m)^ +(?:let span = handler.span\(\);|(?:source_trivia|occurrence|diagnostic): Default::default\(\),|meta: Meta::new\(span\),|ext: \(\),)\n",
    )?;
    let mut arm = metadata.replace_all(&chunk[1], "").into_owned();
    for (old, new) in [
        ("param.to_owned()", "*param"),
        (
            "Some((param, body)) = as_unary_fn(handler)",
            "Literal::Unary(param, body) = &handler.literal",
        ),
        (
            "self.recover_expr(handler)",
            "self.recover_expr(&handler.node)",
        ),
        (", span)", ")"),
        (
            "                body,\n",
            "                body: Expr::Direct(body),\n",
        ),
    ] {
        arm = arm.replace(old, new);
    }
    let arg = Regex::new(r"args: vec!\[CallArg::Value\((.*)\)\],")?;
    let arm = arg.replace_all(&arm, "arg: $1,");
    let recover = Regex::new(r"body: self.recover_expr\((.*)\),")?;
    let arm = recover.replace_all(&arm, "body: Expr::Direct(self.recover_expr($1)),");
    let start = arm
        .find("        } else if matches!")
        .ok_or("missing unit handler")?;
    let choice = unique(
        &arm[start..],
        r"(?ms)^        \} else if (.*?)\n            && let Some\(body\) = as_nullary_fn\(handler\)\n        \{\n(.*?)^        \} else \{\n(.*?)^        \}\n\z",
    )?;
    Ok(format!(
        r"{}        }} else {{
if {} {{
    if let Literal::Nullary(body) = &handler.literal {{
return {};
    }}
}}
{}}}
",
        &arm[..start],
        &choice[1],
        choice[2].trim(),
        &choice[3]
    ))
}

fn query(source: &str) -> Result<String> {
    let statement = unique(
        source,
        r"(?ms)^    fn either_tail_is_captured\(.*?\{\n(.*?)^    \}",
    )?;
    let text = statements(&statement[1]);
    let empty = unique(
        &text,
        r"(?ms)EitherTailCaptureScan \{\n        active: HashMap::new\(\),\n        captures: &mut self.either_tail_captures,\n        #\[cfg\(test\)\]\n        visits: &mut self.either_tail_scan_visits,\n        \}\n        \.visit\(continuation\);",
    )?;
    let mut query = once(&text, &empty[0], "self.scan_from_empty(continuation);")?;
    for (old, new) in [
        ("std::ptr::from_ref(continuation)", "node_id(continuation)"),
        (
            "if let Some(&captured) = self.either_tail_captures.get(&key) {",
            "if let Some(captured) = self.either_tail_captures.get(&key) {\n            let captured = *captured;",
        ),
        (
            "self.either_tail_captures[&key]",
            "*self.either_tail_captures.get(&key).unwrap()",
        ),
    ] {
        query = query.replace(old, new);
    }
    Ok(query)
}

fn continuation(source: &str) -> Result<(String, String)> {
    let packet = unique(
        source,
        r"(?ms)^fn either_chain_args<'a>\(\n.*?^\) -> Option<[^\n]*\{\n(.*?)^\}",
    )?;
    let args = unique(
        &packet[1],
        r"(?ms)^    Some\(\((value_arg\(values, \d+\))\?, (value_arg\(values, \d+\))\?\)\)\n\z",
    )?;
    let handlers = format!(
        r"if let Some(first) = {} {{
    if let Some(second) = {} {{
        return Some((first, second));
    }}
}}
None",
        &args[1], &args[2]
    );
    // The shape and binder checks precede slot selection.
    let forward = unique(
        source,
        r"(?ms)^fn immediate_either_continuation\(.*?^    let \(param, body\) = as_unary_fn\(handler\)\?;\n^    let \(left, right\) = either_chain_args\(body, param\)\?;\n^    \(([^\n]+)\)\n^        \.then_some\((\([^\n]+\))\)\n^\}",
    )?;
    let immediate = format!(
        r"if let Some((param, values)) = admitted_packet(node) {{
    if let Some((left, right)) = either_handler_args(values) {{
        if {} {{ return Some({}); }}
    }}
}}
None",
        &forward[1], &forward[2]
    );
    Ok((handlers, immediate))
}

fn collection(source: &str) -> Result<(String, String)> {
    let selector = unique(
        source,
        r"(?ms)^        if let Some\(\(_, inner_fl, inner_fr\)\) = (immediate_either_continuation\(fr\))\n^            && let (Type::Sum \{.*?\} = right_ty)(?:\n^            && ([^\n]*))?\n^        \{",
    )?;
    let shape = &selector[1];
    let typ = compact(&selector[2]);
    let capture = selector.get(3).map_or("true", |v| v.as_str());
    let guard = format!(
        r"if let Some(_) = {shape} {{
    if let {typ} {{
        return {capture};
    }}
}}
false"
    );
    let collector = unique(
        source,
        r"(?ms)^    fn collect_either_arms\(\n.*?^    \) \{\n(.*?)^    \}",
    )?;
    let branches = unique(
        &collector[1],
        r"(?ms)\A(.*?)^        if let Some\(\(_, inner_fl, inner_fr\)\) = .*?^        \{\n(.*?)^        \} else \{\n(.*?)^        \}\n\z",
    )?;
    // Lower the let chain. Keep the push and recursive calls verbatim.
    let collect = format!(
        r"{}if let Some((_, inner_fl, inner_fr)) = {shape} {{
    if let {typ} {{
        if {capture} {{
{}            return;
        }}
    }}
}}
{}",
        &branches[1], &branches[2], &branches[3]
    );
    Ok((guard, collect))
}

pub(super) fn guard(source: &str, template: &str) -> Result<String> {
    let scanner = unique(
        source,
        r"(?ms)impl<'expr> EitherTailCaptureScan<'expr, '_> \{\n(.*?)^\}",
    )?;
    let scan = &scanner[1];
    let path = unique(
        scan,
        r"(?ms)^            Expr::Path [^\n]* => \{\n(.*?)^            \}",
    )?;
    let path = once(
        &statements(&path[1]),
        "if let [segment] = segments.as_slice()\n        && let Some(key)",
        "if let Some(segment) = segment {\n            if let Some(key)",
    )? + "\n        }";
    let function = unique(
        scan,
        r"(?ms)^                \} else \{\n(.*?)^                \}\n^            \}",
    )?;
    let mask = unique(
        &function[1],
        r"(?ms)^                    (let shadowed: Vec<_> = sig.*?collect\(\);)",
    )?;
    let mask = statements(&mask[1]);
    let function = once(
        &statements(&function[1]),
        &mask,
        "        let shadowed = self.mask_parameters(sig);",
    )?
    .replace(
        "self.active.extend(shadowed);",
        "self.active.extend_all(shadowed);",
    );
    let candidate = unique(
        scan,
        r"(?ms)\bimmediate_either_continuation\(expr\) \{\n(.*?)^                \} else \{",
    )?;
    let mut candidate = statements(&candidate[1]);
    for (old, new) in [
        (
            "        self.visit(left);",
            "        assert(self.active@.contains_key(param));\n        self.visit(left);\n        assert(self.captures@[key] == reads(left.0, self.active@).contains(key));",
        ),
        (
            "        self.active.remove(param);",
            "        assert(self.captures@[key] == (\n            reads(left.0, self.active@).contains(key) || reads(right.0, self.active@).contains(key)\n        ));\n        self.active.remove(param);\n        assert(self.active@ =~= before.remove(param));",
        ),
        (
            "        self.active.extend(previous.map(|key| (param, key)));",
            "        let restore = previous.map(|key| -> (pair: (NameId, NodeId))\n            ensures pair == (param, key)\n            { (param, key) }\n        );\n        assert(restore == if before.contains_key(param) {\n            Some((param, before[param]))\n        } else { None });\n        self.active.extend(restore);",
        ),
    ] {
        candidate = once(&candidate, old, new)?;
    }
    let call = unique(
        scan,
        r"(?ms)^            Expr::Call [^\n]* => \{\n^                ([^\n]+)\n^                for arg in args \{\n(.*?)^                \}\n^            \}",
    )?;
    let (handlers, immediate) = continuation(source)?;
    let (guard, collect) = collection(source)?;
    let mut proof = template.to_owned();
    for (label, text) in [
        ("PATH", path),
        ("FUNCTION", function),
        ("MASK", mask),
        ("CALLEE", statements(&call[1])),
        ("ARGUMENT", statements(&call[2])),
        (
            "LET",
            statements(
                &unique(
                    scan,
                    r"(?ms)^            Expr::Let \{.*?^            \} => \{\n(.*?)^            \}",
                )?[1],
            ),
        ),
        (
            "SEQUENCE",
            statements(
                &unique(
                    scan,
                    r"(?ms)^            Expr::Seq [^\n]* => \{\n(.*?)^            \}",
                )?[1],
            ),
        ),
        ("CANDIDATE", candidate),
        ("HANDLER_ARGS", statements(&handlers)),
        ("IMMEDIATE", statements(&immediate)),
        ("QUERY", query(source)?),
        ("GUARD", statements(&guard)),
        ("COLLECT_ARMS", statements(&collect)),
        ("ARM", statements(&arm(source)?)),
    ] {
        let mark = unique(&proof, &format!(r"(?m)^ +/\* PRODUCTION_{label} \*/$"))?;
        proof = once(&proof, &mark[0], &text)?;
    }
    Ok(proof)
}

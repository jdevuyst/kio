//! Project each production worklist, then check its correspondence to the
//! mathematical measure carried across recursive calls.
use super::{Subject, body, edits};
use crate::{Result, compact, once, split, unique};
use fancy_regex::Regex;
use std::collections::BTreeSet;

fn evaluator(source: &str) -> Result<String> {
    let walk = body(source, "fuel_measure_with_mode", "")?;
    if walk.matches("#[cfg(feature = \"surface\")]").count() != 2 {
        return Err("review conditional fuel cases".into());
    }
    edits(
        walk,
        &[
            (
                "pending.extend(data.args().iter().rev().map(|arg| (arg, true)));",
                "extend(&mut pending, data.args(), mode);",
            ),
            (
                "while let Some((value, nested_in_data)) = pending.pop() {",
                r#"assert(pending@ == seq![(value, false)]);
    assert(pending@.drop_last() =~= Seq::empty());
    assert(pending@.last() == (value, false));
    assert(stack(pending@.drop_last(), mode) == empty());
    assert(stack(pending@, mode) == tree(value, false, mode));
    while let Some((value, nested_in_data)) = pending.pop()
        invariant answer(total, stack(pending@, mode)) == answer(0, tree(root, false, mode)),
        ensures Some(total) == answer(0, tree(root, false, mode)),
        decreases stack(pending@, mode).visits,
    {"#,
            ),
        ],
    )
}

fn projection(source: &str) -> Result<String> {
    let mut walk = edits(
        body(source, "projected_type_measure", "")?,
        &[
            (
                "pending.extend(args.iter().rev())",
                "extend_types(&mut pending, args, unresolved_children_are_zero)",
            ),
            (
                "while let Some(ty) = pending.pop() {",
                r#"let ghost init = unresolved_children_are_zero;
    assert(pending@.last() == root);
    assert(pending@.drop_last() =~= Seq::empty());
    assert(type_stack(pending@.drop_last(), init) == empty());
    while let Some(ty) = pending.pop()
        invariant
            init == unresolved_children_are_zero,
            answer(total, type_stack(pending@, init)) == answer(0, projected(root, init)),
        ensures Some(total) == answer(0, projected(root, init)),
        decreases type_stack(pending@, init).visits,
    {"#,
            ),
            (
                "=> pending.push(body),",
                "=> { proof { push_law(pending@, body, init); } pending.push(body); },",
            ),
        ],
    )?;
    for child in ["left", "right"] {
        let push = format!("pending.push({child});");
        walk = once(
            &walk,
            &push,
            &format!("proof {{ push_law(pending@, {child}, init); }}\n                {push}"),
        )?;
    }
    Ok(walk)
}

fn descent(source: &str) -> Result<String> {
    // Verus lacks Option::filter. Keep both the call and the predicate.
    let text = body(source, "descending_fuel_measure", "")?.trim();
    let test = unique(
        text,
        r"^(fuel_measure\(fuel, ctx\))\.filter\(\|next\| (.+)\)$",
    )?;
    Ok(format!(
        r"    match {} {{
        None => None,
        Some(n) => {{
            let next = &n;
            if {} {{ Some(n) }} else {{ None }}
        }}
    }}",
        &test[1], &test[2]
    ))
}

fn constructors<'a>(source: &'a str, name: &str) -> Result<BTreeSet<&'a str>> {
    let decl = unique(
        source,
        &format!(r"(?ms)^(?:pub )?enum {name}\b[^\n]*\{{\n(.*?)^\}}"),
    )?;
    let mut names = BTreeSet::new();
    for row in Regex::new(r"(?m)^    ([A-Z]\w*)\b")?.captures_iter(decl.get(1).unwrap().as_str()) {
        if !names.insert(row?.get(1).unwrap().as_str()) {
            return Err(format!("duplicate {name} constructor").into());
        }
    }
    if names.is_empty() {
        return Err(format!("empty {name} inventory").into());
    }
    Ok(names)
}

fn materialization(source: &str) -> Result<String> {
    // A binder hides any same-named outer binding in its own body.
    let binder = r#"let mut context = self.context(id).clone();
        let key = AliasBorrowedName(param.name.as_str());
        context.protected = context
            .protected
            .remove(&key)
            .insert_with(key, param.name.clone(), |left, right| left == right)
            .expect("a structural binder has one protected spelling");
        self.alloc_context(context)"#;
    if body(source, "under_binder", "    ")?.trim() != binder {
        return Err("review binder protection in alias materialization".into());
    }
    // Supply one node per view reached in its own binding context.
    let walk = body(source, "materialized_node_measure", "    ")?;
    let assertion = "debug_assert_eq!(self.arg_rope_len(view.appended), 0);";
    if walk.matches(assertion).count() != 4 {
        return Err("review non-applications in alias materialization".into());
    }
    let mut walk = edits(
        &walk.replace(assertion, ""),
        &[
            (
                r#"while let Some(mut view) = pending.pop() {
            loop {"#,
                r#"
        assert(pending@.last() == root);
        assert(pending@.drop_last() =~= Seq::empty());
        assert(views(pending@.drop_last(), initial) == empty());
        while let Some(mut view) = pending.pop()
            invariant answer(total, views(pending@, initial)) == answer(0, unfolded(root, initial)),
            ensures Some(total) == answer(0, unfolded(root, initial)),
            decreases views(pending@, initial).visits,
        {
            let ghost work = views(pending@, initial).visits + unfolded(view, initial).visits;
            loop
                invariant_except_break
                    work >= views(pending@, initial).visits + unfolded(view, initial).visits,
                    answer(total, plus(unfolded(view, initial), views(pending@, initial))) ==
                        answer(0, unfolded(root, initial)),
                ensures
                    views(pending@, initial).visits < work,
                    answer(total, views(pending@, initial)) == answer(0, unfolded(root, initial)),
                decreases unfolded(view, initial).visits,
            {"#,
            ),
            ("match view.ty {", "match view {"),
            ("Forall { param, body, .. }", "Forall { body, .. }"),
            ("let context = self.under_binder(view.context, param);", ""),
            (
                "Path { segments, args, .. }",
                "Path { segments, args, appended, redirect }",
            ),
            ("Goal { args, .. }", "Goal { args, appended }"),
            ("self.redirect_path(view, segments, args)", "redirect"),
            ("let context = self.context(view.context);", ""),
            ("if let [head] = segments.as_slice()", "if segments.bare"),
            ("neutral_heads.contains(head.as_str())", "segments.neutral"),
            (
                "context.ambient_protected.contains(head.as_str())",
                "segments.ambient",
            ),
            (
                r#"context
                                .protected
                                .get(&AliasBorrowedName(head.as_str()))
                                .is_none()"#,
                "!segments.bound",
            ),
        ],
    )?;
    for child in ["left", "right", "param", "ret", "body"] {
        let context = if child == "body" {
            "context"
        } else {
            "context: view.context"
        };
        walk = once(
            &walk,
            &format!(
                r"pending.push(AliasVirtualView {{
                            ty: {child},
                            {context},
                            appended: AliasArgRopeId(0),
                            application_span: {child}.span(),
                        }});"
            ),
            &format!(
                r"proof {{ push_view(pending@, {child}, initial); }}
                        pending.push(&**{child});"
            ),
        )?;
    }
    let extension = r#"for id in self.collect_arg_views(view.appended).into_iter().rev() {
                            pending.push(self.views[id.0]);
                        }
                        for argument in args.iter().rev() {
                            pending.push(AliasVirtualView {
                                ty: argument,
                                context: view.context,
                                appended: AliasArgRopeId(0),
                                application_span: argument.span(),
                            });
                        }"#;
    if walk.matches(extension).count() != 2 {
        return Err("review native and appended alias arguments".into());
    }
    Ok(walk
        .replace(
            extension,
            r#"extend_views(&mut pending, appended, initial);
                        extend_views(&mut pending, args, initial);"#,
        )
        .replace("AliasPathRedirect::", "Redirect::")
        .replace("crate::ast::Type::", "ViewTy::"))
}

pub(super) fn reflected(subject: &Subject, budget: &str) -> Result<String> {
    let aliases = subject.source("pass/typecheck_core/aliases.rs")?;
    let ast = subject.source("ast.rs")?;
    let template = subject.template("aliases.rs.in")?;
    if constructors(&ast, "Type")? != constructors(&template, "ViewTy")? {
        return Err("review reflected fuel cases against Type".into());
    }
    let program = once(&template, "MATERIALIZED", &materialization(&aliases)?)?;
    Ok(format!(
        "use vstd::prelude::*;\nverus! {{\n{budget}{program}}}\n"
    ))
}

fn task_packets(execution: &str, recur: &str, template: &str) -> Result<String> {
    let enter = body(recur, "enter_structural_recur_helper", "    ")?;
    if !enter
        .trim()
        .starts_with("let measure = initial_fuel_measure(fuel, self)?;")
        || Regex::new(r"\bmeasure\b")?
            .find_iter(enter)
            .collect::<std::result::Result<Vec<_>, _>>()?
            .len()
            != 2
    {
        return Err("review the source of the initial callback bounds".into());
    }
    unique(
        enter,
        r"Some\(\(\s*measure,\s*StructuralRecurHelperGuard \{[^{}]*\},\s*\)\)\s*$",
    )?;
    if compact(body(execution, "task", "    ")?) != "self.tasks.push(task); Control::Task" {
        return Err("review how a handler is queued".into());
    }
    // The initial measurement arrives with an activity guard for the cache.
    let start = edits(
        body(execution, "structural_recur", "    ")?,
        &[
            (
                "self.ctx.enter_structural_recur_helper(&fuel)",
                "initial_fuel_measure(&fuel, ctx)",
            ),
            (
                r#"Some((measure, guard)) => {
                self.helpers.push(guard);
                self.push_frame(Frame::StructuralHelper);"#,
                "Some(measure) => {",
            ),
            (
                r#"None => {
                *result =
                    structural_recur_fault(structural_recur_initial_rejected_value(), self.ctx);
                Control::Return
            }"#,
                "None => None,",
            ),
            ("EvalRef::new(step.clone())", "step"),
        ],
    )?;
    let site = unique(
        execution,
        r"(?s)if let Value::StructuralRecur \{([^}]+)\} = callee\n        \{(.*?)\n        \}",
    )?;
    let (args, run) = split(&site[2], "            if let Some(next)")?;
    unique(
        args,
        r"(?s)^\s*let \(fuel, input\) = match args\.into_product_pair_or_vec\(\) \{\s*Ok\(pair\) => pair,\s*Err\(args\) => \{.*?return Control::Return;\s*\}\s*\};\s*$",
    )?;
    let advance = edits(
        &format!(
            "let Callback {{{}}} = callee;\nif let Some(next){run}",
            &site[1]
        ),
        &[
            (
                "structural_recursion::descending_fuel_measure(",
                "descending_fuel_measure(",
            ),
            (
                r#"*result = structural_recur_fault(
                Value::Stuck(
                    EvalRef::new(Value::StructuralRecur {
                        root_measure,
                        current_measure,
                        step,
                    }),
                    vec![fuel, input].into(),
                ),
                self.ctx,
            );
            return Control::Return;"#,
                "None",
            ),
            ("self.ctx", "ctx"),
            ("step.unwrap_or_clone()", "step"),
        ],
    )?;
    // The step and its clone are the same handle. Represent the three
    // differently typed operands by a tuple.
    let task = |text: &str| {
        edits(
            text,
            &[
                ("Value::StructuralRecur", "Callback"),
                ("self.task(", "Some("),
                ("EvalArgs::Three([", "("),
                ("]),", "),"),
            ],
        )
    };
    edits(
        template,
        &[("START", &task(&start)?), ("ADVANCE", &task(&advance)?)],
    )
}

fn reflected_arity(parent: &str) -> Result<String> {
    edits(
        body(parent, "reflected_head_arity", "")?,
        &[
            (
                r#"    if let Type::Path { segments, args, .. } = ty
        && let [head] = segments.as_slice()
        && let Some(arity) = binding(head.as_str())
    {"#,
                r#"    if let ReflectedHead::Path { segments, args, binding } = ty {
        if segments.len() == 1 {
            if let Some(variable) = binding {
                let arity = variable.arity;"#,
            ),
            (
                r#"    }
    match ty {
        Type::Forall { param, .. } => parameter_arity(param),
        _ => 0,
    }"#,
                r#"            }
        }
    }
    canonical"#,
            ),
        ],
    )
}

pub(super) fn fuel(subject: &Subject, budget: &str, execution: &str) -> Result<String> {
    let recur = subject.source("normalization/structural_recursion.rs")?;
    let parent = subject.source("normalization.rs")?;
    let fills = subject.source("pass/typecheck_core/apply/fills.rs")?;
    let arity = unique(
        &parent,
        r"Some\(Value::ReflTypeArity\((as_refl_type_arity\(prev\)\? [^()]+)\)\)",
    )?;
    let template = once(&subject.template("fuel.rs.in")?, "BUDGET", budget)?;
    let mut proof = task_packets(execution, &recur, &template)?;
    let ast = subject.source("ast.rs")?;
    for (name, source) in [
        ("Type", &ast),
        ("Value", &parent),
        ("ProjectedValueKind", &fills),
    ] {
        let production = constructors(source, name)?;
        let model = constructors(&proof, name)?;
        if production != model {
            return Err(format!(
                "review {name} fuel cases for {:?}",
                production.symmetric_difference(&model).collect::<Vec<_>>()
            )
            .into());
        }
    }
    for (key, code) in [
        ("REMAINING", reflected_arity(&parent)?),
        (
            "ARITY",
            once(&arity[1], "as_refl_type_arity(prev)?", "prev")?,
        ),
        (
            "INITIAL",
            body(&recur, "initial_fuel_measure", "")?.to_owned(),
        ),
        ("RECURSIVE", body(&recur, "fuel_measure", "")?.to_owned()),
        ("DESCENT", descent(&recur)?),
        ("BODY", evaluator(&recur)?),
        (
            "ENTRY_METHOD",
            body(&fills, "initial_structural_measure", "    ")?.to_owned(),
        ),
        (
            "EDGE_METHOD",
            body(&fills, "structural_measure", "    ")?.to_owned(),
        ),
        ("PROJECT", projection(&fills)?),
    ] {
        proof = once(&proof, key, &code.replace("crate::ast::Type", "Type"))?;
    }
    Ok(proof)
}

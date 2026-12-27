use super::*;

pub(super) fn check(w: &Workspace<'_>) -> Result {
    let goals = w.source("pass/typecheck_core/goals.rs")?;
    let types = w.source("pass/typecheck_core/types.rs")?;
    union(w, &goals)?;
    let code = definitions(
        &goals,
        &[
            "enum TypeWalkEvent<'a> {",
            "fn for_each_type_event<'a>(",
            "pub(super) fn goal_refs(",
        ],
    )? + "impl Store {\n"
        + &method(&goals, "fn occurs(")?
        + "}\n";
    w.compare("goal_occurs", "goal-occurs", "solver.rs", &code, &["-O"])?;
    let code = definitions(
        &types,
        &[
            "fn type_tree_contains<P:",
            "pub(crate) fn type_contains_goal<P>",
            "pub(crate) fn append_type_args<P>(",
        ],
    )? + "impl Store {\n"
        + &methods(&goals, &["fn zonk_raw(", "fn append_goal_args_raw("])?
        + "}\n";
    w.compare("zonk", "zonk", "solver.rs", &code, &[])?;
    selecting(w, &types)?;
    let names = w.source("cache/enriched.rs")?;
    let name = "pub struct ScopedNewtypeName(String, Vec<String>);";
    split(&names, name)?;
    let code = format!(
        "#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]\n{name}\nimpl PackageKeyInputs {{\n{}}}\n",
        method(&names, "fn scoped_to(")?
    );
    w.compare("enrichment", "enrichment", "projection.rs", &code, &[])?;
    let purity = w.source("pass/purity.rs")?;
    let code = "#[derive(Clone, Copy, PartialEq, Eq)]\n".to_owned()
        + &definitions(
            &purity,
            &[
                "enum Proof {",
                "pub(crate) fn evaluation_is_pure<",
                "fn analyze<",
            ],
        )?;
    w.compare("purity", "purity", "analysis.rs", &code, &[])?;
    recovery(w)?;
    editor(w)?;
    let source = w.source("pass/typecheck_core/variance.rs")?;
    let body = range(
        &source,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum Variance {",
        "\n/// Per-newtype variance table",
    )?;
    let out = w
        .compile(
            "variance",
            "KioPrime/variance_table.rs",
            &[("variance.rs", body)],
            &[],
        )?
        .output()?;
    let want = read(w.table("variance"))?;
    if !out.status.success()
        || want.lines().count() != 36
        || !String::from_utf8(out.stdout)?.lines().eq(want.lines())
    {
        return Err(format!(
            "variance table differs: {}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(())
}

fn union(w: &Workspace<'_>, src: &str) -> Result {
    let meet = method(src, "fn meet_goal_policies(")?;
    let (open, solved) = split(&meet, "        for goal in [left, right] {")?;
    // This model starts with two open representatives. The remaining
    // policy check applies only to already solved heads.
    if !solved.contains("self.require_solution_policy(goal, &zonked, Some(delta), span)?") {
        return Err("review policy enforcement after a goal union".into());
    }
    let body = "#[derive(Clone, Copy, PartialEq, Eq, Debug)]\n".to_owned()
        + &definitions(
            src,
            &[
                "pub(crate) enum GoalSolutionPolicy {",
                "impl GoalSolutionPolicy {",
            ],
        )?
        + "impl GoalDelta {\n"
        + &methods(
            src,
            &[
                "fn begin_equation(",
                "fn write_solution(",
                "fn write_policy_meet(",
                "fn finish_equation(",
            ],
        )?
        + "}\nimpl Store {\n"
        + &method(src, "fn orient_goal_pair(")?
        + open
        + "        Ok(())\n    }\n}\n";
    w.compare("goal_union", "goal-union", "solver.rs", &body, &["-O"])
}

fn selecting(w: &Workspace<'_>, types: &str) -> Result {
    let apply = w.source("pass/typecheck_core/apply.rs")?;
    let poll = method(&apply, "fn poll_selecting_call(")?;
    let guard = range(
        &poll,
        "if selecting.next_candidate == 0",
        "let result = selecting.call.result_type(frontier.goal_owner());",
    )?;
    let policy = range(
        &poll,
        "let constrain_before_operands = match head",
        "let span = selecting.call.call_site;",
    )?;
    // The fixture starts with qualified, expanded types. Require the
    // production branch to resolve the expectation before testing it.
    let resolution = r#"let span = selecting.call.call_site.span;
                    let (store, owner, delta, _) = frontier.parts_mut();
                    let ty = expected_result.clone().into_scoped(owner, store, span)?;
                    let ty = store.zonk_for_progress(delta, ty, tcx)?;
                    let expected = ty.ty().as_type();"#;
    let (before, after) = split(policy, resolution)?;
    if policy.trim().lines().next_back().map(str::trim) != Some("if constrain_before_operands {") {
        return Err("review production expected equation handoff".into());
    }
    let code = definitions(
        types,
        &[
            "pub fn type_contains_infer<P>",
            "fn type_tree_contains<P:",
            "pub(crate) fn type_contains_goal<P>",
        ],
    )? + &definition(&apply, "fn contains_structural_forall(")?
        + r#"
mod call {
    use super::*;
    struct Context;
    impl Context {
        fn binder_alias_ctx(&self, _: &()) {}
    }
    impl Ty {
        fn ty(&self) -> &Self { self }
        fn identity_is_canonical(&self) -> bool { true }
    }
    fn contains_structural_forall_with_aliases(t: &Ty, _: &(), canonical: bool) -> bool {
        contains_structural_forall(t, canonical, &|_, _| None)
    }
    pub fn decide(selecting: &Selecting, head: &Ty, expected: &Option<Ty>) -> Result<bool, ()> {
        let (tcx, ambient_binders) = (Context, ());
        "#
        + guard
        + before
        + "let ty = expected_result; let expected = ty;"
        + after
        + r#"
                return Ok(true);
            }
        }
        Ok(false)
    }
}
"#;
    w.compare("selecting", "selecting", "branch.rs", &code, &[])
}

fn editor(w: &Workspace<'_>) -> Result {
    let candidates = w.source("lsp/completion/eligibility.rs")?;
    let inference = w.source("lsp/completion/eligibility/inference.rs")?;
    let ast = w.source("ast.rs")?;
    let evidence = "#[derive(Debug, Clone)]\n".to_owned()
        + section(
            &candidates,
            "pub(super) enum TypeEvidence {",
            "#[derive(Clone)]",
        )?;
    let packet = "impl TypeEvidence {\n".to_owned()
        + section(&inference, "    pub(in super::super) fn packet(", "\n}")?
        + "\n}\n";
    let flavor = "#[derive(Clone, Copy)]\n".to_owned()
        + section(&ast, "pub enum UfcsFlavor {", "\nimpl Eq for PathSegment")?;
    let mut command = w.compile(
        "editor",
        "KioSurface/completion.rs",
        &[
            ("evidence.rs", &evidence),
            ("packet.rs", &packet),
            ("flavor.rs", &flavor),
        ],
        &[],
    )?;
    run("editor", command.arg(w.table("editor")))
}

fn recovery(w: &Workspace<'_>) -> Result {
    let s = w.source("pass/structural_recovery.rs")?;
    let ast = w.source("ast.rs")?;
    let scan = definition(&s, "impl<'expr> EitherTailCaptureScan<")?;
    // Remaining arms are inert literals or uninhabited in Prime.
    let code = definitions(
        &s,
        &[
            "fn call_callee(",
            "fn call_args(",
            "fn single_segment_callee(",
            "fn intrinsic_arity(",
            "struct IntrinsicCall<'a>",
            "fn classify_intrinsic<'a>(",
            "fn intrinsic_pair_components(",
            "fn value_arg(",
            "fn as_unary_fn(",
            "fn either_chain_args<'a>(",
            "fn handler_is_immediate_value(",
            "fn immediate_either_continuation(",
        ],
    )? + "impl<P> Signature<P> {\n"
        + &methods(&ast, &["pub fn value_params(", "pub fn value_param_names("])?
        + "}\n"
        + &definition(&s, "struct EitherTailCaptureScan<'expr, 'cache>")?
        + split(&scan, "            Expr::Unit {")?.0
        + "Expr::Other(_) => {} } } }\n"
        + "impl Query {\n"
        + &method(&s, "fn either_tail_is_captured(")?
        + "}\n";
    w.compare("recovery", "recovery", "classifier.rs", &code, &[])
}

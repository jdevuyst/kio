use super::*;

fn dedent(s: &str) -> String {
    let n = s
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    s.split_inclusive('\n')
        .map(|l| {
            if l.trim().is_empty() {
                if l.ends_with('\n') { "\n" } else { "" }
            } else {
                &l[n..]
            }
        })
        .collect()
}
pub(super) fn check(w: &Workspace<'_>) -> Result {
    let ast = w.source("ast.rs")?;
    let facade = w.source("backends/boundary_facade.rs")?;
    let runtime = w.source("backends/serialized_runtime_ir.rs")?;
    let plan = definition(&runtime, "pub(crate) fn host_check_plan(")?;
    let code = "impl<P> Type<P> {\n".to_owned()
        + &methods(
            &ast,
            &["pub fn right_spine_product(", "pub fn right_spine_take("],
        )?
        + "}\n#[derive(Clone, Copy, PartialEq)]\n"
        + &definitions(
            &facade,
            &[
                "pub(crate) enum CallableSourceParamAdapter {",
                "pub(crate) struct CallableSourceParamLayout {",
                "pub(crate) struct CallableValueStageLayout {",
            ],
        )?
        + "impl CallableSourceParamLayout {\n"
        + &methods(
            &facade,
            &["pub(crate) fn facade_slots(", "pub(crate) fn adapter("],
        )?
        + "}\nimpl CallableValueStageLayout {\n"
        + &methods(
            &facade,
            &[
                "pub(crate) fn source_params(",
                "pub(crate) fn facade_slot_count(",
                "pub(crate) fn public_params(",
                "pub(crate) fn public_parameter_count(",
                "fn from_canonical_source_params(",
                "fn from_facade_function(",
            ],
        )?
        + "}\n"
        + &definition(&facade, "fn validate_function_execution_layout(")?
        + "\nfn public<'a>(param: &'a Box<Type<Routed>>, abi_arity: &usize) -> Vec<&'a Type<Routed>> {\n"
        + &dedent(section(
            &facade,
            "let slots = if *abi_arity == 0",
            "tasks.push(BuildTask::FinishFunction",
        )?)
        + "slots\n}\n"
        + "\nfn checked(entry: &Entry, execution: &Execution<'_>) -> Vec<Vec<usize>> {\n"
        + &dedent(section(&plan, "let mut domains =", "sites.insert(")?)
        + "domains\n}\n";
    w.compare("packets", "packets", "layout.rs", &code, &[])
}

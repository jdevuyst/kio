//! Private clients for case scripts. A script chooses each operation and
//! supplies its inputs. Moving a case does not change how it runs.
mod docs;
mod inspect;
mod lsp;

pub(super) const NAME: &str = "kio-case-tool";

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let Some((tool, args)) = args.split_first() else {
        return Err("expected a case tool and operation".into());
    };
    match tool.as_str() {
        "docs" => docs::run(args),
        "inspect" => inspect::run(args),
        "lsp" => lsp::run(args),
        _ => Err(format!("unknown case tool {tool:?}")),
    }
    .map_err(|error| format!("{tool}: {error}"))
}

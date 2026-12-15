//! Inspect local and pinned ordinary-case selection without building a test runner.
use kio_ci::plan::{CaseKey, Runner, Selection};
use kio_ci::toolchain::{CATALOG, Origin, store};
use std::{env, path::Path};

fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut flags = Vec::new();
    let local;
    if let [list] = args.as_slice()
        && !list.starts_with("--")
    {
        local = format!("--impls={list}");
        flags.extend([local.as_str(), "--all-impls"]);
    } else {
        flags.extend(args.iter().map(String::as_str));
    }
    let selection = Selection::parse(&CATALOG, &flags)?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let root = store::resolve(repo)?;
    println!("Tool store: {}", root.display());
    let inventory = selection.inventory(&root, repo)?;
    for error in inventory.failures {
        eprintln!("unavailable: {error}");
    }
    for tool in &inventory.installed {
        let origin = match &tool.origin {
            Origin::Local(_) => "local",
            Origin::Verified { id, .. } => id,
        };
        println!(
            "found {} {} ({origin}: {})",
            tool.host,
            tool.version,
            tool.environment().program.display()
        );
    }
    let plan = selection.resolve(&inventory.installed)?;
    for notice in &plan.notices {
        eprintln!("{notice}");
    }
    let key = CaseKey {
        scope: "direct",
        phase: "regular",
        corpus: "probe",
        relative_name: "example",
        seed: 0,
    };
    for row in plan
        .ordinary_case(&key, |_| true)
        .ok_or("no applicable host")?
    {
        let version = match row.runner {
            Runner::QuickJs => "locked QuickJS".to_owned(),
            Runner::Tool(tool) => tool.version.to_string(),
        };
        println!("selected {} {} {}", row.host, row.baseline, version);
    }
    Ok(())
}

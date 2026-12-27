//! Set up the manager and inspect tools used for cases and independent hosts.
use super::{
    CATALOG, Host, Installation,
    local::{Search, Tool},
    request::Request,
    store,
    verified::Pin,
};
use crate::presentation::write_lines;
use std::path::Path;

const HELP: &str =
    "Usage: kio-ci toolchain env LANGUAGES [--environment=ID | --helpers=ID,...] --format=sh|github
       kio-ci toolchain setup
       kio-ci toolchain smoke LANGUAGES
       kio-ci toolchain test-install RECEIPT_DIR
       kio-ci toolchain bootstrap
       kio-ci toolchain install LANGUAGES [OPTIONS]
       kio-ci toolchain list [LANGUAGES] [--format=ids|local-ids]
       kio-ci toolchain list --installed
       kio-ci toolchain uninstall TOOL[@VERSION]... [--dry-run]
       kio-ci toolchain uninstall --obsolete [--keep-worktree-pins] [--dry-run]
       kio-ci toolchain uninstall --all [--dry-run]
       kio-ci toolchain plan [LANGUAGES] [OPTIONS]
       kio-ci toolchain key [LANGUAGES] [--environment=ID]
       kio-ci toolchain verify [LANGUAGES] [OPTIONS]

Use list --installed for managed versions and sizes. Uninstall selects exact versions
or every version of a named tool. --obsolete uses this checkout's requirements.
Add --keep-worktree-pins to protect pins in other checkouts. --all selects the
entire managed set. Review with --dry-run. Removal does not prompt.

Setup offers development tools on a terminal and prints next steps in scripts.
Bootstrap installs only the pinned mise manager and prints its path.
Smoke verifies installed tools, then compiles and runs small native examples.
Test-install installs all supported tools twice in a new KIO_TOOLCHAINS_ROOT.
Provide absolute paths for the new store and the receipt directory.
Select languages with a comma-separated list, --supported-set or --portability-set.
Install requires an explicit selection and verifies the selected tools.
  --minimal         Editor tools without Python, Firefox or proof tools
  --core            Add Python, Firefox, Lean and Verus on Linux and macOS
  --helpers=ID,...  Include named development or optional mise helpers
Choose one profile alone or add it to a development selection.
For example, --core --supported-set includes every supported language on this OS.
For plan, install and verify, choose one of
  --environment=ID               Select a named environment
  --for-tests                    Include the distinct ordinary test versions
  --baseline=NAME                Select one language generation
    --endpoint=lower|upper|both  With --baseline only, default upper
Omit these options for development versions.
List shows local tools. Use --format=ids to print just the comma-separated
language IDs without probing local tools. Use --format=local-ids for hosts
with a locally discovered tool compatible with a baseline. Key prints a cache key.
Plan, key and verify default to the supported development set for this OS.
The inspection commands leave installations untouched.";

fn plan(recipe: super::recipe::Recipe, pins: &[Pin]) {
    println!(
        "Languages: {}",
        pins.iter().map(|p| p.host).collect::<Vec<_>>().join(",")
    );
    println!(
        "Platform: {}\nEnvironment: {}",
        recipe.platform, recipe.environment
    );
    for (name, version) in recipe.versions {
        println!("{name}@{version}");
    }
    for tool in &recipe.helpers {
        println!("Helper: {}", tool.spec());
        if let Some(component) = tool.llvm_component() {
            println!("Rust component: {component}");
        }
    }
    if !recipe.prerequisites.is_empty() {
        println!("System prerequisites (apt, installing requires administrator access):");
        for package in recipe.prerequisites {
            println!("{package}");
        }
    }
}

fn describe(host: &Host, install: &Installation) -> String {
    let baselines = host
        .baselines
        .iter()
        .filter(|b| b.execution.host_tool().accepts(&install.version))
        .map(|b| b.name)
        .collect::<Vec<_>>();
    let compatible = if baselines.is_empty() {
        "no compatible baseline".into()
    } else {
        baselines.join(",")
    };
    format!(
        "{} {} ({compatible})",
        install.version,
        install.environment().program.display()
    )
}

fn list(hosts: &[&Host], root: &Path) -> Result<i32, String> {
    let mut out = std::io::stdout().lock();
    let search = Search::from_system(root);
    for host in hosts {
        let tool = Tool::for_host(host.name).ok_or("missing version probe")?;
        let mut rows = Vec::new();
        for base in host.baselines {
            let range = base.execution.host_tool();
            let role = if base.execution.ordinary_tool().is_none() {
                "QuickJS for cases, independent host "
            } else {
                ""
            };
            rows.push(format!(
                "{} {}  {role}{}  lower={}  upper={}",
                host.name,
                base.name,
                tool.command,
                range.floor.environment,
                range.upper(host.latest)
            ));
            if let Some(reason) = (Pin {
                host: host.name,
                id: range.floor.environment,
            })
            .restriction()
            {
                rows.push(format!("  {}: {reason}", range.floor.environment));
            }
        }
        if !write_lines(&mut out, rows.drain(..))? {
            break;
        }
        let local = crate::presentation::during(&format!("Looking for {}", tool.command), || {
            search.discover(host.name)
        })?;
        if local.is_empty() {
            rows.push(format!("  no local {} found", tool.command));
        }
        for candidate in local {
            rows.push(format!("  local {}", describe(host, &candidate)));
        }
        if !write_lines(&mut out, rows)? {
            break;
        }
    }
    Ok(0)
}

pub fn inspect(from: &Path, args: &[String]) -> Result<i32, String> {
    let Some((action, args)) = args.split_first() else {
        return Err(HELP.into());
    };
    if matches!(action.as_str(), "-h" | "--help") || args == ["--help"] {
        println!("{}", crate::presentation::help(HELP));
        return Ok(0);
    }
    if action == "uninstall" || action == "list" && args == ["--installed"] {
        return super::uninstall::command(from, action, args);
    }
    let _reader = crate::clean::reader(from)?;
    if action == "env" {
        return super::export::export(from, args);
    }
    if action == "test-install" {
        let [dir] = args else {
            return Err(HELP.into());
        };
        super::fresh::check(from, Path::new(dir)).map_err(|e| e.to_string())?;
        return Ok(0);
    }
    if action == "smoke" {
        let request = Request::parse("env", args)?;
        let pins = &request.groups[0];
        let tools = super::verified::for_pins(from, pins, &request.helpers)?;
        super::smoke::check(&store::checkout(from)?, &tools, pins)?;
        return Ok(0);
    }
    if action == "bootstrap" && args.is_empty() {
        return super::manager::bootstrap(from);
    }
    let selection;
    let (action, args) = if action == "setup" && args.is_empty() {
        let Some(chosen) = super::setup::prompt()? else {
            return Ok(0);
        };
        selection = chosen;
        ("install", selection.as_slice())
    } else {
        (action.as_str(), args)
    };
    if !matches!(action, "list" | "plan" | "key" | "install" | "verify") {
        return Err(HELP.into());
    }
    if action == "list"
        && let Some(index) = args
            .iter()
            .position(|a| matches!(a.as_str(), "--format=ids" | "--format=local-ids"))
    {
        let mut names = args.to_vec();
        let format = names.remove(index);
        let request = Request::parse(action, &names).map_err(|e| format!("{e}\n{HELP}"))?;
        let mut ids = Vec::new();
        if format == "--format=local-ids" {
            let root = store::resolve(&store::checkout(from)?)?;
            let search = Search::from_system(&root);
            for host in request.hosts {
                if search.discover(host.name)?.iter().any(|candidate| {
                    host.baselines
                        .iter()
                        .any(|b| b.execution.host_tool().accepts(&candidate.version))
                }) {
                    ids.push(host.name);
                }
            }
        } else {
            ids.extend(request.hosts.iter().map(|h| h.name));
        }
        write_lines(std::io::stdout().lock(), [ids.join(",")])?;
        return Ok(0);
    }
    let request = Request::parse(action, args).map_err(|e| format!("{e}\n{HELP}"))?;
    let repo = store::checkout(from)?;
    let root = store::resolve(&repo)?;
    if action == "key" {
        let recipe = super::recipe::Recipe::load(&repo, &request.groups[0], &request.helpers)?;
        println!("{}", super::key::cache_key(&repo, &root, &recipe)?);
        return Ok(0);
    }
    let heading = format!(
        "{} {}",
        crate::presentation::heading("Tool store:"),
        root.display()
    );
    if action == "list" {
        if !write_lines(std::io::stdout().lock(), [heading])? {
            return Ok(0);
        }
        return list(&request.hosts, &root);
    }
    println!("{heading}");
    if matches!(action, "plan" | "install") {
        request.warn()?;
        let recipes = request
            .groups
            .iter()
            .map(|pins| super::recipe::Recipe::load(&repo, pins, &request.helpers))
            .collect::<Result<Vec<_>, _>>()?;
        for (pins, recipe) in request.groups.iter().zip(recipes) {
            if action == "plan" {
                plan(recipe, pins)
            } else {
                super::install::install(&repo, &root, pins, &recipe)?;
            }
        }
        return Ok(0);
    }
    if !request.helpers.is_empty() {
        super::verified::for_pins(from, &request.groups[0], &request.helpers)?;
        for id in request.helpers {
            println!("verified helper {id}");
        }
        return Ok(0);
    }
    let mut status = 0;
    for pin in request.groups.into_iter().flatten() {
        let host = CATALOG.get(pin.host).expect("selected host");
        match crate::presentation::during(&format!("Verifying {} {}", pin.host, pin.id), || {
            pin.verify(&repo, &root)
        }) {
            Ok(tool) => println!(
                "verified {} {}  {}",
                pin.host,
                pin.id,
                describe(host, &tool)
            ),
            Err(e) => {
                eprintln!("{} {}  {e}", pin.host, pin.id);
                status = 1;
            }
        }
    }
    Ok(status)
}

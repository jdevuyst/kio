//! Inspect the whole cohort, including bodies outside a sample.
use kio_ci::corpus::{Case, Coverage, Index, Routing};
use std::{env, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let root = args.next().ok_or("expected a cases directory")?;
    let mut args = args.peekable();
    let routing = if args.next_if(|a| a == "--hosts-required").is_some() {
        Routing::HostsRequired
    } else {
        Routing::AllowFrontend
    };
    let compile = args.next_if(|a| a == "--compile-js").is_some();
    let seed;
    let coverage = match args.next() {
        None => Coverage::All,
        Some(count) => {
            seed = args.next().ok_or("expected a seed after the case count")?;
            Coverage::Sample {
                per_bucket: count.to_str().ok_or("expected a case count")?.parse()?,
                seed: seed.to_str().ok_or("expected a UTF-8 seed")?,
            }
        }
    };
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    let root = Path::new(&root);
    let index = Index::scan(root)?;
    for entry in index.select(routing, coverage, |_| true)? {
        if compile {
            let action = kio_ci::plan::compile::route(&entry, "js");
            println!("{}\t{:?}\t{action:?}", entry.name, entry.body);
            continue;
        }
        let Case {
            mode,
            status,
            shape,
            targets,
            known_failing,
            baselines,
            ..
        } = entry.case;
        if matches!(coverage, Coverage::Sample { .. }) {
            print!("{:?}\t", entry.body);
        }
        println!(
            "{}\t{mode:?}\t{status}\t{shape:?}\t{targets:?}\t{known_failing}\t{baselines:?}",
            entry.name
        );
    }
    Ok(())
}

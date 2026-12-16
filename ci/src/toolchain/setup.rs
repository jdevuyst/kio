//! Both bootstrap scripts finish here. The choices are ordinary requests
//! so the plan, the installation and the printed commands agree.
use super::request::Request;
use std::{
    env,
    io::{self, BufRead, IsTerminal, Write},
};

struct Choice {
    args: Vec<String>,
    languages: Vec<&'static str>,
    helpers: usize,
}

impl Choice {
    fn new(flags: &[&str]) -> Result<Self, String> {
        let args = flags.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let request = Request::parse("install", &args)?;
        let languages = request.hosts.iter().map(|h| h.name).collect::<Vec<_>>();
        Ok(Self {
            args,
            languages,
            helpers: request.helpers.len(),
        })
    }

    fn show(&self, out: &mut impl Write, key: &str) -> io::Result<()> {
        write!(out, "  {key} {}", self.languages.join(", "))?;
        if self.helpers > 0 {
            write!(out, " and {} development helpers", self.helpers)?;
        }
        writeln!(
            out,
            "\n     ./ci/target/debug/kio-ci toolchain install {}",
            self.args.join(" ")
        )
    }
}

fn choose(
    core: Choice,
    all: Option<Choice>,
    input: Option<impl BufRead>,
    mut out: impl Write,
) -> io::Result<Option<Vec<String>>> {
    writeln!(
        out,
        "The CI launcher is ready. Install development tools from the checkout root."
    )?;
    if cfg!(target_os = "linux") {
        writeln!(
            out,
            "Linux setup may request administrator access for system packages."
        )?;
    }
    core.show(&mut out, "1. Core tools include")?;
    if let Some(choice) = &all {
        choice.show(&mut out, "2. Core plus")?;
    }
    let Some(mut input) = input else {
        return Ok(None);
    };
    loop {
        let keys = if all.is_some() { "1 or 2" } else { "1" };
        write!(
            out,
            "Choose {keys}, or press Enter to finish without installing more tools. "
        )?;
        out.flush()?;
        let mut reply = String::new();
        input.read_line(&mut reply)?;
        match (reply.trim(), &all) {
            ("", _) => return Ok(None),
            ("1", _) => return Ok(Some(core.args)),
            ("2", Some(choice)) => return Ok(Some(choice.args.clone())),
            _ => writeln!(out, "Unknown choice.")?,
        }
    }
}

fn interactive() -> bool {
    env::var_os("CI").is_none()
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && io::stderr().is_terminal()
}

// Print the complete, repeatable request before asking. Both refusal and
// noninteractive failure leave the same recovery instructions on screen.
fn confirm_install(
    commands: &[Vec<String>],
    input: Option<impl BufRead>,
    mut out: impl Write,
) -> io::Result<bool> {
    for args in commands {
        writeln!(
            out,
            "  ./ci/target/debug/kio-ci toolchain install {}",
            args.join(" ")
        )?;
    }
    let Some(mut input) = input else {
        return Ok(false);
    };
    if cfg!(target_os = "linux") {
        writeln!(
            out,
            "Linux setup may request administrator access for system packages."
        )?;
    }
    write!(out, "Install the required tools now? [y/N] ")?;
    out.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

pub(crate) fn install_missing(
    repo: &std::path::Path,
    commands: &[Vec<String>],
    problem: &str,
) -> Result<(), String> {
    eprintln!("Required tools unavailable. {problem}\nTo install them, run");
    if !confirm_install(
        commands,
        interactive().then(|| io::stdin().lock()),
        io::stderr().lock(),
    )
    .map_err(|e| format!("toolchain selection: {e}"))?
    {
        return Err("required tools unavailable, no checks started".into());
    }
    for args in commands {
        let command = std::iter::once("install".to_owned())
            .chain(args.iter().cloned())
            .collect::<Vec<_>>();
        super::inspect(repo, &command)?;
    }
    Ok(())
}

pub(super) fn prompt() -> Result<Option<Vec<String>>, String> {
    let core = Choice::new(&["--core"])?;
    let mut all = Choice::new(&["--core", "--supported-set"])?;
    all.languages.retain(|name| !core.languages.contains(name));
    all.helpers -= core.helpers;
    let all = (!all.languages.is_empty()).then_some(all);
    choose(
        core,
        all,
        interactive().then(|| io::stdin().lock()),
        io::stderr().lock(),
    )
    .map_err(|e| format!("toolchain selection: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_needs_a_terminal_and_explicit_consent() {
        let commands = [
            vec!["--core".to_owned()],
            vec!["rust".to_owned(), "--for-tests".to_owned()],
        ];
        for (input, expected) in [
            (None, false),
            (Some(""), false),
            (Some("\n"), false),
            (Some("no\n"), false),
            (Some("yesterday\n"), false),
            (Some("y\n"), true),
            (Some(" YES \n"), true),
        ] {
            let mut out = Vec::new();
            assert_eq!(
                confirm_install(&commands, input.map(str::as_bytes), &mut out).unwrap(),
                expected
            );
            let text = String::from_utf8(out).unwrap();
            assert!(text.starts_with("  ./ci/target/debug/kio-ci toolchain install --core\n  ./ci/target/debug/kio-ci toolchain install rust --for-tests\n"));
            assert_eq!(text.ends_with("[y/N] "), input.is_some());
        }
    }

    #[test]
    fn no_implicit_install_or_hidden_choice() {
        let ask = |reply: Option<&str>, multiple: bool| {
            let mut out = Vec::new();
            let selection = choose(
                Choice::new(&["--core"]).unwrap(),
                multiple.then(|| Choice::new(&["--core", "--supported-set"]).unwrap()),
                reply.map(str::as_bytes),
                &mut out,
            )
            .unwrap();
            let shown = String::from_utf8(out).unwrap();
            assert_eq!(shown.contains("Choose "), reply.is_some());
            assert_eq!(shown.contains("--supported-set"), multiple);
            selection
        };
        for reply in [None, Some(""), Some("\n"), Some("bad\n\n")] {
            assert_eq!(ask(reply, true), None);
        }
        assert_eq!(ask(Some("1\n"), true).unwrap(), ["--core"]);
        assert_eq!(
            ask(Some("2\n"), true).unwrap(),
            ["--core", "--supported-set"]
        );
        assert_eq!(ask(Some("2\n"), false), None);
    }
}

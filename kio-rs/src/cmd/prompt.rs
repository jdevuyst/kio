//! Terminal questions shared by setup and dependency commands.

use std::io::{self, IsTerminal, Write};

pub(super) fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal()
}

pub(super) fn ask(label: &str, default: &str) -> io::Result<Option<String>> {
    if default.is_empty() {
        eprint!("{label}> ");
    } else {
        eprint!("{label} [{}] ", default.escape_debug());
    }
    io::stderr().flush()?;
    let mut text = String::new();
    if io::stdin().read_line(&mut text)? == 0 {
        return Ok(None);
    }
    let answer = text.trim();
    Ok(Some(
        if answer.is_empty() { default } else { answer }.to_owned(),
    ))
}

pub(super) fn confirm(label: &str, default: bool) -> io::Result<Option<bool>> {
    loop {
        let Some(answer) = ask(label, if default { "Y/n" } else { "y/N" })? else {
            return Ok(None);
        };
        match answer.to_ascii_lowercase().as_str() {
            "yes" | "y" => return Ok(Some(true)),
            "no" | "n" => return Ok(Some(false)),
            "y/n" => return Ok(Some(default)),
            _ => eprintln!("Please enter y or n."),
        }
    }
}

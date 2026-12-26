//! Read-only user settings shared by the CLI and saved-file sessions.
use crate::exit_code::ExitCode;
use crate::path_display::report_path;
use serde::Deserialize;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

fn print_help(operation: Option<&str>) {
    let body = match operation {
        Some("path") => {
            "Usage: kio config path

Print the absolute path of your settings file without reading it.
The file need not exist."
        }
        Some("show") => {
            "Usage: kio config show

Print the settings for a new session as TOML, including defaults.
This does not change a running session."
        }
        _ => {
            "Usage: kio config <path|show>

Subcommands:
  path    Print the location of the user settings file, even if absent.
  show    Print the settings for a new session, including defaults."
        }
    };
    let errors = match operation {
        Some("path") => "2 for invalid arguments.",
        _ => {
            "2 for invalid arguments or an invalid or unreadable\nsettings file when using `show`."
        }
    };
    let help = format!(
        "{body}

No files are created or changed. See {{base}}/docs/guides/settings.md.

Exit codes (per {{base}}/specs/exit-codes.md): 0 on success, 1 if the
settings directory cannot be located, {errors}

See {{base}}/specs/cli.md#kio-config for full command behavior."
    );
    crate::help::print(&help, false);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct IdleTimeout(Duration);

#[cfg(any(unix, windows))]
impl IdleTimeout {
    pub(super) fn duration(self) -> Duration {
        self.0
    }

    pub(super) fn configured() -> Result<Self, String> {
        let path = crate::user_paths::settings()
            .ok_or_else(|| "cannot locate your settings directory".to_owned())?;
        Ok(read(&path)?.linger.idle_timeout)
    }
}

impl Default for IdleTimeout {
    fn default() -> Self {
        Self(Duration::from_secs(600))
    }
}

impl FromStr for IdleTimeout {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        const INVALID: &str =
            "expected a positive whole number followed by s, m or h (for example, 10m)";
        let Some((&unit, digits)) = s.as_bytes().split_last() else {
            return Err(INVALID);
        };
        let factor = match unit {
            b's' => 1,
            b'm' => 60,
            b'h' => 3600,
            _ => return Err(INVALID),
        };
        if !digits.iter().all(u8::is_ascii_digit) {
            return Err(INVALID);
        }
        let secs = s[..digits.len()]
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_mul(factor))
            .filter(|&n| n > 0)
            .ok_or(INVALID)?;
        Ok(Self(Duration::from_secs(secs)))
    }
}

impl TryFrom<String> for IdleTimeout {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl fmt::Display for IdleTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.0.as_secs();
        if n.is_multiple_of(3600) {
            write!(f, "{}h", n / 3600)
        } else if n.is_multiple_of(60) {
            write!(f, "{}m", n / 60)
        } else {
            write!(f, "{n}s")
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Settings {
    linger: Linger,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Linger {
    idle_timeout: IdleTimeout,
}

fn read(path: &Path) -> Result<Settings, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(format!("cannot read {}: {e}", report_path(path))),
    };
    toml::from_str(&text).map_err(|e| {
        let line = e
            .span()
            .map(|range| {
                let n = text.as_bytes()[..range.start]
                    .iter()
                    .filter(|&&b| b == b'\n')
                    .count()
                    + 1;
                format!(":{n}")
            })
            .unwrap_or_default();
        format!(
            "{}{}: {}",
            report_path(path),
            line,
            e.message().escape_debug()
        )
    })
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        print_help(args.first().map(String::as_str));
        return ExitCode::Success;
    }
    let cmd = match args {
        [cmd] if matches!(cmd.as_str(), "path" | "show") => cmd.as_str(),
        _ => {
            eprintln!("Usage: kio config <path|show>");
            return ExitCode::Usage;
        }
    };
    let Some(path) = crate::user_paths::settings() else {
        eprintln!("error: cannot locate your settings directory");
        return ExitCode::Internal;
    };
    if cmd == "path" {
        println!("{}", path.display());
    } else {
        match read(&path) {
            Ok(settings) => println!("linger.idle_timeout = \"{}\"", settings.linger.idle_timeout),
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::Usage;
            }
        }
    }
    ExitCode::Success
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_do_not_write_and_only_default_missing_values() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("settings.toml");
        assert_eq!(read(&file).unwrap().linger.idle_timeout.to_string(), "10m");
        assert!(!file.exists());
        for (body, want) in [
            ("", 600),
            ("[linger]", 600),
            ("linger.idle_timeout = \"2h\"", 7200),
            ("[linger]\nidle_timeout = '12s'", 12),
        ] {
            fs::write(&file, body).unwrap();
            assert_eq!(read(&file).unwrap().linger.idle_timeout.0.as_secs(), want);
            assert_eq!(fs::read_to_string(&file).unwrap(), body);
        }
        assert!(read(root.path()).is_err());
    }

    #[test]
    fn reject_unknown_keys_and_invalid_or_repeated_settings() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("settings.toml");
        for body in [
            "timeout = '1h'",
            "linger.idle_time = '1m'",
            "linger.idle_timeout = 10",
            "linger.idle_timeout = '0s'",
            "[linger]\nidle_timeout='1s'\nidle_timeout='2s'",
            "[broken",
        ] {
            fs::write(&file, body).unwrap();
            let error = read(&file).err().expect("invalid input");
            assert!(error.contains("settings.toml"), "{error}");
        }
    }

    #[test]
    fn duration_syntax_is_exact_and_round_trips() {
        for bad in [
            "",
            "s",
            "10",
            "0s",
            "0m",
            "00h",
            "1d",
            "-2m",
            "+1h",
            "1s ",
            "1.5h",
            " 1h",
            "1µ",
            "18446744073709551616s",
            "18446744073709551615h",
        ] {
            assert!(bad.parse::<IdleTimeout>().is_err(), "{bad}");
        }
        for good in ["1s", "30m", "60s", "1h", "18446744073709551615s"] {
            let t = good.parse::<IdleTimeout>().unwrap();
            assert_eq!(t.to_string().parse(), Ok(t));
        }
    }
}

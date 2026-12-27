# Kio settings

Run `kio config path` to find your settings file. The command prints the
path even on a fresh installation. Create the parent directory and
`settings.toml` there if you want to change a default. The file applies
to your user account across projects.

| Platform | Default file |
| --- | --- |
| Linux | `~/.config/kio/settings.toml` |
| macOS | `~/Library/Application Support/kio/settings.toml` |
| Windows | `%APPDATA%\kio\settings.toml` |

On Linux, an absolute `XDG_CONFIG_HOME` replaces `~/.config`. Use the
path printed by Kio if your system puts these folders elsewhere.

## Keep analysis available between commands

By default, a session started with `--linger` exits after ten minutes
without a request. To make that five minutes, put this in `settings.toml`.

```toml
linger.idle_timeout = "5m"
```

Use a positive whole number followed by `s` for seconds, `m` for minutes
or `h` for hours. For example, `"90s"` means a minute and a half.

Run `kio config show` to check the result. It prints the settings a new
session would use. If you made a mistake, the error identifies the file
and, when available, the line to fix. You can remove the setting to
restore the default.

The timeout only applies when you ask Kio to linger. Try these commands
at the package root, starting with no running session.

```sh
kio check --linger
kio check --linger=1h
kio check --linger
kio check
```

The first check starts a session with the five-minute timeout. The second
changes it to an hour. The third keeps that hour and starts the countdown
again when the check finishes. The last check runs independently and
leaves the timer alone. Your settings file still says five minutes.

To ask about a call after checking the project, try
`kio query --linger hover src/orders.kio 12:8` with the file and position
of the call. To follow the file as you edit, use
`kio view --linger src/orders.kio 12:8`. You can also run `kio repl --linger` in the same directory. The REPL can
reuse work from your checks when loading saved modules. Leave the prompt
open as long as you like. If the session expires, you keep your place
and the REPL can start another session when it refreshes.

See the [command reference](../../specs/cli.md#user-settings) for the
accepted durations and the rules for reading settings.

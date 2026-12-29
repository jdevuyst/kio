# Installing Kio from source

Build the `kio` binary and the VS Code extension from the same checkout.
The binary needs Rust. The extension needs Node.js and the Tree-sitter CLI.

Install the [native prerequisites](../../INSTALL.md#native-prerequisites).
From the repository root, run the following commands in a POSIX shell
or Git Bash on Windows. The first builds the launcher. Press Enter to
skip the optional setup menu. The second installs just the tools used here.

```sh
sh ci/bootstrap.sh &&
  ci/target/debug/kio-ci toolchain install rust,js --helpers=tree-sitter
```

On Windows you can also [bootstrap with PowerShell](../../INSTALL.md#build-the-ci-launcher-on-windows).
Rust setup is supported there and Node.js setup is best-effort.
The installer keeps Rust and Node.js in the project store and Tree-sitter
in the general mise store. The commands below select those tools without
changing your shell profile.

The extension build runs `tree-sitter build --wasm`, which also needs the WASI SDK. Tree-sitter downloads it on first use unless it is already cached or supplied through `TREE_SITTER_WASI_SDK_PATH`, so allow network access for that first build. See [Tree-sitter's Wasm build instructions](https://tree-sitter.github.io/tree-sitter/cli/build.html#-w--wasm). Installing the extension requires VS Code's `code` command on your `PATH`.

## Building the `kio` binary

The `kio` binary is produced by the Rust crate in `kio-rs/`. From the repository
root, build it in the selected Rust environment:

```sh
ci/target/debug/kio-ci exec --toolchain=rust -- cargo build --manifest-path kio-rs/Cargo.toml --release --bin kio
```

The compiled binary lands at `kio-rs/target/release/kio`.

The default Cargo features — `surface`, `prime`, `lsp`, `repl`, `parallel`, and `cli` — include `lsp`, which provides the `kio lsp` subcommand the editor spawns to serve diagnostics and other language features. If you build with `--no-default-features` for a trimmed binary, include `lsp` (for example `--no-default-features --features surface,cli,lsp`) for editor language features.

The user-facing surface of the language server is documented in [`specs/cli.md` § `kio lsp`](../../specs/cli.md#kio-lsp).

## Installing the VS Code extension from source

Run these commands from the repository root. In Git Bash on Windows,
replace `npm` with `npm.cmd` in both commands that use it. The
`package` script builds the extension and creates `kio.vsix`.

```sh
ci/target/debug/kio-ci exec --toolchain=js --helpers=tree-sitter -- npm --prefix tools/vscode-kio ci &&
  ci/target/debug/kio-ci exec --toolchain=js --helpers=tree-sitter -- npm --prefix tools/vscode-kio run package &&
  code --install-extension tools/vscode-kio/kio.vsix
```

The extension always provides syntax highlighting, and adds diagnostics plus the rest of the language-server features once it finds a `kio` binary to spawn. For how the highlighting layers and the language-server client fit together, see [`tools/vscode-kio/README.md`](../../tools/vscode-kio/README.md).

## Pointing the extension at your binary

The extension looks for the `kio` binary in three places, in this order:

1. The `kio.server.path` user setting.
2. The `KIO_BIN` environment variable.
3. `kio` on your `PATH`.

The first nonempty explicit selection wins; otherwise the extension searches `PATH`. If the binary you built is outside your `PATH`, set `kio.server.path` to its absolute location in your VS Code settings:

```jsonc
"kio.server.path": "/absolute/path/to/kio-rs/target/release/kio"
```

Changing `kio.server.path` restarts the language server with the selected binary.
In a remote workspace or Codespace, the path names a binary in that environment.
An invalid explicit setting or `KIO_BIN` prevents fallback to another compiler.

The Kio language status shows whether the server is starting, connected, or
unavailable. **Kio: Restart Language Server** retries with the current settings;
**Kio: Show Language Server Output** opens startup and failure details. After
changing the extension host's environment, reload the window so it inherits
those changes. Browser-only extension hosts provide highlighting and display
that mode without an installation warning; a browser connected to a remote
Node workspace can run the language server there.

An unavailable compiler or a server that cannot start produces an actionable
notification. Unexpected exits receive a bounded automatic retry; repeated
failures leave an unavailable status and a manual retry action. Dismissing a
notification keeps the status and Output commands available. Ordinary source
diagnostics and differing compiler version numbers do not produce availability
warnings. The `kio.trace.server` setting enables additional protocol logging;
its default is `off`, and verbose traces can include source text.

## Format on save

Open the Command Palette and choose **Preferences: Open User Settings (JSON)** to edit `settings.json`. For project-specific settings, choose **Preferences: Open Workspace Settings (JSON)** instead.

To format Kio files automatically when saving, merge the following into `settings.json`. Keep your other settings; if `"[kio]"` already exists, add the two entries to that section.

```jsonc
{
  "[kio]": {
    "editor.defaultFormatter": "kio-lang.kio",
    "editor.formatOnSave": true
  }
}
```

Formatting is served by `kio lsp`, so this requires a resolvable `kio` binary (set via any of the three discovery rules above). In highlighting-only mode — when no binary is found — there is no formatter to invoke. The formatter mirrors the standalone [`kio fmt`](../../specs/cli.md#kio-fmt) command.

## See also

- [`INSTALL.md`](../../INSTALL.md) — the pinned toolchain and local setup paths.
- [`CONTRIBUTING.md`](../../CONTRIBUTING.md) — the contribution workflow.
- [`tools/vscode-kio/README.md`](../../tools/vscode-kio/README.md) — the extension's features, requirements, and editor settings.
- [Shell completions for `kio`](shell-completions.md) — generating and installing a completion script for your shell.
- [`specs/cli.md`](../../specs/cli.md) — the CLI reference, including `kio lsp` and `kio fmt`.

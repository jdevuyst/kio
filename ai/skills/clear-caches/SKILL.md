---
name: clear-caches
description: Inspect or clear selected Kio package, test-runner, build, proof and toolchain download caches, including a guarded worktree wipe.
allowed-tools: Bash
---

# Clear caches (kio)

Use the [cache inventory](../../topics/caches.md) to identify the requested
stores and any exclusions. Apply [resource checks](../free-disk-space/SKILL.md#before-removal)
to each selected path. For a space goal, start with [free-disk-space](../free-disk-space/SKILL.md).
Keep per-run output separate from shared caches. For a leftover native
compile run's typed cache, use [run cleanup](../clear-worktrees/SKILL.md).

For unusual cache roots or offline holds, check the
[cleanup notes](../../topics/scratchpad.md#cleanup-notes) and update them
when the retained data changes.

The repo-wide cache index — every cache, its blast radius, and its owning doc — is [`ai/topics/caches.md`](../../topics/caches.md); this skill is the clearing procedure for the worktree-local family plus the deliberate machine-wide steps below.

Emission cases deliberately create their build tree and `--cache-base` under the orchestrator temporary root, then remove them with that run. They leave no `test-data/emissions/**/workdir/out/` tree and never use the shared runner artifact cache, so this skill has no emission path to clear.

## Worktree-local vs. shared

Four storage scopes have different blast radii:

Use `kio cache info pkg` to identify the configured package caches and
`kio cache gc pkg --dry-run` to preview collection. Confirm scope when
packages share a cache root. Exclude `dep` from worktree cleanup. Explicit
shared-download cleanup needs permission to lose offline copies. Preview
only the requested selectors with `kio cache clear NAME... --dry-run`.

- **Worktree-local** — `kio-rs/target/` and the other Cargo `target/` dirs, the kio **build** cache (`out/.kio-cache/` inside each workdir, cleared per-package by `kio cache clear pkg`), the golden / POC `out/` trees, and `node_modules` / tree-sitter build. Check for redirects, links, user files and active consumers before choosing any of these paths.
- **Shared, machine-wide** — the test-runner **artifact** cache (`KIO_TEST_RUNNER_BUILD_CACHE_DIR`), which the orchestrators default to `$XDG_CACHE_HOME/kio/<suite>/` (else `~/.cache/kio/<suite>/`) so sibling worktrees reuse one cache. Clearing it affects **every** parallel worktree, exactly like clearing `~/.cache/sccache`. It is content-addressed (a stale entry is never *wrong*, only disk) and self-bounding (size-LRU), so manual clearing is rarely warranted — disk pressure only. The default run **does not touch it**; see § Shared test-runner artifact cache below for the deliberate, separate step.
- **Shared within this repository** — immutable CI-scheduler binaries and their keyed Cargo targets live below the Git common directory, so sibling worktrees reuse the exact helper build. The default run **does not touch them**; see § Shared scheduler bootstrap cache below.
- **Docker daemon state** — local devcontainer images and BuildKit layer cache live under the Docker daemon's storage root, outside the checkout, and are shared by every Docker build using that daemon. The default run **does not touch Docker**; see § Docker / BuildKit cache below for the deliberate, separate step.

## Scope

The default run is worktree-local only. **Never** touches:

- `~/.cargo/registry/`, `~/.cargo/git/`, `~/.npm/`, `~/.cache/sccache/` — out of repo. Slower to re-download / re-populate and not the source of worktree-local disk pressure.
- `~/.cache/tree-sitter/wasi-sdk/` — machine-shared downloaded SDK, outside the default worktree wipe; see [`local-tools.md`](../../topics/local-tools.md#tree-sitter-webassembly-builds).
- `.toolchains/` and any explicit `KIO_TOOLCHAINS_ROOT` — installed compilers,
  runtimes and manager state share this store with regenerable download caches.
  They are outside the default wipe, including when the root is checkout-local.
  An explicit shared root can serve other worktrees. For downloads use [toolchain downloads](#toolchain-downloads). For installed
  versions use [clear-unused-toolchains](../clear-unused-toolchains/SKILL.md). Check
  [local-tools.md](../../topics/local-tools.md#toolchains-on-path-selected-execution-environments)
  and [INSTALL.md](../../../INSTALL.md#tool-ownership-and-storage).
- The shared test-runner artifact cache under `~/.cache/kio/` (or `$XDG_CACHE_HOME/kio/`) — machine-wide, shared across worktrees; clearing it is a separate explicit step (below), not part of the default wipe.
- The CI scheduler bootstrap cache below the Git common directory — shared by sibling worktrees; clearing it is a separate explicit step (below), not part of the default wipe.
- Docker images and BuildKit cache — daemon-wide, shared across builds; clearing them is a separate explicit step (below), not part of the default wipe.
- Sibling worktrees of this checkout (`git worktree list` enumerates them) — they have their own `target/` and `out/` trees; wiping theirs could disrupt parallel work.

## What it clears

| Path | What rebuilds it |
| --- | --- |
| `kio-rs/target/` | `cargo build` against `~/.cargo/registry/` (local). |
| `scratchpad/reports/*/run-*/work/` and older `target/reports/*/run-*/work/` | [Coverage builds](../clear-scratchpad-output/SKILL.md) contain instrumented binaries. Preserve active and incomplete runs. After diagnosis and verification of retained profiles and exports, reclaim the isolated build separately from the evidence. |
| `kio-rs/fuzz/target/` (if present) | Stable `kio-ci report run fuzz` build output. |
| `kio-repl-wasm/target/` | Native and WebAssembly builds in that workspace. |
| `ci/target/` | Cargo builds of the CI workspace. Keep executables used by live jobs. |
| `ci/infra/kio-ci-scheduler-rs/target/` | `cargo build` in the crate. |
| `ci/infra/kio-gen-rs/target/` | `cargo build` in the crate. |
| `ci/infra/kio-prime-check-rs/target/` | `cargo build` in the crate. |
| `ci/infra/kio-test-runner-rs/target/` | `cargo build --no-default-features --features {js,rust}` per the hygiene script. |
| `.kio-cache/` (`goldens/`, `kio-gen/`, `kiodoc/`, `poc/`) | Worktree-pinned runner artifacts plus default persistent Dynamic-Prime driver publication under `goldens/dyn-load-prime-driver/`. Content-addressed; re-warms on demand. Distinct from the shared runner cache under `~/.cache/kio/`. |
| `test-data/goldens/**/out/` (incl. the kio build cache `out/.kio-cache/`) | Re-created on next `kio build` per golden. |
| `test-data/poc/**/out/` (incl. the kio build cache `out/.kio-cache/`) | Re-created on next `kio build` per POC. |
| `tools/highlight-agreement-js/node_modules/` | `npm install` against `~/.npm` (local). |
| `website/node_modules/` | `npm install`. |
| `tools/vscode-kio/node_modules/` | `npm install`. |
| `tools/tree-sitter-kio/node_modules/` | `npm install`. |
| `tools/tree-sitter-kio/build/` | `npm install` plus the tree-sitter regen step. |

## Distribution builds

Inspect `kio-rs/dist/target/` separately. The [distribution wrapper](../../../kio-rs/dist/Cargo.toml)
has its own Cargo workspace. Check the effective target directory and
any overrides. Keep release artifacts, manifests, signatures and inputs
for verification or retries. Exclude this directory from the bulk wipe.
If the whole target directory holds only disposable local builds and
passes the [resource checks](../free-disk-space/SKILL.md#before-removal),
run `kio-ci exec cargo clean --manifest-path kio-rs/dist/Cargo.toml`
from the repository root. Measure the space recovered.

## Preflight

This shell preflight protects the **bulk wipe** below and the shared
scheduler wipe. For targeted cleanup use the [per-resource checks](../free-disk-space/SKILL.md#before-removal)
instead. A live job elsewhere does not block removing verified independent
data. A quiet snapshot alone never authorizes deletion.

For a bulk wipe, check every target and exclude any user, linked, mounted,
shared, active or pending data. If any path is uncertain, skip the bulk
command and handle eligible resources individually. The snapshot below
blocks the bulk command when a build, test or ambiguous process could
overlap it. It correlates process names and arguments in one snapshot,
including truncated Linux names and shell invocations. If inspection fails,
skip the wipe. Recheck ownership and use immediately before proceeding.

```sh
ci_script='(([^[:space:]]*/)?[c]i/[a]ll[.]sh|([.]/)?[a]ll[.]sh)([[:space:]]|$)'
ci_mention="(^|[[:space:]])$ci_script"
box_shell_pattern="(^|[[:space:]])([^[:space:]]*/)?(busy|toy)[b]ox[[:space:]]+[^[:space:]]*[s]h([[:space:]]+[^[:space:]]+)*[[:space:]]+$ci_script"
scheduler_pattern='(^|[[:space:]])([^[:space:]]*/)?[k]io-ci-scheduler([.]exe)?([[:space:]]|$)'

for process_tool in ps grep; do
  if ! command -v "$process_tool" >/dev/null 2>&1; then
    printf 'clear-caches: refusing — %s is unavailable, so active builds cannot be checked.\n' "$process_tool" >&2
    exit 1
  fi
done

ps_status=0
process_table=$(ps -Aww -o pid= -o ucomm= -o args= 2>/dev/null) || ps_status=$?
if [ "$ps_status" -ne 0 ] || [ -z "$process_table" ]; then
  printf 'clear-caches: refusing — process inspection failed (ps snapshot status %s).\n' "$ps_status" >&2
  exit 1
fi

inspection_status=0
process_ifs=$(printf ' \011')
printf '%s\n' "$process_table" |
  while IFS="$process_ifs" read -r process_pid process_name process_args; do
    case $process_pid in
      ''|*[![:digit:]]*) exit 11 ;;
    esac
    [ -n "$process_name" ] && [ -n "$process_args" ] || exit 11

    case $process_name in
      [c]argo|[k]io-ci|[k]io-ci[.]exe|[k]io-ci-scheduler|[k]io-ci-scheduler[.]exe|[k]io-test-runner|[k]io-test-runner-*) exit 10 ;;
      [k]io-ci-schedule) process_pattern=$scheduler_pattern ;;
      [s]sh|[s]sh[[:digit:]]*|[s]sh[.-][[:digit:]]*|\
      [r]sh|[r]sh[[:digit:]]*|[r]sh[.-][[:digit:]]*|\
      [a]utossh|[a]utossh[[:digit:]]*|[a]utossh[.-][[:digit:]]*) continue ;;
      [b]usybox|[t]oybox) process_pattern=$box_shell_pattern ;;
      *[s]h|*[s]h[[:digit:]]*|*[s]h[.-][[:digit:]]*) process_pattern=$ci_mention ;;
      *) continue ;;
    esac

    process_grep_status=0
    printf '%s\n' "$process_args" | grep -Eq "$process_pattern" ||
      process_grep_status=$?
    case $process_grep_status in
      0) exit 10 ;;
      1) ;;
      *) exit 11 ;;
    esac
  done ||
  inspection_status=$?

case $inspection_status in
  0) ;;
  10)
    printf '%s\n' 'clear-caches: refusing — a build or test process is active. Skip bulk removal and check individual resources.' >&2
    exit 1
    ;;
  *)
    printf '%s\n' 'clear-caches: refusing — process inspection failed while correlating process details.' >&2
    exit 1
    ;;
esac
```

## Run

Use this only for an authorized whole-worktree cache wipe after preflight. Report target sizes and the change in available space.

Skip the bulk command for links or redirected parents. Remove a link itself only as a separately authorized action. Never follow it into shared storage.

```sh
REPO_ROOT=$(git rev-parse --show-toplevel) || exit 1
cd "$REPO_ROOT" || exit 1

available_kib() {
  LC_ALL=C df -Pk . | awk 'NR == 2 && $4 ~ /^[0-9]+$/ { print $4; ok = 1 }
                          END { if (!ok) exit 1 }'
}
before_avail=$(available_kib) || exit 1

# Measure each target, including workdirs with spaces in their paths.
set -- \
  kio-rs/target kio-rs/fuzz/target kio-repl-wasm/target \
  ci/target ci/infra/kio-ci-scheduler-rs/target ci/infra/kio-gen-rs/target \
  ci/infra/kio-prime-check-rs/target ci/infra/kio-test-runner-rs/target \
  .kio-cache tools/highlight-agreement-js/node_modules website/node_modules \
  tools/vscode-kio/node_modules tools/tree-sitter-kio/node_modules tools/tree-sitter-kio/build
for target do
  if [ -e "$target" ] || [ -L "$target" ]; then du -sh "$target"; fi
done
find test-data/goldens test-data/poc -type d -name out -prune -exec du -sh {} +

rm -rf "$@"
find test-data/goldens test-data/poc -type d -name out -prune -exec rm -rf {} +

after_avail=$(available_kib) || exit 1
printf 'clear-caches: available space changed by %s bytes\n' "$(( (after_avail - before_avail) * 1024 ))"
df -Pk .
```

## Shared test-runner artifact cache

The Linux `devcontainer-lifecycle` check also caches VS Code Server
archives in `$XDG_CACHE_HOME/kio/devcontainer/` or
`~/.cache/kio/devcontainer/`. Inspect `vscode-server-linux-{x64,arm64}.tar.gz`
and private `.download-*` directories separately from runner artifacts.
When no lifecycle check is using them, stale partial downloads and
unneeded archives are disposable. A cold run needs network access.

Start with [read-only inspection](../../../ci/README.md#inspect-shared-runner-caches).

```sh
kio-ci cache info
kio-ci cache info --suite=goldens --backend=rust
kio-ci cache path --suite=goldens --backend=rust
```

For an override pass the same `--cache-base=DIR` as the suite's test run. Check for
sibling worktrees using the reported paths. Library and driver totals
describe published files. The other bytes include metadata, partial
builds and unrelated files. A size report grants no deletion authority.

Native runner invocations and the shell orchestrators back the test-runner artifact cache (`KIO_TEST_RUNNER_BUILD_CACHE_DIR`) with a machine-stable shared root so sibling worktrees reuse compiled binaries:

- Location: `$XDG_CACHE_HOME/kio/` when `XDG_CACHE_HOME` is set, else `~/.cache/kio/`, with a `<suite>/<target>/` subtree per corpus + impl-target.
- Knobs: `KIO_TEST_RUNNER_BUILD_CACHE_SIZE` (the size-LRU byte budget the orchestrators default; lower it to evict harder under disk pressure) and `KIO_TEST_RUNNER_BUILD_CACHE_DIR` (the root itself). See [`ai/topics/local-tools.md`](../../topics/local-tools.md) § Compiler cache.

The shared cache is content-addressed and size-bounded. Clearing it costs
every consumer a warm build. Reserve it for disk pressure or an explicit
request. Apply the [resource checks](../free-disk-space/SKILL.md#before-removal)
to the selected entries across worktrees. Keep anything a running or
pending job may use. Unrelated CI can continue while authorized cleanup
of independent, idle entries proceeds.

Select one runner suite at a time. The parent also holds `git-deps`, which
can contain the only offline copy of a dependency or license catalog.
Never remove the parent. Preview [runner cleanup](../../../ci/README.md#reclaim-runner-artifacts)
for the selected backend. Use the same `--cache-base` as for inspection.

```sh
kio-ci cache gc --suite=goldens --backend=rust --dry-run
kio-ci cache clear --suite=goldens --backend=rust --dry-run
```

Choose `gc` to enforce each toolchain partition's size budget or `clear`
to reclaim its idle artifacts. Omit `--dry-run` for the authorized action.
Report the actual bytes reclaimed and any skips. Status 1 means a selected
entry was busy, changed or unavailable. Reinspect before retrying. Older
caches without the access lock need separate ownership and activity
checks. Never escalate a partial cleanup to deleting the whole suite.

## Earlier scheduler bootstrap cache

Check for keyed binaries and Cargo targets left by the shell launcher
below `<git-common-dir>/kio-ci-scheduler/`. The cache is rebuildable but
shared by every worktree registered to the repository. Clear it only under disk
pressure, after checking consumers across worktrees and passing the bulk
preflight:

```sh
repo_root=$(git rev-parse --show-toplevel)
git_common=$(git -C "$repo_root" rev-parse \
  --path-format=absolute --git-common-dir) || exit $?
case "$git_common" in
  /*) ;;
  [A-Za-z]:[\\/]*)
    command -v cygpath >/dev/null 2>&1 || {
      printf '%s\n' 'clear-caches: cygpath is required on Windows.' >&2
      exit 2
    }
    git_common=$(cygpath -u "$git_common") || exit $?
    ;;
  *)
    printf 'clear-caches: non-absolute Git common directory: %s\n' \
      "$git_common" >&2
    exit 2
    ;;
esac
scheduler_cache=$git_common/kio-ci-scheduler
du -sh "$scheduler_cache" 2>/dev/null || true
rm -rf "$scheduler_cache"
```

The next scheduler entry point rebuilds one exact key before fan-out. This step
does not touch worktree-local Cargo targets or the machine-wide sccache.

## Shared Git downloads

Git dependencies and the Choose a License catalog use the per-user
`git-deps` store under `KIO_CACHE_HOME`, `XDG_CACHE_HOME/kio` or
`HOME/.cache/kio`. Keep this separate from worktree cleanup. A mirror
may serve several projects. To inspect one, use `kio cache path dep/repo/<id>`.
Use `kio cache info dep` to see which repositories and checkouts are
shared. Preview collection with `kio cache gc dep --dry-run`. Treat
both age and size collection as potential loss of offline data.
Only clear a selected mirror with authority to lose its offline contents.
The license list prints its specific selector. Preserve unrelated mirrors,
checkouts and project files. Use an isolated store for tests and audits.

Inspect the actual store for older layouts that the CLI reports as unrelated.
Identify any old Kio checkout from its recorded revision, contents and
repository metadata. Verify whether the repository or checkout holds unique
data before considering a removal. Keep unidentified files intact.

## Toolchain downloads

Follow [tool ownership](../../../INSTALL.md#tool-ownership-and-storage)
through the actual installer and its delegated managers. Check the selected
`KIO_TOOLCHAINS_ROOT` or checkout default and user stores separately. Measure
download-only caches, including manager caches outside the checkout.
Distinguish verified downloads from installations, active SDKs, metadata,
locks and offline inputs. Check installer and consumer activity across
worktrees and pending tests. Preview the exact paths and redownload costs.
Use the manager's scoped cache operation or remove only verified disposable
downloads within scope. Never use whole-store removal as cache cleanup.
Verify existing installations offline before and after cleanup. Check the
remaining tools in every affected environment and report actual recovery.
For a shared tool store, `setup.lock/pid` identifies the setup process.
The native manager stages `mise` or `mise.exe` inside that lock. Preserve
the directory during setup. After interruption, verify the owner and
any download children are gone on the execution host. Remove only a
confirmed abandoned staging file, PID file and empty lock directory.
Route installed versions to [clear-unused-toolchains](../clear-unused-toolchains/SKILL.md).
This includes the executable helpers that `wasm-pack` installs in its cache.

## Other cache owners

For Lean, resolve the actual [cache root](../../topics/caches.md) and check
other proof users before clearing rebuildable imports. Keep shared Cargo
and npm homes, tree-sitter SDKs, compiler daemons and hosted CI caches
outside the worktree wipe. Follow [compiler cache rules](../../topics/local-tools.md#compiler-cache)
and respect explicit overrides. For short-lived runner compiler caches,
follow the owning run's [output procedure](../clear-worktrees/SKILL.md).

## Docker / BuildKit cache

Use [clear-container-resources](../clear-container-resources/SKILL.md)
on the verified engine host. Keep container state outside the worktree wipe.

## Report

After running, summarize for the user:

- Filesystem the wipe ran on (so they know whether `/tmp` / another mount stayed full).
- Bytes freed.
- Per-target sizes before the wipe (one line each), so the user can spot which cache was the biggest contributor.

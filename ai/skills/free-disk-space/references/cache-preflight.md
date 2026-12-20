# Checkout cleanup and runner examples

Use these examples with the [resource checks](../SKILL.md#before-removal).

## Preflight

This shell preflight protects the **bulk wipe** below. For targeted cleanup use the [per-resource checks](../SKILL.md#before-removal)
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
ci_script='(([^[:space:]]*/)?[c]i/[b]ootstrap[.]sh|([.]/)?[b]ootstrap[.]sh)([[:space:]]|$)'
ci_mention="(^|[[:space:]])$ci_script"
box_shell_pattern="(^|[[:space:]])([^[:space:]]*/)?(busy|toy)[b]ox[[:space:]]+[^[:space:]]*[s]h([[:space:]]+[^[:space:]]+)*[[:space:]]+$ci_script"
scheduler_pattern='(^|[[:space:]])([^[:space:]]*/)?[k]io-ci-scheduler([.]exe)?([[:space:]]|$)'

for process_tool in ps grep; do
  if ! command -v "$process_tool" >/dev/null 2>&1; then
    printf 'free-disk-space: refusing — %s is unavailable, so active builds cannot be checked.\n' "$process_tool" >&2
    exit 1
  fi
done

ps_status=0
process_table=$(ps -Aww -o pid= -o ucomm= -o args= 2>/dev/null) || ps_status=$?
if [ "$ps_status" -ne 0 ] || [ -z "$process_table" ]; then
  printf 'free-disk-space: refusing — process inspection failed (ps snapshot status %s).\n' "$ps_status" >&2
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
      [c]argo|[r]ustc|[k]io|[k]io-prime) exit 10 ;;
      [k]io-ci|[k]io-ci[.]exe|[k]io-ci-scheduler|[k]io-ci-scheduler[.]exe|[k]io-test-runner|[k]io-test-runner-*) exit 10 ;;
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
    printf '%s\n' 'free-disk-space: refusing — a build or test process is active. Skip bulk removal and check individual resources.' >&2
    exit 1
    ;;
  *)
    printf '%s\n' 'free-disk-space: refusing — process inspection failed while correlating process details.' >&2
    exit 1
    ;;
esac
```

## Run

Use the [checkout commands](../../../../ci/README.md#clean-a-checkout).
Inspect `kio-ci clean`, then preview the authorized scope with
`kio-ci clean build cases --dry-run`. Select just `build` or `cases` when
only one is needed. Use `kio-ci cache clear cases --dry-run` for just
the private case caches. Let the launcher find a compatible compiler.
Set `KIO_BIN` only to select a specific one.
Review reported paths and retained items. Never substitute a recursive
deletion of fixture `out/` directories. Keep the running launcher,
distribution output, custom paths, scratchpad and shared stores.

For an authorized combined cleanup after the checks above, measure available
space before and after. A nonzero result can mean some files were retained.
Inspect the diagnostics and report incomplete cleanup.

```sh
REPO_ROOT=$(git rev-parse --show-toplevel) || exit 1
cd "$REPO_ROOT" || exit 1

available_kib() {
  LC_ALL=C df -Pk . | awk 'NR == 2 && $4 ~ /^[0-9]+$/ { print $4; ok = 1 }
                          END { if (!ok) exit 1 }'
}
before_avail=$(available_kib) || exit 1

cleanup_status=0
kio-ci clean build cases || cleanup_status=$?

after_avail=$(available_kib) || exit 1
printf 'free-disk-space: available space changed by %s bytes\n' "$(( (after_avail - before_avail) * 1024 ))"
df -Pk .
exit "$cleanup_status"
```

## Shared test-runner artifact cache

Use [runner inspection](../../../../ci/README.md#inspect-shared-runner-caches)
with the same `--cache-base` as the run when it has an override.

```sh
kio-ci cache info
kio-ci cache info --suite=goldens --backend=rust
kio-ci cache path --suite=goldens --backend=rust
```

Check consumers across worktrees. Prefer the narrowest
[runner operation](../../../../ci/README.md#reclaim-runner-artifacts) that
meets the request. Review `kio-ci cache clear runners --dry-run` only for
an authorized sweep of all runner partitions.

```sh
kio-ci cache gc --suite=goldens --backend=rust --dry-run
kio-ci cache clear --suite=goldens --backend=rust --dry-run
```

Omit `--dry-run` for the authorized action. Reinspect busy or skipped
entries before retrying. Preserve unrelated files and offline copies.

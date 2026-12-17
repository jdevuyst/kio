---
name: run-container-ci
description: Run Kio checks in a local or SSH-hosted container, with exhaustive case and backend coverage by default or a requested subset.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Run Kio CI in a container

Use [local CI](../../topics/local-ci.md) for test selection and result
interpretation. For an unqualified container gate, propose every case on
every applicable implementation with one sampled pinned endpoint per
baseline. Explain the cost and obtain the repository's full-matrix approval
unless the user already requested that scope. Preserve explicit narrower
requests, including those from [run-ci](../run-ci/SKILL.md). For a missing
backend, run the affected cases on that backend. Never silently narrow the
selection to tools found in the image.

## Locate the runner

Use the authorized host and engine. Read any [machine notes](../../topics/scratchpad.md#ci-machines)
in the initiating checkout. Verify the actual engine endpoint, OS, architecture,
[disk headroom](../../topics/local-performance.md#disk-headroom) and
available memory. Record the starting state of the engine and VM.
If the host is remote, run engine and filesystem checks over SSH there.
Keep the SSH target explicit. Check the remote working directory and
storage before transferring inputs. Bind sources and volumes on the engine host.
A client path may point elsewhere on that machine.

- Linux can use a native Linux container engine.
- On macOS use the available Linux VM or desktop engine. On Apple Silicon
  prefer native ARM64. Monitor free space on the physical host as well as
  inside the VM. Check swap activity and memory pressure before increasing
  concurrency.
- On Windows use Linux containers with a Linux filesystem for the checkout
  and build trees. Run POSIX commands inside Linux. Check path conversion,
  line endings, executable bits and symlinks across the client boundary.

Inspect the [published image](../../../.devcontainer/devcontainer.json).
Select a native platform and record the actual image digest. If a required
tool or version is unavailable, isolate that check on a suitable architecture
and report translation. Use a native runner when a check observes kernel or
process identity. Linux in a VM provides Linux evidence only.

## Prepare the inputs

Give the run a unique name and record its owner, host, checkout, container
and storage identifiers in its logs. Use a dedicated checkout with its own
Git metadata. For a local unpublished commit, a Git bundle of the selected
ref can be copied to the authorized runner and cloned there. Check what
history it includes before transfer. Never send unrelated refs, private
notes or credentials. Preserve requested working changes separately,
including intended new files, modes and symlinks. Confirm the commit, tree
and intended differences inside the container. A linked worktree's `.git`
file alone cannot supply the common Git directory.

Keep logs on persistent storage outside the disposable checkout. Use the
image's development account and check write access. Keep native builds and
tool stores separate across architectures.

Start a named container on the verified engine with a persistent log mount
and a private writable checkout. For example, with Docker and a prepared
Linux checkout, set `IMAGE` to the selected digest reference, `NAME` to a
unique run name and `SOURCE` and `LOGS` to absolute directories on the engine
host. Run this from a POSIX shell with those paths passed unchanged.

```sh
docker run -d --init --name "$NAME" --user vscode \
  --mount "type=bind,src=$SOURCE,dst=/work" \
  --mount "type=bind,src=$LOGS,dst=/results" \
  --workdir /work "$IMAGE" sleep infinity
```

Use an init process that reaps orphaned children. On other engines check
the equivalent of Docker's `--init`. Without it, a long-running command such
as `sleep` can leave exited children in a process group indefinitely.
The scheduler tests wait for those groups to disappear.

Check that the development account can read Git metadata and write in both
mounts. Use `docker exec` to run setup and the supervised gate there. Set
`RUN_DIR` under `/results`. A detached container keeps running independently
of the client. Record its ID and verify the actual gate process separately.
Keep host credentials and the engine socket outside the container.

Follow [installation](../../../INSTALL.md)
in the selected checkout. The development image uses `--minimal`. For the
full gate install `--core --supported-set` and prepare the pinned versions
with `--supported-set --for-tests`. Verify the core helpers, browser prerequisites,
proof tools and required test environments. On Linux, verify Lean and
Verus through `kio-ci toolchain verify --core` on the chosen architecture. Use the checkout's plan before
installing missing tools. For example, on a supported Linux runner inspect
`ci/target/debug/kio-ci toolchain plan --supported-set --for-tests`.
Confirm it includes every requested backend and endpoint. The image can
predate the checkout. Check [compiler cache readiness](../../topics/local-tools.md#compiler-cache)
in the actual gate environment.

## Run and recover

Use a [durable supervisor and exit record](../../topics/local-ci.md#durable-broad-runs)
on the execution host, independent of the terminal or SSH connection.
For the exhaustive default, use a fresh absolute `RUN_DIR` and run the
following command inside that procedure. Use the checkout's supported set to activate all Linux development tools.

```sh
ci=./ci/target/debug/kio-ci
settings=$("$ci" toolchain env --core --supported-set --format=sh) || exit 1
eval "$settings" || exit 1
"$ci" test run --all-cases --pinned-impls --all-impls --impl-version=sample \
  --keep-logs="$RUN_DIR/tasks"
```

For a narrower request, replace the gate arguments or use the exact
launcher command from [test selection](../../topics/local-ci.md#scoping-a-test-pass).
Read the selection and summary on stderr first. Use `--detailed` for
live per-check events when needed. For the run above, inspect new entries
in `$RUN_DIR/tasks/run.log` on the execution host. Retrieve individual
failures and `$RUN_DIR/tasks/exit`. Avoid transferring repeated copies
of successful output into the conversation. See
[how to follow a run](../../../ci/README.md#follow-a-run).

Record the command, inputs, tool versions and seeds. After a disconnect,
reconnect to the recorded host and check the same supervisor, container,
process and logs. An SSH exit status can reflect a lost connection. Verify
the gate's exit record, summary and actual coverage before claiming success.
If interrupted, identify completed and missing checks, preserve valid results
and rerun outstanding work with matching inputs. Identify combined evidence
and any gaps explicitly.

Collect and verify logs and results before teardown, including after failure
or cancellation. Follow [container cleanup](../free-disk-space/SKILL.md#containers-and-vms).
Report the runner and image, tested platforms, actual scope, any fallback,
results, reproduction commands, retained evidence and remaining resources.

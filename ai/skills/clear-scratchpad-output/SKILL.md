---
name: clear-scratchpad-output
description: Inspect private scratchpad storage and reclaim disposable generated output from finished work. Protect archives, evidence and notes.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Clear scratchpad output

Follow [local notes](../../topics/scratchpad.md) and the
[resource checks](../free-disk-space/SKILL.md#before-removal). On the machine
holding the notes, measure the actual checkout's scratchpad, including large
files, hidden entries and archived subdirectories. Avoid following links to
other storage. Report aggregate sizes without exposing private content.

Check the [owning record](../../topics/scratchpad.md#cleanup-notes) before
removing generated files. Preserve the note and update its references to
retired output. Follow records of [temporary recovery copies](../../topics/scratchpad.md#temporary-recovery-copies)
to the actual storage owner. Check whether retention still serves a purpose
and record any verified removal or remaining need.

Treat `scratchpad/orphaned/` as **report-only** unless the maintainer
specifically requests cleanup there. General cleanup authority, disk pressure
and age never suffice. Preserve retained proof and blog evidence. Protect
handwritten notes, decisions, issue material, drafts, handoffs, unique
outputs, requested logs, failed or resumable runs and anything unidentified.

For [retained CI logs](../../../ci/README.md#keep-run-logs) under
`runs/<run-id>/`, read the final `exit` and `run.log` together. Check
the PID on the execution host and outstanding work before retiring
any temporary files. Missing status is inconclusive. Keep requested
logs and caller-selected paths separate from disposable worker files.

For [optional reports](../../../ci/README.md#check-the-optional-reports)
under `scratchpad/reports/<report>/run-*/`, preserve findings, profiles,
triage and incomplete campaigns. Only reclaim reproducible coverage
builds under `work/` after checking the exported evidence and confirming
the run is idle. Keep the shared `mutation/in-place.lock` in place.
A `mutation-sources/` directory inside a report or older CI run holds original source files
from an interrupted in-place mutation test. Compare them with `kio-rs/`.
Keep them until restoration is verified and any concurrent edits are safe.

For [compiler traces](../../topics/local-performance.md), locate the
primary checkout's `scratchpad/ci/<machine>/scheduler/` or the recorded
`KIO_CI_SCHEDULE_DIR`. Match the run token under `debug/compiler-admission/`
to a finished trial. Check for writers across linked worktrees. Retire
only that trial's verified JSONL files once its diagnostic purpose is
served and any needed results are recorded. Leave locks, claims, feedback,
other trials and unknown entries alone. Never remove the queue itself.

For [scheduling history](../../topics/ci-development.md#scheduling-history)
check the checkout and machine first. Inspect regular files under
`scheduling/` without following links. Match the filename, format
and job timings to the runner. Leave pruning to the runner during
ordinary use. After checking for active readers and writers, completed
records can be retired as disposable data in an authorized cleanup.
For a leftover temporary file, verify the writer has exited and confirm
ownership from the run. Preserve unknown formats and unrelated files.

Trace a proposed deletion to its producer and finished task. Check incoming
references and the retention needs of audits, releases and retries. For an
identified, reproducible and disposable generated file in scope, recheck its
identity and users before removal. Never wipe a whole notes directory.
Route caches and container state through the
[cleanup inventory](../../topics/caches.md#cleanup-inventory). Measure actual
recovery and report what was preserved.

# Local working notes

Read this topic when working with `scratchpad/` or considering a reference to a local note.

Run `kio-ci scratchpad path` inside any worktree to locate shared notes.
It prints the absolute path under the primary checkout without creating
the directory. Keep temporary runs and reports local to the checkout
that produced them. If the launcher is unavailable, use the first
worktree in `git worktree list --porcelain` to identify the primary
checkout.

The scratchpad is gitignored. Choose descriptive names for local notes and follow the scratchpad creation rule in [AGENTS.md](../../AGENTS.md). A checkout may have no local notes. Record settled contracts in the relevant specifications. Retain private research or discussion for as long as it serves a purpose. Public issues, project documentation and commit messages must stand on their own. [Public-content guidance](no-leak.md)

Use the root README to help readers find local notes. Keep session handoffs, release decisions and their supporting records in `scratchpad/continue/`. Its README should let a fresh session locate the current handoff, check live work, and resume with the recorded approvals and holds.

Use `scratchpad/ai/` for an agent's own observations worth revisiting. Describe what was observed and where the evidence came from. A note can point out a promising experiment without adding it to a release or committing the maintainer to a decision.

Use `scratchpad/orphaned/` for shelved proposals and notes whose original work has finished. Preserve their decision history, including any hold on implementation. When moving a note, update the local links that lead to it. If part of it informs an issue, summarize the relevant finding in the issue's private notes and cite the source section. Distinguish an observed result from a proposal or a superseded decision.

## Cleanup notes

Record unusual locations, resources left by interrupted work, shared
ownership and reasons to keep temporary files when a later agent could
otherwise miss them or remove them too soon. Use the closest existing
record. Keep each note with the work that produced the files, even if they
live on another machine.

- For CI, use the [machine directory](#ci-machines). Keep run details
  under `scratchpad/ci/<machine>/runs/<run-id>/` with the logs or link
  to their actual location. Keep setup shared across runs in the machine
  record.
- For a report, use its run directory under `scratchpad/reports/<report>/<run-id>/`.
- For issue work or a release handoff, use the issue's private notes or
  `scratchpad/continue/`. Link to run evidence instead of copying it.
- For an agent's own investigation, use `scratchpad/ai/<topic>/`.

Follow the [creation rule](../../AGENTS.md). Avoid duplicate notes for
routine output whose ownership and lifetime are clear.

Record the host, path or resource ID, what produced it, approximate
size when useful, any pending users, what must survive and when cleanup
is safe to reconsider. Link to the relevant [procedure](cleanup.md#cleanup-inventory)
or flag a gap. Omit secrets. Update the record when the resource moves,
changes hands or is removed. A note never grants permission to delete.

### Temporary recovery copies

Before retaining an archive, patch, snapshot or backup, identify what would
be lost without it. Discard a redundant copy within the authorized scope.
When keeping a temporary copy anywhere, record it at creation in the
[owning note](#cleanup-notes). Include the original and copy locations, who
needs it, why, how to verify or restore it, and when to review it again.
A verified replacement, completed release or agreed review date can trigger
that review. Keep the record current if the copy moves or its purpose changes.

During cleanup, look for older copies even where notes are missing. Check
whether the original work is preserved and the reason for retention still
applies. Remove a superseded, disposable copy within scope and update the
note. Age alone never authorizes removal. Preserve unique work, explicit
holds, required Git refs, release records and proof or article evidence.
Leave `scratchpad/orphaned/` intact unless the maintainer specifically
requests cleanup there.

## CI machines

Keep machine-specific CI notes in the local checkout under
`scratchpad/ci/<machine>/`. Use one directory per runner host. For a local
engine or a VM managed on this computer, use the computer's short hostname.
For a remote runner, use its SSH alias. For example, a run over `ssh builder`
uses `scratchpad/ci/builder/containers.md` in the checkout you started from.

With [log retention](../../ci/README.md#keep-run-logs) the native runner
creates `runs/<run-id>/` on the executing machine or writes to the
explicit destination. Keep its `run.log`, `checks/` and `exit` together.
The runner retires its own temporary work independently of these logs.
With `--keep-failed`, `runs/<run-id>/case-<ordinal>/` holds a failed
script's inputs, outputs, temporaries and private cache. Keep that evidence
through diagnosis, then apply [run cleanup](../skills/free-disk-space/SKILL.md#worktrees-and-run-output).

Linked worktrees use the primary checkout's `scheduler/` directory on this
machine for their [shared queue](../../ci/README.md#scheduling-history).
Protect its locks and claims. Optional [compiler traces](local-performance.md)
under `scheduler/debug/compiler-admission/<run-token>/` record one named
trial. When enabling traces, record where they went and why any are kept.
After analysis follow [scratchpad cleanup](../skills/free-disk-space/SKILL.md#private-output).
Keep CI files out of Git metadata.

Native CI can save a completed run under `scheduling/`. Skipping or
failing to save this history leaves the verdict unchanged.
Each disposable JSON file contains hashed job identifiers and service times
in microseconds. A short summary records elapsed time, the range of
estimated finish times and aggregate load readings when available.
Keep the latest ten broad and twenty focused runs
for at most 30 days. The [runner](ci-development.md#scheduling-history)
prunes its own records on publication. Keep these local to the checkout
and machine. Never upload them with logs. See
[cleanup](../skills/free-disk-space/SKILL.md#private-output) for interruptions.

Use `containers.md` for the last verified container setup, architecture,
toolchain exceptions and the user's cleanup preferences on that host.
Keep preferences separate from observations. Verify the host, engine and
current resources before reuse or cleanup. A saved note grants no permission
to connect or delete anything. Keep credentials out of notes and store run
identifiers, logs and cleanup receipts with the run. The workflow must also
work without saved notes.

Use `installations.md` in that same machine directory for authorized local
records of Kio setup, upgrades, reuse and removals. Distinguish the host
from each VM or container. Record the date, reason, version, manager,
store, known consumers and evidence. Mark uncertain origins. Distinguish
a new install from an existing tool first observed. For retained tools,
give a reproducible lookup from a fresh shell, including nondefault roots,
delegated managers and any required environment settings. Verify it using
[tool discovery](../skills/free-disk-space/SKILL.md#locate-retained-tools). Add changes without
repeating unchanged inventory on every run. Omit secrets. Follow the
private-note creation rule. History informs cleanup and never authorizes it.

## Notes about issues

Ideas and open debates may stay private indefinitely. Under `scratchpad/issues/`, group an issue’s local material in a folder named for the topic. Prefix the folder with its issue number after publication and update incoming links. A simple GitHub issue may need no local folder.

- `notes.md` holds private discussion, evidence, and decisions about wording or publication.
- `draft.md` holds the proposed title and body, body edit, or comment. An issue may have a pending draft even after it has been published.
- `published.md` is a snapshot of the title and body fetched from GitHub, with its source URL and upstream update time. Refresh it before reviewing or posting an edit. After an authorized issue edit, fetch the published revision and refresh the corresponding snapshot. Update any affected decisions or implementation notes in the same issue folder and retire the posted part of the draft. Preserve other pending edits.

In private issue notes, distinguish what the maintainer asked for, suggested or approved from what an agent observed, inferred or recommends. Give enough context to trace a decision to its source. When the evidence is unclear, leave the decision open. An agent’s recommendation does not become a maintainer decision when it’s copied into a summary.

When GitHub confirms an issue has closed, refresh its published snapshot and record the closure date and reason in `notes.md` when available. Move its whole local folder from `scratchpad/issues/<number>-<slug>/` to `scratchpad/orphaned/issues/<number>-<slug>/`. Update links to the folder and relative links from it, including shared research and release handoffs. If GitHub reopens the issue, move the folder back and refresh its snapshot and notes. Issues without local material need no archive entry.

Put supporting files owned by an issue in its `notes/` subdirectory and link to them from `notes.md`. Use descriptive names and record where copied evidence came from. For material maintained elsewhere, link to its owner.

Keep research with the issue that owns it and link to it from other issues. When several issues share the question itself, keep one topic-named file in `issues/shared/`. Link to it from each issue’s notes and link back from the shared file. Decisions and public drafts specific to one issue belong in its own folder.

Show the maintainer the exact proposed change and obtain approval and publication authority. If the live issue has changed in a way that affects the draft, agree on the revised wording before posting. Several developments can go into one public update. [Issue authoring and publication](issues.md)

# Local working notes

Read this topic when working with `scratchpad/` or considering a reference to a local note.

The scratchpad is gitignored. Choose descriptive names for local notes and follow the scratchpad creation rule in [AGENTS.md](../../AGENTS.md). A checkout may have no local notes. Record settled contracts in the relevant specifications. Retain private research or discussion for as long as it serves a purpose. Public issues, project documentation and commit messages must stand on their own. [Public-content guidance](no-leak.md)

Use the root README to help readers find local notes. Keep session handoffs, release decisions and their supporting records in `scratchpad/continue/`. Its README should let a fresh session locate the current handoff, check live work, and resume with the recorded approvals and holds.

Use `scratchpad/ai/` for an agent's own observations worth revisiting. Describe what was observed and where the evidence came from. A note can point out a promising experiment without adding it to a release or committing the maintainer to a decision.

Use `scratchpad/orphaned/` for shelved proposals and notes whose original work has finished. Preserve their decision history, including any hold on implementation. When moving a note, update the local links that lead to it. If part of it informs an issue, summarize the relevant finding in the issue's private notes and cite the source section. Distinguish an observed result from a proposal or a superseded decision.

## CI machines

Keep machine-specific CI notes in the local checkout under
`scratchpad/ci/<machine>/`. Use one directory per runner host. For a local
engine or a VM managed on this computer, use the computer's short hostname.
For a remote runner, use its SSH alias. For example, a run over `ssh builder`
uses `scratchpad/ci/builder/containers.md` in the checkout you started from.

Use `containers.md` for the last verified container setup, architecture,
toolchain exceptions and the user's cleanup preferences on that host.
Keep preferences separate from observations. Verify the host, engine and
current resources before reuse or cleanup. A saved note grants no permission
to connect or delete anything. Keep credentials out of notes and store run
identifiers, logs and cleanup receipts with the run. The workflow must also
work without saved notes.

## Notes about issues

Ideas and open debates may stay private indefinitely. Under `scratchpad/issues/`, group an issue’s local material in a folder named for the topic. Prefix the folder with its issue number after publication and update incoming links. A simple GitHub issue may need no local folder.

- `notes.md` holds private discussion, evidence, and decisions about wording or publication.
- `draft.md` holds the proposed title and body, body edit, or comment. An issue may have a pending draft even after it has been published.
- `published.md` is a snapshot of the title and body fetched from GitHub, with its source URL and upstream update time. Refresh it before reviewing or posting an edit. After an authorized issue edit, fetch the published revision and refresh the corresponding snapshot. Update any affected decisions or implementation notes in the same issue folder and retire the posted part of the draft. Preserve other pending edits.

When GitHub confirms an issue has closed, refresh its published snapshot and record the closure date and reason in `notes.md` when available. Move its whole local folder from `scratchpad/issues/<number>-<slug>/` to `scratchpad/orphaned/issues/<number>-<slug>/`. Update links to the folder and relative links from it, including shared research and release handoffs. If GitHub reopens the issue, move the folder back and refresh its snapshot and notes. Issues without local material need no archive entry.

Put supporting files owned by an issue in its `notes/` subdirectory and link to them from `notes.md`. Use descriptive names and record where copied evidence came from. For material maintained elsewhere, link to its owner.

Keep research with the issue that owns it and link to it from other issues. When several issues share the question itself, keep one topic-named file in `issues/shared/`. Link to it from each issue’s notes and link back from the shared file. Decisions and public drafts specific to one issue belong in its own folder.

Show the maintainer the exact proposed change and obtain approval and publication authority. If the live issue has changed in a way that affects the draft, agree on the revised wording before posting. Several developments can go into one public update. [Issue authoring and publication](issues.md)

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

Trace a proposed deletion to its producer and finished task. Check incoming
references and the retention needs of audits, releases and retries. For an
identified, reproducible and disposable generated file in scope, recheck its
identity and users before removal. Never wipe a whole notes directory.
Route caches and container state through the
[cleanup inventory](../../topics/caches.md#cleanup-inventory). Measure actual
recovery and report what was preserved.

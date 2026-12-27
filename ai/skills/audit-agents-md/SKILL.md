---
name: audit-agents-md
description: Verify AGENTS.md structure and content placement — size cap, universal-before-first-action rules only, sharp triggers/pointers, resolving links, and no orphan topics
allowed-tools: Read, Grep, Glob, Bash
---

# AGENTS.md structure and placement audit

AGENTS.md is the always-loaded entry point for every agent in this repo. It carries three things and nothing else: universal rules, a trigger table, and a pointer set (see AGENTS.md § What belongs in AGENTS.md vs. `ai/topics/<topic>.md`). Long-form material migrates to `ai/topics/<topic>.md` files navigated to on demand. This skill enforces the structural and content-placement invariants that keep the always-loaded surface small and the topic-file system honest.

Read AGENTS.md before starting.

## 1. Instruction loading

Run the repository gate and report its largest root-to-directory chain in bytes:

```sh
ci/target/debug/kio-ci test run repo-lint/agent-instruction-budget
```

Repeat the check from a subdirectory using the path to the same
[runner](../../topics/ci-development.md#run-individual-repository-checks).
The largest byte count should agree.

[Codex discovers instructions](https://developers.openai.com/codex/guides/agents-md/)
from the global configuration and the project root through the working directory.
Its default project-document budget is 32 KiB. Kio budgets 24 KiB for the
repository on any one path, leaving 8 KiB for global instructions and framing.
The gate counts tracked and non-ignored working-tree files and their separators, includes nested instructions, and
budgets for either spelling where an override coexists with an ordinary file.
Review changes to the supported clients, discovery names or settings against
the gate. Personal instructions can exceed the reserve. Ignored local overrides, custom fallback filenames and client limits require checking the actual loaded chain.

During this audit, verify the actual loaded instructions from the repository
root and any directory with a distinct instruction chain. Repeat from the
affected working directory when investigating a warning. A successful CI
budget check certifies only the repository-controlled share. With Codex,
`codex debug prompt-input` renders the input locally. Compare the full expected
global and project text, including the last rule, against the instruction
message. A reference elsewhere in the prompt does not establish that the rule
loaded. Inspect representative nested paths and overrides when present.
Keep private prompt contents out of repository reports. Distinguish truncation
of one file from truncation of the combined instructions. If the combined
input still exceeds the active client's limit, identify the contributing layer.
A fresh render verifies discovery in the current checkout. An inherited
conversation may still carry an earlier or truncated instruction message.
Compare that message with the applicable files on disk and report the two
results separately.

Keep approval gates and other first-action rules in the root. Give detailed
procedures a short, explicit route to their existing owner, and check that all
requirements remain reachable after moving them. Recheck the rendered input
and the portable budget at the end of the repair.

## 2. Trigger / pointer files exist

Walk AGENTS.md's trigger table and pointer set; every linked `ai/topics/<file>.md` must exist.

- For each `[...](ai/topics/<file>.md)` link in AGENTS.md, confirm the file is present at the path.
- Surface a broken-link finding when it isn't.
- Check the `TERMINOLOGY.md` read trigger and its docs-topic owner resolve,
  preserve specification/design authority, and route maintenance without
  duplicating the glossary or imposing exact-text approval on ordinary edits.

```sh
grep -oE 'ai/topics/[a-z0-9-]+\.md' AGENTS.md | sort -u | while read -r f; do
  [ -f "$f" ] || echo "AGENTS.md references missing file: $f"
done
```

### Markdown audience map

Compare [the root document table](../../topics/audience.md#at-the-repository-root)
with the actual root in both directions. From the repository root, start with

```sh
git ls-files --cached --others --exclude-standard -- ':(top,glob,icase)*.md'
```

Check the working files too. An unstaged deletion can still appear in the
index. Flag missing, duplicate and obsolete table entries. Resolve every
path named anywhere in the topic relative to the topic, including nested
files and directories. Check exact case, link labels, destinations and
any fragments. A stale plain-text mention also counts. Verify that each
description still matches the document's purpose after a move or rewrite.

## 3. No orphan topic files

Every file under `ai/topics/` must be referenced from `AGENTS.md`. Orphans are dead weight — content that drifts because no agent navigates to it.

```sh
find ai/topics/ -name "*.md" | while read -r f; do
  grep -qF "$f" AGENTS.md || echo "ai/topics/ topic file not referenced from AGENTS.md: $f"
done
```

A topic file that's only cross-linked from another `ai/topics/<topic>.md` (and never from the always-loaded `AGENTS.md`) is still an orphan from the agent-routing perspective — an agent that doesn't already know the topic exists can't navigate to it.

## 4. Cross-references resolve

<!-- markdownlint-disable-next-line MD038 -->
Sweep tracked files for the literal string `AGENTS.md § ` (with a trailing space) and verify each cited section still exists in AGENTS.md (top-level heading or bullet under § Universal rules), or has been updated to point at the appropriate `ai/topics/<topic>.md`.

```sh
git grep -n 'AGENTS\.md § '
```

For each hit, classify:

- **Resolves** — the cited section heading or bullet text still appears in AGENTS.md. Pass.
- **Stale** — the cited section no longer exists in AGENTS.md and the reference should be rewritten to either point at the new top-level heading, or at the file under `ai/topics/` where the content migrated.

Exclude `scratchpad/` (gitignored, not tracked; `git grep` already skips untracked files, so this is automatic).

Also verify the opposite direction: AGENTS.md's own outbound `specs/*.md § Heading` citations (in the Universal rules bullets) must resolve too — the checks above only catch other files citing `AGENTS.md § X`, not AGENTS.md citing a spec section that has since moved or been renamed.

The citations appear in two spellings — a backtick-labelled link (`` [`specs/<file>.md` § Heading](…) ``) and a plain link followed by the section (`[…](specs/<file>.md) § Heading`) — and spec paths may carry subdirectories and uppercase (`specs/formal/prime.md`, `specs/backends/README.md`). Parse the raw line around those literal Markdown delimiters and keep the citation as input data rather than interpolating it into a command, regular expression, or `awk -v` assignment. Normalize Markdown code-span backticks only after capture. The backtick-labelled spelling is bounded by its exact `](` link delimiter and matches the complete cited heading, allowing only the target heading's documented ` — ` suffix. A plain-link citation has no closing delimiter, so it can run into following prose; its heading may end before sentence punctuation followed by whitespace or end of line.

AGENTS.md's outbound `ai/topics/<file>.md § Heading` citations (a rule bullet pointing at the topic section that owns its rationale) must resolve the same way. Parse the raw line around the literal `(ai/topics/` opener and `) §` link/section delimiter, admit only a direct lowercase topic filename, and keep the citation as input data rather than interpolating it into a command, regular expression, or `awk -v` assignment. Normalize Markdown code-span backticks only after capture. A citation resolves at the exact heading boundary, at the documented ` — ` heading-tail boundary, or before sentence punctuation followed by whitespace or end of line.

For both citation classes, code-span normalization removes only matching
delimiter runs; content backticks remain literal. Heading-tail and sentence
delimiters count only outside code spans. Scan source references only on
top-level bullets under `## Universal rules` and table rows under
`## Trigger table`; each eligible line has independent Markdown code-span
state. Ignore eligible-looking source lines inside fenced examples. Only target
ATX headings with one to six `#` markers and outside fenced code blocks count
as section headings. Run the shared validator:

```sh
awk -f ai/skills/audit-agents-md/scripts/validate-headings.awk AGENTS.md
```

On Unix, exercise the validator with
`kio-ci test run repo-lint/audit-agents-md-headings-selftest`.
The fixtures include missing headings, code fences and inline citations.

## 5. Content belongs in the always-loaded layer

Read every bullet under `## Universal rules`, plus every trigger and pointer
added or materially expanded in the caller-supplied range. Without an explicit
range, use dirty changes plus the default unpushed range (`@{u}..HEAD`, or
`main..HEAD` when the branch has no upstream). If neither gives a bounded
change, skip this origin-sensitive subcheck rather than widening it into a
historical sweep. Classify each change against AGENTS.md's own placement
contract:

- A universal rule belongs only when an agent needs its complete norm before
  the first action in essentially every conversation.
- An action-specific rule belongs in its owning topic behind a sharp trigger.
- A catalogue belongs in the pointer set.
- A task-, session-, machine-, incident-, or maintainer-specific operating
  tactic does not become tracked guidance merely because it can be rewritten
  without paths, numbers, or names.

The fresh-clone portability test is necessary but not sufficient. Generic
prose can still encode one recovery incident or preferred workflow as a
permanent `always`/`never` rule. Inspect the surrounding change and available
authority record for new mandates. Accept either (a) a repo-verifiable
instruction correction under AGENTS.md's Tooling feedback rule, or (b) a
portable, durable experience-derived convention the user approved as tracked
guidance. A direction about the current run is not, by itself, check-in
authority. If the needed interaction record is unavailable, report authority
as unverified and blocking rather than inventing either approval or a leak.
Conversely, do not flag a repository invariant merely because it is
conditional or operational.

Report the exact rule, which of AGENTS.md's three admitted roles it fails to
occupy, and the correct disposition: delete it, keep it only in untracked
session state, or move durable action-specific detail behind an existing sharp
topic trigger.

## 6. Instructions versus implementation records

Check `ai/topics/` against
[`repo-layout.md` § Evidence records](../../topics/repo-layout.md#evidence-records).
Completed measurements, investigation dossiers and extended implementation
proofs belong in `evidence/`; topics retain instructions, concise invariant
reasoning, discovery inventories and resolving links. Classify by purpose,
not words such as "proof" or the presence of a number. Do not move language
meta-theory out of `specs/formal/` or library arguments out of `docs/poc/`.

For migrations, compare the old and new records: preserve assumptions,
controls, negative results, limitations and reproduction details, and check
inbound links. Flag lost caveats, duplicate inventories and stale evidence
presented as current validation. Relocation alone proves neither the argument
nor the measured win. `audit-skills` checks the same boundary inside skills.

## How to report

Group findings into:

1. **Instruction loading** — report the largest repository chain, the affected layer and any missing instruction text. Identify a topic owner for details that should move.
2. **Broken trigger / pointer links** — AGENTS.md links to a non-existent `ai/topics/<file>.md`.
3. **Orphan topic files** — `ai/topics/<file>.md` present but not referenced from AGENTS.md.
4. **Stale cross-references** — `AGENTS.md § <X>` citations whose target no longer exists in AGENTS.md.
5. **Content-placement violations** — situational tactics or topic-level detail in the universal core, non-sharp routing, or implementation records stored as instructions.

For each finding, cite file and line where applicable.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).

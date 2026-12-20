---
name: audit-versioning
description: Verify version and license mirrors agree — the shared inventory covers every manifest, README version line current
allowed-tools: Read, Grep, Glob, Bash
---

# Versioning audit

The [shared manifest inventory](../../../ci/src/checks/repo/manifests.rs)
drives the version and license checks. Review its coverage independently.
Each Kio package uses `MIT OR Apache-2.0` and mirrors the project version
unless it has a documented separate version.

## 1. Run the canonical checks

Run `kio-ci test run repo-lint/version-check repo-lint/license-check`.
Report the outcome for each and the exact mismatches for any failures.
Compare the file and package identities. Check every local package in each
Cargo lockfile, including path dependencies. In npm lockfiles check both
the header and the root package under the empty key in `packages`.
Compare the release tool's three pins separately from
the Kio version. Check a missing pin and a change to each generated
parser version component.

## 2. Verify the mirror list is comprehensive

A passing check covers only the files it knows about. Look for new subprojects independently.

- Find every manifest in the repo that carries a version (Cargo.toml, package.json, pyproject.toml, go.mod, any `*-rs` subcrate's manifest, etc.).
- Confirm each appears in the version inventory.
- Confirm each package manifest also appears in the license inventory or its documented exclusions.
- Confirm `README.md`'s version line is also covered.

## 3. Cross-check actual versions

Independently of the script, read each manifest's version field and confirm they all agree with each other and with `README.md`. The script does this, but reading the files directly is a useful belt-and-suspenders pass.

## 4. New subprojects since the last bump

Run `git log --since="3 months ago" --name-only --diff-filter=A -- '**/Cargo.toml' '**/package.json' '**/pyproject.toml'` and check whether any newly-added manifest is missing from the mirror list.

For each new manifest, verify that both checks covered it in the same
change, as required by `AGENTS.md`.

## How to report

Group findings into:

1. **Version mismatches** — concrete file/version pairs that disagree.
2. **Missing mirrors** — manifests with a version field not covered by the check.
3. **License-mirror gaps** — manifests missing the `MIT OR Apache-2.0` SPDX expression or absent from the license inventory.
4. **New-manifest commits without paired mirror-list updates** — historical drift.

For each finding, cite file/path.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).

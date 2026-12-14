# Changing CI

Start with what a contributor or an agent needs to do. Follow the change
from its entry points through selection, execution, results and cleanup.
Check local and hosted callers, including indirect calls from skills.
Use [local CI](local-ci.md) for run behavior, [testing strategy](../../TESTING.md)
for required coverage and [local tools](local-tools.md) for provisioning
and script portability.

## Teach agents to use each feature

For every new or changed CI capability, update the affected instructions
and audits in the same commit. Include automatic behavior, new defaults
and recovery paths even if no command changed. Search for callers using
the old interface, then ask which tasks the new feature makes possible.
Searching for an old flag alone misses new capabilities.

- Explain when to use the feature, what happens by default, how to
  select it when optional and how to confirm it took effect. Show a
  realistic invocation or a recognizable result. Explain effects on
  coverage, cost, retained evidence and recovery where applicable.
- For example, when storage is tight, an agent needs to know which
  filesystem to measure, what the runner can reclaim, what must survive
  for a retry and what to do if space still runs out. Follow
  [disk headroom](local-performance.md#disk-headroom) and
  [cleanup registration](caches.md#registration).
- Check [local runs](../skills/run-ci/SKILL.md), [container runs](../skills/run-container-ci/SKILL.md)
  and other affected skills, including release and cleanup procedures.
  Put the explanation in its owning guide and link from the decision
  point. When adding an example or caller, check it against the actual
  tools and make it discoverable from that guide.
- Apply the [command-line checks](local-ci.md#changing-the-ci-command-line-surface-updates-the-instructions-with-it)
  to affected commands. Check installation instructions, corpus guides,
  workflow files and public promises. Obtain exact wording approval
  before changing protected files.

## Verify the instructions

Follow the revised guidance from the user's task without relying on
implementation notes. Exercise the default and the new behavior, including
an applicable failure and recovery. Compare actual coverage, output and
leftover resources with the guidance. Record which platforms were tested
and where substitutes limit the evidence. Repeat this review across the
affected workflows after a migration. Use the
[local-running audit](../skills/audit-local-running-guidance/SKILL.md#ci-feature-discovery)
to check that an agent can find and use the feature.

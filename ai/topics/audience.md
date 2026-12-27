# Who reads Kio’s Markdown?

Before writing, identify the reader, what they already know and what
they came to do. Start with the directory's audience, then narrow it to
the page and the task. A programmer can be fluent in Swift, new to Kio
and completely unfamiliar with the compiler.

## At the repository root

| Document | Primary reader | Question to answer |
| --- | --- | --- |
| [README.md](../../README.md) | A programmer deciding whether to try Kio | What can I build with it and how do I start? |
| [DESIGN.md](../../DESIGN.md) | Programmers evaluating Kio and contributors weighing a change | Which goals shape Kio and why did we make these tradeoffs? |
| [TERMINOLOGY.md](../../TERMINOLOGY.md) | Anyone encountering an unfamiliar use of a term | What does it mean in Kio and where can I learn more? |
| [PROOFS.md](../../PROOFS.md) | Someone assessing a guarantee or checking what a change affects | Which argument supports this claim, under what assumptions, and what remains outside it? |
| [INSTALL.md](../../INSTALL.md) | A developer setting up a checkout | How do I get a working development environment? |
| [CONTRIBUTING.md](../../CONTRIBUTING.md) | A prospective contributor | How do I propose and submit a change? |
| [TESTING.md](../../TESTING.md) | A contributor deciding how to test a change | Which kind of test will demonstrate the behavior? |
| [KIO-FOR-AGENTS.md](../../KIO-FOR-AGENTS.md) | An agent writing Kio in someone else's project | How do I write and check idiomatic Kio with the tools available there? |
| [AGENTS.md](../../AGENTS.md) | An agent working on Kio itself | Which rules apply and what should I read for this task? |

## People using Kio

[The documentation](../../docs/) primarily serves people learning or using
Kio. Match the explanation to the point at which they arrive.

- [Tutorials](../../docs/tutorials/) guide newcomers through a sequence of
  working examples. Introduce each idea before the reader needs it.
- [Guides](../../docs/guides/) help a programmer accomplish a particular
  task. State the prerequisites a reader landing directly on that page needs.
- [Host guides](../../docs/hosts/) help application developers embed Kio.
  Assume knowledge of the host language. Show what to import, supply and
  call, using names they can find in the generated package.
- [Diagnostic entries](../../docs/codes/) help someone facing a particular
  failure understand what triggered it and how to proceed.
- [Case studies](../../docs/poc/) help programmers understand how a working
  package solves a problem and why its design fits that problem.
- [Blog posts](../../docs/blog/) speak to the readership of the individual
  post at publication. Preserve the author's voice and historical context.

A listing such as the [VS Code extension page](../../tools/vscode-kio/README.md)
speaks to potential users of that tool. The [extension development guide](../../tools/vscode-kio/DEVELOPMENT.md)
next to it speaks to people changing the tool.

## People evaluating behavior and evidence

- [Specifications](../../specs/) serve programmers relying on precise behavior
  and implementers providing it. [Formal specifications](../../specs/formal/)
  also address readers checking definitions, hypotheses and derivations.
- [Evidence](../../evidence/) serves readers deciding how well a claim holds
  up. Give them the basis for the comparison, the observations, the limits
  and enough detail to reproduce the result. A comparison of host APIs
  should show application developers the code they would write.
- [Verification notes](../../verification/) serve readers tracing an argument
  into the implementation and contributors reproducing or extending a proof.

## People and agents maintaining Kio

- [CI design](../../ci/DESIGN.md) helps contributors reason about how CI
  should behave. The [CI guide](../../ci/README.md) helps them run checks
  and interpret results. The [corpus guide](../../test-data/README.md)
  explains how to write cases and how CI loads them. Markdown inside a
  fixture can itself be test input.
- [Topics](./) and [skills](../skills/) guide repository agents. Keep
  instructions for choosing examples, maintaining comparisons and auditing
  coverage here. Link from those instructions to the evidence they use.

## Check for a change of reader

Read the title and opening, then ask what the intended reader gains from
each section. A command that reproduces a measurement can help someone
evaluate evidence. A direction to repeat that measurement whenever a
backend changes belongs in the maintenance guidance. A host guide can
explain a limitation and link to the exact rule in the specification.

When the reader's task changes, put the details on the page serving that
task. Link across pages when the destination is useful and accessible to
the original reader. Keep [publication and approval rules](../../AGENTS.md)
in force. Update this map when a root Markdown file or a listed path
changes.

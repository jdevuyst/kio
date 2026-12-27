# Pipeline worker planner

How many workers could a pipeline need if a fallback runs? This program
parses a batch of symbolic plans and answers separately for successful and
failed runs. Stage names are data. The planner never invokes a stage.

## Input

The first line of `input.stdin` gives a positive worker budget. Each
subsequent ASCII line is one token. Spaces inside a name are significant.
The token `;` ends a statement, and EOF also ends the final statement.
On the first error in a statement the parser reports the line and offending
token, skips to the next separator and resumes. A blank line is an error.

A stage costs one worker by default. The next two tokens can be `@` and
a count from 1 to 999 to specify its cost. A stage named `pass` always
succeeds, `fail` always fails, and every other occurrence can independently
succeed or fail. Parentheses group expressions.

The operators below appear in decreasing order of precedence. Binary
operators associate to the left.

| Operator | Outcome and worker demand |
| --- | --- |
| `!` | Reverse the outcome, keeping the same demand. |
| `\|` | Reserve workers for both sides concurrently. Add their peaks. Both must succeed. |
| `&&` | On success, continue with the right side. On failure, stop. |
| `\|\|` | On failure, continue with the right side. On success, stop. |

In either conditional, a continuation determines the final outcome and
reuses the workers. The larger of the two peaks suffices. The model assumes
counts and combined demands fit signed 32-bit integers.

## Reading the result

Each accepted statement prints its starting line and fully grouped plan.
For each reachable outcome, the two numbers are the smallest and largest
possible peak demand. The label says whether all, some or none of the
paths to that outcome fit the budget. Intermediate demands need not be attainable.

With six workers, the first plan can succeed using six on its main path
or eight on retry. In the second plan, `fetch` reserves two workers for
the entire group on its right. Even its cheapest successful path needs
seven. The fixture also exercises unreachable branches, bad worker counts
and recovery from incomplete groups. It ends with 12 plans and 11 rejected
statements.

## What this adds to the corpus

A streaming precedence parser and a separate resource analysis share a
recursive expression type. The parser uses mutually recursive functions
with one token of lookahead. The tree walk combines outcome ranges without
enumerating execution paths. Changing a pair of parentheses tests both the
parse tree and the capacity calculation, while malformed statements test
recovery in the same stream.

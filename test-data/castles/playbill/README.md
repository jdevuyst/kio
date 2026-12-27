# Playbill

Playbill rehearses a branching play against several sets of audience answers.
In *The Moon in the Fly Loft*, a silver rope raises the moon and a blue rope
lowers it. The red rope rings the same bell the crew rang earlier. This
time there is nobody to return to.

## Reading a prompt book

Each block in `input.stdin` is a book. A blank line or the end of the file
closes it. The first line is the title. Every keyword and every argument
below occupies **one whole line**. Spaces inside names, answers and dialogue
belong to the text. Matching is case-sensitive.

1. Write one or more scenes. Each starts with `scene` and a unique name,
   followed by zero or more actions and exactly one ending.
2. Write `house` to mark the end of the script.
3. Write one or more takes. Each starts with `take`, a name and a cue
   budget from 1 to 100. Supply the audience's answers in order, each as
   `pick` followed by the answer. Close each take with `go`.
4. Close the book with `finale`.

| Action | Following lines in order | Effect |
| --- | --- | --- |
| `say` | Actor, dialogue | Speak a line. |
| `change` | Counter, signed amount | Add to the counter. |
| `call` | Scene | Save the following cue and enter that scene. |

| Ending | Following lines in order | Effect |
| --- | --- | --- |
| `goto` | Scene | Transfer directly. |
| `when` | Counter, threshold, high scene, low scene | Take the high route at or above the threshold. |
| `vote` | Question, options, `end` | Consume one answer and enter the matching scene. |
| `return` | None | Resume the most recent caller. |
| `curtain` | None | Finish with all calls returned and all answers used. |

Each option consists of `option`, an answer and a destination. A vote
requires at least two distinct answers and allows each answer only once.
Before a performance, Playbill resolves every destination, including forward
references, unplayed scenes and every option on a ballot.

Each take starts at the first scene with zeroed counters and an empty stack.
Counters use signed 32-bit arithmetic and retain changes across calls. Three
calls may be outstanding at once. Each action and ending costs one cue.
A vote costs one cue however many options it lists.

## Reading the transcript

An `@` marks a scene entrance. The transcript records dialogue, counter
changes, comparisons, votes, call depth and returns. A `Hold` stops just
that take. A `Rejected` book plays no dialogue. Syntax errors count lines
from the title, and a missing field points to the next line expected.

The first book reaches full moon in 15 cues with silver and in 25 with
blue followed by two turns of the winch. Another audience leaves the crabs
to tell time. Nine invalid books follow, including a missing destination
in a scene nobody enters. *Mirrors* tests the cue and call limits, bad
answers and an early curtain before a clean two-cue take. *One last bow*
counts two bows and finishes on its tenth cue. All twelve books contribute
to the final count.

## What this adds to the corpus

The interpreter links a prompt book once and replays it for several
audiences. The same scene types carry names during parsing and resolved
addresses during execution. A parser built with `do` reads variable-length
ballots and takes. The list library holds the script, counter history and
suspended scene tails, so returning from a nested call restores the exact
cue while retaining the audience's decisions and the crew's changes.

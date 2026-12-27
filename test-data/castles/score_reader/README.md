# Score reader

A monophonic score interpreter reads a playlist from `input.stdin` and
prints the timing of each note and rest. It checks the whole performance
before printing any events. If a score fails, the reader reports the
problem and moves on to the next title.

## Writing a score

Separate scores with a blank line. Line 1 of each score is its title.
Line 2 gives the number of quarter notes in a bar, from 2 to 6. Each
remaining line contains one token. The table groups tokens for readability.
All numbers are decimal integers.

| Tokens in order | Meaning |
| --- | --- |
| `C# 4 3` | Play C-sharp in octave 4 for three ticks. Use a natural or sharp from `C C# D D# E F F# G G# A A# B`. Both written and sounding pitches must lie between C-1 and G9. |
| `rest 2` | Leave two ticks of silence. |
| `hold 4` | Extend the preceding note by four ticks, even across a bar line or tempo change. A hold after silence fails. |
| `bar` | Close a full bar. Every bar needs this token, including the last. |
| `tempo 96` | Set the speed at a bar boundary in quarter notes per minute, from 30 to 240. Each score starts at 120. |
| `repeat 3 … end` | Play the enclosed passage three times in all. Counts range from 2 to 16. |
| `shift -2 … end` | Transpose enclosed notes down two semitones. A shift can range from −24 to 24 semitones. |

One tick is a sixteenth note. Durations range from 1 to 24 ticks and must
fit in the current bar. To sustain a note into another bar, use `bar` and
then `hold`. Repeat and shift blocks can nest. Shifts add together and
revert on leaving their block. Tempo changes persist. The reader stops
a score after 2,048 executed commands, counting each visit to an `end`.

## Reading the performance

The first column gives the bar number and the number of ticks since its
start. The millisecond interval includes the start and excludes the end.
Each tempo section uses elapsed ticks to round timestamps down to whole
milliseconds. A hold adds to the length of the preceding event.

In *Lanterns*, the inner repeat plays C4 and E4 twice. Nested shifts
turn D4 into A4, then the outer repeat brings the whole phrase back.
The D4 starting in bar 5 lasts into bar 6 as the tempo changes from
72 to 120. The piece lasts 11,500 ms. Six malformed scores follow,
including a repeat that overfills its bar only on the second pass.
*Rain at dusk* closes the playlist with two complete bars in 4/4.

## What this adds to the corpus

The interpreter replays shared tails of a linked instruction list,
keeping saved transpositions and repeat counts on a separate stack.
The music clock advances across these jumps while the score reader
checks bar lengths and merges sustained notes. This lets one fixture
exercise nested control flow, exact rhythmic accounting and recovery
from both parsing and playback errors.

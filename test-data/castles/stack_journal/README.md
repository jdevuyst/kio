# Stack journal

This interpreter runs a concatenative language with nested transactions.
Every word transforms the stack left by the preceding words. A transaction
can undo both stack changes and output, including the effects of a successful
inner transaction.

## Input

`input.stdin` holds one program, with one ASCII token per line until EOF.
There is no seed. The parser checks every block delimiter before execution.
Branches can be empty and nest freely.

| Tokens | Effect |
| --- | --- |
| Signed decimal i32, `true`, `false` | Push an integer or Boolean. |
| `dup`, `drop` | Copy or remove the top value. |
| `swap`, `over` | Exchange the top two values or copy the second to the top. |
| `+`, `-`, `*`, `/`, `%` | Pop the right operand, then the left, and push the integer result. |
| `<`, `<=` | Compare two integers in the same order and push a Boolean. |
| `assert` | Pop a Boolean and raise a fault if it is false. |
| `emit` | Pop one value and append it to the output journal. |
| `if … else … end` | Pop a Boolean and run the first or second branch. |
| `while … do … end` | Run the test and pop its Boolean. On true, run the body and test again. |
| `try … recover … end` | Save the stack and journal. Run the first branch and commit on success. On a fault, restore both, record the rollback, push the fault code and run the handler. |

A fault skips the rest of the failing branch. A handler that fails passes
its fault to the next enclosing transaction. Code 1 means stack underflow,
2 means wrong operand type, 3 means zero divisor, 4 means failed assertion
and 5 means an unrecognized word, including an invalid integer.

## Reading the transcript

Each committed `emit` gets one line. A rollback names the one-based input
line, code and cause. The last line shows the stack from top to bottom.
A malformed block or uncaught fault produces a diagnostic in place of the
transcript.

The fixture starts with Euclid's algorithm on 1071 and 462, leaving 21.
The first transaction emits 7 and leaves 147. The next one tries to emit
247 and 494 before division by zero restores 147. Its handler uses the
fault code to choose a subtraction, leaving 140. Later a failed handler
erases an inner rollback, while a successful outer transaction preserves
the rollback at line 129 and doubles 494 to 988.

## What this adds to the corpus

The lexical closure interpreter evaluates expressions in environments.
Here, the parser turns primitive words into Kio functions stored in a
recursive program tree. Mutually recursive evaluators use the host loop
to run branches, repeat a test and resume a caller after a fault. The
`testapi-compute` runner supplies line input and integer operations. A
persistent stack and buffered text make nested commits and rollbacks
observable through the same output stream.

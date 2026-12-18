# CI design

Kio contributors should be able to run the same checks locally and in GitHub Actions, understand what ran and reproduce a failure from the report.

## Make the workload easy to read

A contributor should be able to tell which checks a job requires without reading the scheduler. Define that work once. Use the same definition to explain a run and to execute it. A new test should run everywhere it applies. Make omissions and exclusions visible.

## Make a passing result trustworthy

Represent required work and its results together so that missing, interrupted or failed checks cannot silently count as passes. Make the scope of a sample clear. Give contributors enough information to repeat the selection, including which tools ran it.

## Make CI useful to people and automation

In a terminal, use layout and color to make results easy to scan. Update progress in place during long operations. Make it easy to see what went wrong and what to do next.

Give scripts and coding agents access to detailed results and progress updates that preserve earlier output. Commands may offer additional detail through flags.

## Use the machine well

CI should finish reliably and keep the machine responsive, including on the first run. Aim to keep every available core doing useful work while staying within the machine’s memory budget. Consider CPU cores and available memory independently. A machine with many cores may have room for only a few compilers. A machine with few cores may still have ample memory. Evaluate performance across all four combinations of few or many cores and little or ample memory.

Scheduling can change the order of work. It must preserve coverage and the meaning of the results. Prevent memory exhaustion where possible. If it interrupts a check, preserve completed work and retry safely with less concurrency. A successful recovery counts as a pass. Report the interruption, the retry and any work left unfinished.

## Keep runs portable

Use the same rules for selecting work and judging results on Linux, macOS and Windows. Keep platform differences explicit. A contributor should be able to see why a job differs across platforms and how to reproduce it.

## Keep CI independent

Code in `ci/` and code elsewhere in this repository must not compile, link or import each other. CI may run a program, test it through its public interfaces and read fixtures as data. Tests that need implementation details belong with the code they test.

Code that CI builds or tests must also work without CI at run time. Keep calls to CI out of repository-root entry points. GitHub Actions and development environment setup may invoke the documented CI commands.

Contributors should be able to set up a checkout and see what CI would run before building Kio. Running tests can justify the cost of building a compiler. Someone trying to free disk space should be able to decide whether to incur that cost.

## Keep case selection with the corpus

Contributors should be able to move or rename a test case without changing CI code. Discover cases from the layout of `test-data/`. Use a marker for a property that any case can have independently. When a check needs particular examples, select them through an index in `test-data/meta/`. A required selection must fail if it is empty or any of its entries is missing or ineligible.

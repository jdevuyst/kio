# Orchard lots

A crew has a fixed number of days to improve two orchards. It can leave a
lot fallow, graft the trees (G), or install irrigation (P). Working a lot
requires pipes at its parent. Only Weir and Barn draw directly from the
water supply. Each job consumes whole crew-days and changes this season's
harvest by a signed number of crates. Installing pipes at either root
costs a crate, but opens its downstream lots.

The survey in `workdir/orchard.kio` lists twelve lots in parent-first
order. Each estimate gives days followed by the change in crates.
`workdir/testapi/main.kio` supplies the budgets and restrictions. The
program takes no stdin or seed.

| Season | Restrictions |
| --- | --- |
| open | Any lot may rest. |
| heritage | Work both Ivy and Hessle. |
| repairs | Close Anjou and work Dabinett. |
| cutoff | Close Anjou and work Ivy downstream of it. |
| headworks | Work Weir. |

Each limit asks for the largest harvest gain within the budget. The
report counts every optimal assignment, including ties that take different
numbers of days. The recommended crew schedule uses the fewest days among
the winners. Remaining ties go to the first assignment in survey order,
comparing fallow before graft before pipe at the first differing lot.
The G/P line counts how often each lot receives each job across all winners.
`replay=true` means all reconstructed assignments are distinct, obey the
restrictions and water dependencies, fit the budget and attain the stated gain.

For example, the open 15-day budget admits 17 plans gaining 29 crates.
The crew can finish in 14 days. Heritage becomes feasible at 19 days.
Cutoff stays infeasible even with 32 days. Headworks shows why a loss of
one crate can be the best feasible result.

## What this adds to the corpus

This tree knapsack keeps a row of exact costs for every group of siblings.
It merges rows from the leaves upstream and takes prefix maxima only at
the common supply, so unused days never multiply the plan count. Recursive
sum values retain ties as choices and independent decisions as products.
The planner decodes each winning rank into a fresh mutable array. A second
walk replays those jobs and uses one base-three digit per lot to check
uniqueness and break ties. The fixture keeps all 531,441 possible codes
within a signed 32-bit integer.

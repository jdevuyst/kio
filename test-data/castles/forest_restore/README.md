# Forest broadcast restoration

After a storm, nine forest relays need a signal from Studio. Each relay takes
one incoming line and can transmit to any number of others. A line works in
one direction. The job is to restore service to everyone at minimum net cost.
A salvage credit can make a line's cost negative.

The input is the fixed survey in [district.kio](workdir/src/district.kio). The
program reads no stdin. Each offer gives a sender, a receiver and a price in
credits. Site indices start at zero with Studio. In the report, line numbers
start at one and follow survey order. The order breaks ties between equal
adjusted prices. The two identical Studio to Span offers are separate lines.
The loop at Hut and the return to Studio cannot help connect a relay.

## Reading the report

Taking the cheapest feed at each relay leaves Fir and Mill waiting for each
other. The planner uses the Chu–Liu/Edmonds algorithm for a minimum rooted
directed spanning tree.

- Each `contract` row lists the sites caught in a cycle and the current
  winning offers. The planner combines those sites and reduces the price
  of each incoming offer by the cost of the line it would displace.
  The next cycle can include a whole earlier group.
- The `trunk` is the first selection free of cycles. Each `expand` row shows
  which incoming line breaks a cycle as the planner unwinds. Line #13
  breaks two cycles at different levels.
- The commissioning schedule starts at Studio. A relay that receives a
  signal in one wave can transmit in the next. The chosen nine lines cost
  **8 credits** and connect the last two relays in wave four.
- Each outage starts from the original survey and disables one chosen line.
  The report gives the new minimum, its increase and the replacement plan.
  Losing #13 admits #14 at the same cost. Losing #15 seals off Lake and Hut
  together. Losing #16 isolates Hut alone.

## Why 8 is optimal

The [verifier](workdir/src/verify.kio) uses the original offers and the printed
price certificate. It checks that each relay receives exactly one available
line and propagates the signal to prove every relay is reachable.

Every valid tree enters each individual relay exactly once and each larger
group at least once. Only individual relays can carry negative prices.
For every eligible offer, the verifier adds the prices of all sets the line
enters from outside. That sum must fit within the offer's cost. For example,
#13 enters Span, the Ridge–Quarry–Span group and the group of six. Their
prices sum to 6 credits, exactly its cost.

Summing over any tree gives a lower bound of −2 credits for individual
relays plus 10 for groups. The restored tree meets that bound. For a sealed
group the verifier instead checks that it excludes Studio, contains at least
one relay and has no remaining line entering from outside. Six fault drills
show how the checks respond to damaged plans, altered prices and a false
isolation claim.

## What this adds to the corpus

This graph search reconstructs a directed branching through five cycle
contractions, including nested and disjoint cycles. A continuation carries
each previous partition through the recursive solve. Arrays of original line
IDs preserve parallel offers across levels, and a sum distinguishes a
certified plan from an unreachable group. Repeated outages exercise both
outcomes against the same survey. The independent checks use neither cycle
detection nor adjusted prices.

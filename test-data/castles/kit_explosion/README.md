# Weather station procurement

A workshop has eight orders for survey equipment and spare parts. A survey
set contains a weather station and a field box. Both use probes and panels,
and both of those need wiring harnesses. The catalog, supplier offers,
stock counts and order sequence live in [workshop.kio](workdir/src/workshop.kio).
The program reads no stdin.

## Planning an order

The workshop processes orders in sequence, drawing from the shop floor
first and then the depot. The first customer wants two stations and a spare
probe. One station is already built, so the workshop needs a tripod, three
probes and a panel to complete the order.

Each outstanding line carries its own path through the bill of materials.
A part can occur in several branches. Encountering it again along the same
path signals a cycle. A cycle or an unknown part rejects the entire order,
including any reservations made before the fault.

For purchased parts the workshop pools all shortages by part number. The
entire quantity must arrive by the earliest deadline among orders with a
shortage of that part. Each offer gives a vendor, arrival day, units per
pack, price per pack in cents and maximum number of packs. The planner
recomputes the cheapest combination of whole packs after each order. Ties
favor fewer spare units, then fewer packs. If the available offers cannot
cover a part, the workshop keeps the previous plan and inventory.

## Reading the result

The first section shows the decision for each order. A price change includes
any repricing of earlier demand. A rejection reports the path of part
numbers or the first part in numerical order with insufficient capacity.
For example, the last order is due on day 7, but the existing order for legs
requires delivery by day 5. Only five legs are available that early.

The movement table accounts for the four accepted orders. Each row splits
demand between the two stock sources and the quantity left to build or buy.
The last column shows stock left before purchases arrive.

The final shopping list costs **1,350 cents**. For bolts, `yard=7x5 shop=2x2`
means seven packs of five and two packs of two. This covers all 39 bolts
for the same price as eight packs of five, with no surplus.

## What this adds to the corpus

The program combines a depth-first bill of materials walk with a bounded
packing problem. A persistent dictionary holds the best purchase for each
quantity up to the requested amount as suppliers enter the calculation. Lists
carry both the pending assemblies and the chosen packs. The result library
joins expansion and pricing into one transaction so a late failure can
discard changes across several dictionaries. Imported macros select
nominal fields and distinguish the failure paths throughout the plan.

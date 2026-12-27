# Ferry changes

A day ticket lets a passenger ride any combination of boats. Which journeys
get them to their destination earlier, and how many boat changes does each
one cost? The planner prints one itinerary for each Pareto-optimal pair of
arrival time and change count. An earlier arrival wins if it needs no more
changes. At the same arrival time, fewer changes win.

## Timetable and requests

Every field in `input.stdin` occupies one ASCII line, so a pier name can
contain spaces. The first line gives the number of sailings. Each sailing
has five fields in order.

1. Boat name
2. Departure pier
3. Departure minute after midnight
4. Arrival pier
5. Arrival minute after midnight

Sailings are ordered by departure and take positive time. Each boat runs a
single continuous service. Its next departure must be from its last landing,
at or after its arrival. A zero-minute stop allows passengers to stay aboard.

The remaining lines form four-field requests through EOF. Each gives the
origin, destination, earliest boarding minute and minimum minutes to change
boats. Names are nonempty and minute values range from 0 through 1439.
First boarding can happen at the ready time. A change can take exactly the
minimum. The planner stops with an error line on a malformed record.

## Reading the results

Each request heads a list ordered by arrival. Elapsed time includes the wait
before boarding. Each leg identifies the boat, both piers and both times.
The action gives the initial wait, the stop aboard, or the transfer time
with minutes to spare. A passenger already at the destination needs no boat.
An unreachable destination gets a separate message.

For the first request, leaving Anchor Bay from 08:00 with five minutes to
change, the Isle options arrive at 09:00, 09:10 and 09:26 with two, one and
zero changes respectively. Swift reaches Bell before Petrel, but a Swift
passenger has just four minutes to catch Petrel there. The scan retains
Petrel's passengers aboard even after Swift displaces their arrival in the
pier's list. With four minutes to change, Swift also connects to Oar and
the one-change option improves to 09:05.

For equal scores, the first final sailing in timetable order wins. For
equal change counts on the same sailing, first boarding at the origin
takes priority, then staying aboard, then the earliest eligible arrival
at the pier. The Quay request checks a different kind of tie. Kestrel
reaches Quay at the same time as Delta with fewer changes, so it replaces
Delta. On the way to Spit, changing from Petrel to Moorhen beats staying
on Moorhen from Dune.

## What this adds to the corpus

This timetable planner scans departures once per request. It maintains two
kinds of state on persistent lists, the best journey aboard each boat and
the nondominated arrivals at each pier. A through passenger can bypass the
transfer time even when their arrival has left the pier's list. The scan
shares journey histories, then reconstructs every leg for the surviving
choices. The program combines list folds, a recursive ordered insertion,
nominal action types and line-based input under `testapi-compute-list-macro`.

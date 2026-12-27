# East Junction platform sweep

Three trains arrive at 08:20, just as Cove and North are due to leave.
The dispatcher needs four platforms for the morning timetable. Holding
North for five more minutes forces Opal onto a fifth platform.

The fifteen stops in [the timetable](workdir/src/station/timetable.kio) are in
booking order. There is no stdin. The program copies the timetable, changes
North's departure and allocates platforms from scratch for both schedules.

The board keeps the booking order. Each line shows the service, its stay in
minutes after 08:00 and its platform. An arrow marks a revised booking.
For example, `Flint [20,33) P1 -> P2` moves Flint to platform 2 for the
same thirteen minutes. A departure frees the platform immediately, so a
train leaving at minute 20 can hand it to one arriving at minute 20.

The dispatcher inserts each arrival and departure into a sorted event list.
Departures come first within a minute. Simultaneous arrivals keep their
booking order and each takes the lowest free platform. The dispatcher opens
a platform only when all existing ones are busy.

Each summary lists the trains present at the earliest peak. A separate
check counts occupied intervals in the original booking order at every
arrival, the only times demand can rise. These counts show why four platforms
are necessary at 08:14 as booked and five at 08:20 after the delay.
`verified` means the allocation meets that lower bound, every service has
a platform in range and no pair of overlapping stays shares one.

## What this adds to the corpus

This scheduler preserves individual bookings through a stable event sweep,
reuses numbered platforms and shows how a single delay changes later
assignments. It combines nominal arrival and departure alternatives,
a row update on a cloned timetable and recursive walks over mutable
`testapi-array` storage with an independent optimality check.

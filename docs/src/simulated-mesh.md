# Simulated mesh

![One message spreading through twelve simulated repeaters](mesh.svg)

Testing a mesh normally takes a lot of radios and patience. Here, complete repeaters run
together on a simulated radio channel: minutes of traffic take milliseconds, and every run
can be repeated exactly and [played back in a browser](https://github.com/borrowcheckmate/mcrs/blob/develop/CONTRIBUTING.md#simulated-mesh). Each
pull request shows what it does to the mesh, before and after.

It also runs the official MeshCore repeater, built from its own unmodified code. These are
averages of 200 runs, against version 1.19.0. All rows use the radio settings of the Dutch mesh.

## Normal traffic

First, without regions:

| Mesh | Firmware | Delivered | Time to cross | Collisions | Airtime |
| --- | --- | --- | --- | --- | --- |
| Village, 12 repeaters | Official | 99.8% | 2.3 s | 47.4 | 10.6 s |
| | This fork, same settings | 100% | 2.7 s | 37.8 | 10.6 s |
| | This fork, own defaults | 100% | 2.7 s | 38.0 | 10.7 s |
| | Half of each | 100% | 2.5 s | 44.1 | 10.7 s |
| Line, 4 repeaters | Official | 100% | 1.8 s | 0 | 0.9 s |
| | This fork, same settings | 100% | 2.3 s | 0 | 0.9 s |
| | This fork, own defaults | 100% | 2.3 s | 0 | 0.9 s |
| | Half of each | 100% | 2.0 s | 0 | 0.9 s |

* **Same settings** compared with **Official**: both may send 50% of the time, which is the
  official default. Advert hop limit, advert intervals, loop detection, path hash size and
  multi acks are equal too. The flood hop limit is 63 here and 64 there.
* **Own defaults** and **Half of each** are not equal settings: each firmware keeps its own.
  The official one may send 50% of the time, this fork 10%. Flood hop limits are 64 against 5,
  and 8 against 3 for adverts.

Second, both with the advice for the Dutch mesh: the same limits, and the regions `eu`, `bx`
and `nl`. Messages are sent in region `nl`. A test checks that both repeat those, and not
messages without a region.

| Mesh | Firmware | Delivered | Time to cross | Collisions | Airtime |
| --- | --- | --- | --- | --- | --- |
| Village, 12 repeaters | Official | 99.7% | 2.4 s | 47.9 | 11.1 s |
| | This fork | 99.9% | 2.8 s | 37.9 | 11.1 s |
| | Half of each | 100% | 2.6 s | 45.0 | 11.1 s |
| Line, 4 repeaters | Official | 100% | 1.9 s | 0 | 0.9 s |
| | This fork | 100% | 2.4 s | 0 | 0.9 s |
| | Half of each | 100% | 2.1 s | 0 | 0.9 s |

No settings can make these equal: how long each waits before repeating, and the channel
check before sending (the official one has it off).

* Both firmwares deliver practically everything, also when they share a mesh.
* With six repeaters that all hear each other, this fork has more collisions: 11.2 against 5.9,
  and 11.0 against 5.8 with the Dutch setup. Everything still arrives.
* In the village there are fewer collisions with this fork: 38 against 47.
* A message takes longer to cross with this fork: 2.8 s against 2.4 s in the village with the
  Dutch setup, and 2.4 s against 1.9 s along the line. Before forwarding a flood it waits longer,
  so that neighbours send at the same time less often.
* Both send the same preamble, the signal that announces a packet, so their packets take equally long.
* Five repeaters that can't hear each other answer a discovery request about equally well
  with both: 40 to 43% of the replies arrive. With upstream v0.3.2 none did.

The simulation has no noise or differences in signal strength, and how the official firmware
notices a busy channel is modelled. Read the numbers as a comparison, not as a prediction for
a real mesh. Run it yourself with `tools/compare-official.sh`.

## Busy and spammed

A phone sends messages into the village, with both firmwares on the Dutch setup. A second
transmitter at the other end spams. The numbers are the share of real messages that reached
the repeaters.

The cases of the chart in the README are measured again after every change:

{{#include performance.md}}

"From several places": the messages come from four places in the village instead of one phone.
"Half official": in the MCRS column, half of the repeaters run the official firmware.
The official numbers are averages of 5 runs, those of MCRS of 20.

More cases, updated by hand, so they can be older than the table above:

| Real a minute | Spam a minute | Official | This fork |
| --- | --- | --- | --- |
| 10 | none | 99.8% | 99.9% |
| 15 | none | 98.7% | 99.0% |
| 19 | none | 95.1% | 93.7% |
| 25 | none | 85.9% | 81.7% |
| 30 | none | 77.2% | 74.2% |
| 45 | none | 58.1% after 5.4 s | 58.2% after 1.9 s |
| 5 | 25 junk messages | 59.0% | 62.2% |
| 5 | 25 replays of 500 messages | 60.5% | 99.1% |
| 5 | 25 replays of 6 hours | 60.5% | 67.6% |
| 5 | 25 adverts of one node | 83.5% | 98.5% |
| 5 | 25 adverts of new nodes | 83.0% | 91.5% |
| 5 | 100 junk messages | 47.8% | 47.1% |
| 5 | 100 replays of 500 messages | 48.2% | 92.2% |
| 5 | 100 replays of 6 hours | 47.5% | 53.2% |
| 5 | 100 adverts of one node | 71.8% | 85.6% |
| 5 | 100 adverts of new nodes | 72.8% | 79.9% |

* **Neither firmware protects against junk.** One transmitter that keeps to the duty cycle,
  about 25 packets a minute, costs this fork a third of the messages.
* **This fork doesn't repeat recent messages that are sent again.** It remembers the last
  2048 packets on nRF boards and 1024 on ESP32 boards, the official firmware 160. The
  simulated repeaters remember 1024, over 3 hours at 5 messages a minute. What is still
  lost to 500 replayed messages is lost to the spammer's own transmissions.
* **A longer recording still gets through.** A repeater forgets the oldest packet first, and
  each replay that it repeats pushes out another. 6 hours here is about 2000 messages.
* **This fork limits adverts.** Of one node it repeats 3, then one an hour, and only newer ones
  than the last. All nodes that it doesn't remember share a limit of 360 an hour, after the first
  240. During a flood of adverts from new nodes, honest nodes it doesn't remember are held back too.
* **Between 19 and 30 messages a minute from one phone this fork delivers 1 to 4 points less.**
  It keeps 95% up to 17 messages a minute, the official firmware up to 19, of the rates tested.
  From several places the two are within half a point. At 45 a minute this fork delivers about
  as much, much sooner: it drops a forwarded flood that waited 10 seconds, the official firmware
  keeps it. See [issue 47](https://github.com/borrowcheckmate/mcrs/issues/47).
* Collisions lose messages before the duty cycle does, which in theory allows 26 a minute on both.

`tools/compare-official.sh load` prints every rate, with delays, airtime and how the limit is
calculated. It takes about ten minutes on ten cores.

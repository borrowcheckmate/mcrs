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
| | This fork, same settings | 99.9% | 2.3 s | 45.9 | 8.9 s |
| | This fork, own defaults | 99.9% | 2.3 s | 45.6 | 8.9 s |
| | Half of each | 99.9% | 2.3 s | 44.5 | 9.8 s |
| Line, 4 repeaters | Official | 100% | 1.8 s | 0 | 0.9 s |
| | This fork, same settings | 100% | 1.7 s | 0 | 0.7 s |
| | This fork, own defaults | 100% | 1.7 s | 0 | 0.7 s |
| | Half of each | 100% | 1.8 s | 0 | 0.8 s |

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
| | This fork | 99.8% | 2.4 s | 46.9 | 9.3 s |
| | Half of each | 100% | 2.4 s | 45.4 | 10.2 s |
| Line, 4 repeaters | Official | 100% | 1.9 s | 0 | 0.9 s |
| | This fork | 100% | 1.7 s | 0 | 0.7 s |
| | Half of each | 100% | 1.8 s | 0 | 0.8 s |

No settings can make these equal: how long each waits before repeating, the channel check
before sending (the official one has it off), and the length of the preamble.

* Both firmwares deliver practically everything, also when they share a mesh.
* With six repeaters that all hear each other, this fork had more collisions: 10.1 against 5.9,
  and 8.2 against 5.8 with the Dutch setup. Everything still arrived.
* With spreading factor 8 and without regions, a message takes longer, and this fork was
  faster: 3.5 s against 4.0 s in the village.
* This fork uses less airtime, as the official firmware sends a longer preamble. That is meant to
  be received more reliably, which this simulation can't show. With the same preamble, this fork
  delivers less in busy traffic than the official firmware: 92% against 95% at 19 messages a
  minute. See [issue 47](https://github.com/borrowcheckmate/mcrs/issues/47).
* Five repeaters that can't hear each other answer a discovery request about equally well
  with both: 41 to 45% of the replies arrive. With upstream v0.3.2 none did.

The simulation has no noise or differences in signal strength, and how the official firmware
notices a busy channel is modelled. Read the numbers as a comparison, not as a prediction for
a real mesh. Run it yourself with `tools/compare-official.sh`.

## Busy and spammed

A phone sends messages into the village, with both firmwares on the Dutch setup. A second
transmitter at the other end spams. The numbers are the share of real messages that reached
the repeaters.

The cases of the chart in the README are measured again after every change:

{{#include performance.md}}

More cases, updated by hand, so they can be older than the table above:

| Real a minute | Spam a minute | Official | This fork |
| --- | --- | --- | --- |
| 10 | none | 99.8% | 99.9% |
| 19 | none | 95.1% | 95.8% |
| 30 | none | 77.2% | 81.4% |
| 5 | 25 junk messages | 58.7% | 64.2% |
| 5 | 25 replays of 500 messages | 61.0% | 99.1% |
| 5 | 25 replays of 6 hours | 61.0% | 66.9% |
| 5 | 25 adverts of one node | 83.7% | 98.4% |
| 5 | 25 adverts of new nodes | 83.0% | 92.6% |
| 5 | 100 junk messages | 49.3% | 50.1% |
| 5 | 100 replays of 500 messages | 48.3% | 93.5% |
| 5 | 100 replays of 6 hours | 47.1% | 57.3% |
| 5 | 100 adverts of one node | 71.5% | 86.8% |
| 5 | 100 adverts of new nodes | 72.7% | 81.0% |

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
* Under junk this fork does a little better, probably because its packets are
  shorter. At 100 a minute little is left of that.
* Both keep 95% up to 19 messages a minute, of the rates tested. Collisions lose messages
  before the duty cycle does, which in theory allows 32 a minute here and 26 on the official one.

`tools/compare-official.sh load` prints every rate, with delays, airtime and how the limit is
calculated. It takes about four minutes on ten cores.

# MCRS

<p align="center">
  <img src="docs/src/mesh.svg" width="640" alt="Animation of one message spreading through twelve simulated repeaters">
</p>
<p align="center"><em>One message crossing twelve repeaters, recorded from the real repeater code in our <a href="#simulated-mesh">simulated mesh</a>.</em></p>

MCRS is an alternative and somewhat opinionated MeshCore repeater firmware written in
Rust using Embassy. It is designed to be fully protocol-compatible with the existing
MeshCore network and devices, but with several notable improvements over the official
firmware:

* **Responsive:** The asynchronous task design handles radio, hardware and network
  activity without polling and without allowing one interface to hold up other interfaces
  or unrelated tasks. With no busy main loop, the CPU can idle between events, reducing
  power use and extending battery life.
* **Hardened:** Extensive error handling and validation, particularly in the packet decoder.
  Malformed, truncated and deliberately crafted malicious packets are caught and dropped
  before they can affect repeater state. The packet decoder has been fuzzed extensively
  to avoid unexpected crashes or side effects.
* **Considerate:** Channel Activity Detection (CAD) support for avoiding transmitting
  when the channel is busy, with bounded random backoffs and queued sends to smooth out
  contention. Accurate airtime calculations feed a rolling budget that enforces the
  correct duty cycle when configured.
* **Predictable:** Buffers, queues and internal state have explicit capacities and
  every access is bounds-checked. Rust is memory-safe by default and prevents situations
  where one memory region can overflow into another, avoiding silent memory corruption.

New here? Start with the [documentation](docs/src/start.md).

## About this fork

This is a fork of [neilalexander/mcrs](https://github.com/neilalexander/mcrs), where most of
this firmware was written. It exists to develop faster, with changes tested on a simulated
mesh before they reach a radio. General fixes are offered upstream, and upstream's changes
are merged in here.

Differences from upstream v0.3.2:

* Flood adverts with an invalid signature are not repeated.
* A repeater does not repeat its own floods or floods addressed to it.
* Discovery replies are sent after a random delay, so that neighbours don't all answer at
  once. Discovery and anonymous replies are rate limited.
* Changes are tested on a [simulated mesh](#simulated-mesh), also against the official firmware.

These changes are tested in simulation, but not yet on hardware.

`main` follows upstream and `develop` is where this fork is developed. See
[CONTRIBUTING.md](CONTRIBUTING.md) for the workflow and [ARCHITECTURE.md](ARCHITECTURE.md)
for the layout.

### Simulated mesh

<!-- ANCHOR: simulated-mesh -->
Testing a mesh normally takes a lot of radios and patience. Here, complete repeaters run
together on a simulated radio channel: minutes of traffic take milliseconds, and every run
can be repeated exactly and [played back in a browser](https://github.com/borrowcheckmate/mcrs/blob/develop/CONTRIBUTING.md#simulated-mesh). Each
pull request shows what it does to the mesh, before and after.

It also runs the official MeshCore repeater, built from its own unmodified code. These are
averages of 200 runs, against version 1.19.0. All rows use the radio settings of the Dutch mesh.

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
* This fork uses less airtime, as the official firmware sends a longer preamble.
* Five repeaters that can't hear each other answer a discovery request about equally well
  with both: 41 to 45% of the replies arrive. With upstream v0.3.2 none did.

The simulation has no noise or differences in signal strength, and how the official firmware
notices a busy channel is modelled. Read the numbers as a comparison, not as a prediction for
a real mesh. Run it yourself with `tools/compare-official.sh`.

#### Busy and spammed

A phone sends messages into the village, with both firmwares on the Dutch setup. A second
transmitter at the other end spams. The numbers are the share of real messages that reached
the repeaters.

| Real a minute | Spam a minute | Official | This fork |
| --- | --- | --- | --- |
| 10 | none | 99.8% | 99.9% |
| 19 | none | 95.1% | 95.8% |
| 30 | none | 77.2% | 81.4% |
| 5 | 25 junk messages | 58.7% | 64.2% |
| 5 | 25 replays of 500 messages | 61.0% | 99.1% |
| 5 | 25 replays of 6 hours | 61.0% | 66.9% |
| 5 | 25 adverts of one node | 83.7% | 86.4% |
| 5 | 100 junk messages | 49.3% | 50.1% |
| 5 | 100 replays of 500 messages | 48.3% | 93.5% |
| 5 | 100 replays of 6 hours | 47.1% | 57.3% |
| 5 | 100 adverts of one node | 71.5% | 72.8% |

* **Neither firmware protects against junk.** One transmitter that keeps to the duty cycle,
  about 25 packets a minute, costs this fork a third of the messages.
* **This fork doesn't repeat recent messages that are sent again.** It remembers the last
  2048 packets on nRF boards and 1024 on ESP32 boards, the official firmware 160. The
  simulated repeaters remember 1024, over 3 hours at 5 messages a minute. What is still
  lost to 500 replayed messages is lost to the spammer's own transmissions.
* **A longer recording still gets through.** A repeater forgets the oldest packet first, and
  each replay that it repeats pushes out another. 6 hours here is about 2000 messages.
* Adverts of ever new nodes do about the same as adverts of one node. Nothing limits either.
* Under junk and adverts this fork does a little better, probably because its packets are
  shorter. At 100 a minute little is left of that.
* Both keep 95% up to 19 messages a minute, of the rates tested. Collisions lose messages
  before the duty cycle does, which in theory allows 32 a minute here and 26 on the official one.

`tools/compare-official.sh load` prints every rate, with delays, airtime and how the limit is
calculated. It takes about four minutes on ten cores.
<!-- ANCHOR_END: simulated-mesh -->

### Firmware size

Pull requests fail when the firmware grows past our limit, which is about 90% of the space
on the board. Sizes are for v0.3.2; the summary of each
[Check Firmware](https://github.com/borrowcheckmate/mcrs/actions/workflows/check-firmware.yml)
run has the current ones.

| Boards | Firmware | Our limit | Space on the board |
| --- | --- | --- | --- |
| Heltec v3, v4, WSL3 | 1648 KiB | 1850 KiB | 2048 KiB |
| RAK4631, Heltec T096 | 625 KiB | 715 KiB | 788 KiB |
| Solar P1, XIAO nRF52840 | 624 KiB | 715 KiB | 784 KiB |

## Features

MCRS supports the following features:

* Remote management:
  * Remote configuration and CLI access via remote repeater management.
  * CLI access also available via serial port and, optionally, via telnet over Wi-Fi.
* Remote telemetry, including the neighbour list:
  * Sensors are not yet supported.
* Regions:
  * Allow or deny regions and setting the default advert region works using standard `region put`, `region allowf`, `region denyf`, `region save` CLI commands.
  * Supports `region default` for scoping adverts to a default region.
  * Supports `region capture` for redirecting unscoped flood traffic that arrives directly to the repeater into the default region scope before repeating.
* Loop detection:
  * Four modes: `minimal`, `moderate`, `strict` and `off`.
* Wi-Fi connectivity:
  * OTA firmware updates with A/B partitions in either AP or STA mode.
  * Automatic NTP clock sync in STA mode every hour, avoiding the need for manual clock sync.
  * Telnet CLI access with `wifi.telnet = true` in STA mode, for easier remote management on trusted networks.
* Hardware shortcut for sending zero-hop adverts by pressing-and-holding the `PRG`/`USER` button.
* All Heltec v3/v4/WSL3 images include MQTT support. Configure up to three brokers for packet reporting over Wi-Fi.

Note: The storage format is different to the official MeshCore firmware. The old identity and settings are taken over at the first start, which is not tested on a real board yet. Make [a backup](docs/src/switch.md) first. The default admin password is `meshcore`.

Note: This fork defaults to the settings of the Dutch mesh: 869.618MHz at 62.5KHz BW, SF7, CR5, with the regions `eu`, `bx` and `nl`. For another mesh, choose a preset from `profiles/` when building, such as `uk.conf`, or change the settings afterwards.

Codex helped to write some, but not all, of this code. Special thanks to the https://coreprotocol.org team as their documentation made this possible. Fuzzing code is provided for the packet decoder.

### Hardware

* Heltec v3: Tested, working.
* Heltec v4: Tested on v4.3, working, but other board revisions untested.
* Heltec WSL3: Untested.
* Heltec T096: Tested, working.
* Seeed Solar P1: Tested, working.
* Seeed XIAO nRF52840: Tested, working.
* RAK4631: Tested, working.

### Importing an existing identity

To keep an existing MeshCore identity, copy the output of its local `get prv.key`
command and use `set prv.key <hex>` on MCRS, then reboot. The command accepts
both 64-character seeds and 128-character MeshCore expanded private keys.
It reports the new public key so you can compare it before rebooting.

Setting a key replaces the previous stored key. `get prv.key` returns the stored
format; configuration files use `identity.seed` or `identity.expanded`, respectively.
The running identity changes on reboot.

### Configuration

See [CONFIG.md](CONFIG.md) for more information on configuring an MCRS repeater.

### OTA updates

Start an update with the `ota start` command on the management CLI. `ota status`
shows how the update stands, and `ota stop` stops it.

On ESP32-based Heltec boards, `ota start` serves the OTA upload page over Wi-Fi on port 80.
Only `-upgrade.bin` images should be uploaded for OTA.

If connected to an existing Wi-Fi network, the OTA page will become available
over plain HTTP on port 80 on the connected Wi-Fi network. If Wi-Fi is not
configured, the repeater will instead start its own Wi-Fi access point and assigns
itself the IP address `192.168.4.1/24`.

On the nRF52840 boards, `ota start` reboots into the bootloader ([Adafruit_nRF52_Bootloader_OTAFIX](https://github.com/oltaco/Adafruit_nRF52_Bootloader_OTAFIX)) in OTA mode where the Nordic DFU app may be used to upload a `.zip` image.

### Fuzzing

Fuzzing uses `cargo-fuzz`, which requires nightly Rust:

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
cargo +nightly fuzz run protocol_packet
cargo +nightly fuzz run protocol_payloads
```

### Opinions

The firmware has some opinionated defaults when compared to the official repeater firmware:

* Flood adverts are sent every 47 hours, as the Dutch mesh advises. Flooded adverts are extremely
  wasteful and take up a lot of airtime across long distances, so don't send them more often.
* A new repeater only passes on messages with a region it knows. Turn on the others with
  `region allowf *`.
* Zero-hop adverts are sent every 4 hours to populate neighbour lists, this is not currently
  configurable. It is useful to know about repeaters nearby and to be able to see neighbours
  in repeater telemetry, but we avoid sending information about them too often.
* The default flood max for flood adverts, both scoped and unscoped, is 3 hops. This is configurable
  but the default should prevent the spread of flood adverts from going too far.
* The default flood max for unscoped traffic is 5 hops.
* There is no default flood max for scoped traffic. We want to encourage regions being used to
  sufficiently contain flood traffic, as this will be essential to avoid mesh scaling issues.
* Flood loop detection defaults to `minimal`, which drops at 4/2/1 matches for 1/2/3-byte paths.
* Guest telemetry access is always allowed without a password. Everyone likes being able to see
  which repeaters can hear which other repeaters, so that anyone can help to improve coverage
  when needed.

### Licence

MIT. Copyright © 2026 Neil Alexander, who wrote [MCRS](https://github.com/neilalexander/mcrs), and
borrowcheckmate, for the changes in this fork.

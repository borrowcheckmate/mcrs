# MCRS

**A MeshCore repeater firmware in Rust, tested on a simulated mesh next to the official one.**

<p align="center">
  <img src="docs/src/mesh.svg" width="640" alt="Animation of one message spreading through twelve simulated repeaters">
</p>
<p align="center"><em>One message crossing twelve repeaters, recorded from the real firmware code.</em></p>

A repeater is a radio that passes messages on, so that they reach further. MCRS replaces the
official firmware on one, and works together with the official MeshCore firmware and apps.

**[Get started](docs/src/start.md)** · [Switch from the official firmware](docs/src/switch.md) ·
[Settings](CONFIG.md) · [Problems](docs/src/problems.md)

> [!WARNING]
> This fork has no release yet, and its changes have only run in simulation, not on a real
> board. Keep a USB cable at hand.

## What makes it different

* **Recorded messages can't flood the mesh again.** Anyone can record messages and send them
  again later. MCRS remembers the last 1024 to 2048 packets, the official firmware 160.
* **One node can't fill the mesh with adverts.** MCRS repeats 3 of them, then one an hour.
* **Every change is tested on a whole mesh.** Complete repeaters run together on a simulated
  radio channel, next to the official firmware. You can
  [play it back in a browser](CONTRIBUTING.md#simulated-mesh).
* **Switching keeps your repeater.** MCRS takes over the key and the settings of the official
  firmware. On Heltec boards that also works over Wi-Fi.
* **A power cut doesn't cost you the settings.** A save never touches the previous settings
  until the new ones are written and checked.
* **Ready for the Dutch mesh.** Radio settings, regions and limits follow its advice. For
  another mesh, [change them](CONFIG.md#another-country-or-mesh).
* **Written in Rust.** Broken or malicious packets can't overwrite memory, every queue has a
  limit, and the packet decoder is fuzzed.

## Performance

How many real messages reach the repeaters of a simulated village, with the official firmware
1.19.0 and with MCRS. Both use the settings of the Dutch mesh.

<p align="center">
  <img src="docs/src/performance.svg" width="720" alt="Bar chart of the messages that arrive with both firmwares. The numbers are in the table linked below.">
</p>
<p align="center"><a href="docs/src/performance.md">The numbers of the chart as a table</a></p>

* **Normal traffic:** both deliver practically everything.
* **Replayed messages:** MCRS keeps working, while the official firmware loses a third or more.
* **Busy traffic:** MCRS delivers more, because its packets are shorter: 185 ms against 233 ms. In
  theory that allows 32 messages a minute instead of 26.
* **The catch:** they are shorter because the signal that announces a packet is. The official
  firmware makes it longer to be received more reliably, which the simulation can't show. With
  the same length, MCRS delivers slightly less than the official firmware in busy traffic. We
  still have to [test this on real radios](https://github.com/borrowcheckmate/mcrs/issues/47).
* **Adverts:** MCRS limits how often it repeats those of one node.
* **Junk messages are not solved.** To a repeater they look like real ones. The work on this is in
  [issue 11](https://github.com/borrowcheckmate/mcrs/issues/11).

Read this as a comparison, not as a prediction for a real mesh. The
[simulated mesh](docs/src/simulated-mesh.md) page has all numbers and how to measure them yourself.

## Compared with the official firmware

| | Official 1.19.0 | MCRS |
| --- | --- | --- |
| Packets remembered, against replays | 160 | **1024 to 2048** |
| Power cut while saving settings | Can lose them | **Keeps the previous ones** |
| Checks that the channel is free before sending | Off by default | **On** |
| Telnet and MQTT reports over Wi-Fi | No | **Yes**, on Heltec boards |
| Boards | **Many** | 7 |
| Sensors | **Many, and GPS** | Temperature of the chip |
| In use | **Widely** | Little |

## Boards

| Board | State |
| --- | --- |
| Heltec V3, Heltec T096, RAK4631, Seeed Solar P1, Seeed XIAO nRF52840 | Tested |
| Heltec V4 | V4.3 tested, other revisions not |
| Heltec WSL3 | Not tested |

"Tested" is what the original project reports, without the changes of this fork.

## Install

1. [Make a backup](docs/src/switch.md) if the board already is a repeater.
2. [Get the firmware and install it](docs/src/install.md).
3. Set a password and a name. The password is `meshcore` until you do.

You can manage it from the MeshCore app, over USB, and on Heltec boards over Telnet. See the
[everyday commands](docs/src/commands.md).

## About this fork

Most of this firmware was written by Neil Alexander, in
[neilalexander/mcrs](https://github.com/neilalexander/mcrs). This fork exists to develop faster.
General fixes are offered to the original, and its changes are merged in here.

Besides the points above, this fork adds to the original v0.3.2:

* Adverts with an invalid signature are not repeated.
* A repeater doesn't repeat its own messages or those addressed to it.
* Neighbours answer a discovery request at different moments, and only so often.

## Help out

Changes go into `develop`; `main` follows the original. Read [CONTRIBUTING.md](CONTRIBUTING.md)
for the workflow and [ARCHITECTURE.md](ARCHITECTURE.md) for how the code is laid out.

Codex helped to write some, but not all, of the original code. Thanks to the
[coreprotocol.org](https://coreprotocol.org) team, whose documentation made this possible.

## Licence

MIT. Copyright © 2026 Neil Alexander, who wrote [MCRS](https://github.com/neilalexander/mcrs), and
borrowcheckmate, for the changes in this fork.

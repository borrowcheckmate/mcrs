# Switch from the official firmware

Your repeater has a private key, which is its identity. Without that key it comes back as a new node.

- **nRF boards** (RAK4631, Solar P1, XIAO nRF52840, T096) take over the key and the settings at the first start of MCRS.
- **Heltec V3, V4 and WSL3** do the same, when you install the `-merged.bin` file over USB **without erasing the flash first**. Do not choose "erase" in a flash tool.

This has only been tested in simulation, not on a real board.

If MCRS ran on a Heltec board before, its settings from then are still there, and MCRS uses those instead of the official ones. To take over the official ones, remove them first:

```sh
espflash erase-region 0x620000 0x40000
```

Do not install MCRS on a Heltec board through the update page of the official firmware. That leaves no room for settings: MCRS would start with a new identity every time.

Not everything can be taken over. The list below shows what is kept and what is not. After switching, check the settings with `export config`.

So always make a backup first. You need a USB cable and a computer.

## What is taken over

Kept, when the value fits what MCRS allows:

| Setting | Notes |
|---|---|
| Private key | The identity. It must match its public key |
| Node name | Up to 31 characters. A name with any of `[ ] \ : , ? *` is not kept |
| Admin password | Up to 64 characters |
| Owner info | Up to 119 characters. A `\|` becomes a new line |
| Radio: frequency, bandwidth, spreading factor, coding rate, TX power, RX gain | A value MCRS does not accept is left out |
| Location | Only if the official firmware shares it, and it is not 0 |
| Repeat on or off | |
| Hop limits for floods, unscoped and adverts | Above 63 becomes 63 |
| Loop detection, path hash mode, multi-acks | |
| Advert interval | Under 60 minutes becomes 60 |
| Flood advert interval | |
| Airtime limit | Turned into a percentage |
| Regions | Up to 32. Each one allowed or denied, and the default region |
| Admins | Only contacts with the admin role |

Not kept. Set these again if you need them:

- The guest password and the read-only password.
- Contacts that are not admins. Add them again with their keys.
- The hop limit for messages with a region, when it is lower than 63. MCRS has no setting for it.
- The GPS settings, when GPS was on.
- Power saving, when it was on.
- The location, when the official firmware did not share it.
- The airtime limit, when it is the official default of 50%. MCRS uses its own default.
- Everything else. MCRS does not read other official settings.

If one value is outside what MCRS allows, only that setting is left out and MCRS uses its own default.

When files are damaged or missing:

- **The key file is damaged, or does not match its public key:** nothing is kept. MCRS starts with a new identity, and the repeater comes back as a new node. On nRF boards this also erases the official firmware's files.
- **`prefs.json` is damaged or cut off:** the settings before the damage are kept. The rest are not.
- **`prefs.json` is missing:** the settings of an older firmware are read instead. They are fewer.
- **The regions or contacts file cannot be read:** its settings are not kept.
- **A region name is damaged:** that region is left out. The others are kept.
- **There are more regions or admins than fit:** the extra ones are left out. The settings have room for about 4 KB.

A power cut during the switch does not lose the settings. On nRF boards the official files are kept until MCRS has saved them. On Heltec boards MCRS only reads them, and they stay on the board.

MCRS writes the list of what was not kept to its debug log, not to the console. Check the result with `export config` and your backup.

## With the migration page

`tools/migrate-repeater.html` in the repository copies the settings over USB. Download that file and open it in Chrome or Edge.

1. Connect the repeater while it still runs the official firmware, read its settings and download the backup.
2. [Install MCRS](install.md).
3. Connect again, fill in an admin password, and apply the backup. The page checks that the identity is the same.

The page also keeps the backup in the browser, readable for anyone who uses that browser. Press "Forget stored backup" when you are done.

## By hand

While the official firmware is still on it, run these in a serial terminal and keep the answers:

```text
get prv.key
get name
get radio
get tx
get lat
get lon
```

The first start of MCRS takes these over, so you only need the steps below for a value that was not kept (see the list above), or when the flash was erased. Set the key and restart. Then set the rest.

```text
set prv.key <the 128 characters>
reboot
```

## Keep in mind

- Anyone with the private key can pretend to be your repeater. Keep the backup private.
- Never run two repeaters with the same key at once.
- To go back, install the official firmware and give it the same key with `set prv.key`.
- On Heltec boards the official firmware's files, with the key, stay on the board, also after `erase config`. Before you give a board away, [erase the whole flash](install.md#erase-everything).

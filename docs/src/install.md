# Install and update

> Installing can erase what is on the board, including the private key. If it already is a repeater, [make a backup](switch.md) first.

## Get the firmware

This fork has no finished releases yet, only a [development build](https://github.com/borrowcheckmate/mcrs/releases/tag/development) of the newest code. Download the file for your board there.

To put your name, password and regions in the file before you install it, use the [setup page](setup.md): pick your device there, and it gets the firmware itself. In Chrome or Edge on a computer it can also install the `-merged.bin` and `-dfu-ota.zip` files over USB.

| File | Use |
| --- | --- |
| `…-merged.bin` | First install on a Heltec V3, V4 or WSL3 |
| `…-upgrade.bin` | Update one of those over Wi-Fi, from the [setup page](setup.md) or the repeater's own page, or [switch from the official firmware](switch.md#through-the-official-update-page) over Wi-Fi |
| `….uf2` | Install or update an nRF board over USB: RAK4631, Solar P1 and P1 Pro, XIAO nRF52840, T096 |
| `…-dfu-ota.zip` | Install or update an nRF board over USB from the [setup page](setup.md), or update it over Bluetooth |

Use only the file for your own board.

## Heltec V3, V4 and WSL3

With [espflash](https://github.com/esp-rs/espflash) installed and the board connected over USB:

```sh
espflash write-bin 0x0 mcrs-heltec-v3-<version>-merged.bin
```

This image only writes the first part of the memory, where the firmware goes. **Settings stay**: those of MCRS, or those of the official firmware, which MCRS then [takes over](switch.md). To update an MCRS repeater without USB, use the `-upgrade.bin` image:

1. Run `ota start`. The repeater serves a page on your Wi-Fi network, and answers with its address, such as `http://192.168.4.1/`. Without Wi-Fi settings it makes its own network, with address `192.168.4.1`.
2. Send the `-upgrade.bin` file to that address. Either open the address in a browser and upload the file there, or let the [setup page](setup.md) send it: pick your device and the file for an update, and use "Update over Wi-Fi" below the finished file.

Sending from the setup page works in Chrome or Edge on a computer, from version 142, after you choose "Allow" when the browser asks. It doesn't work in other browsers, or when the repeater runs an older MCRS: then use the repeater's own page. It has not been tried on a real board.

### Erase everything

This removes all settings and private keys, also those of the official firmware. [Make a backup](switch.md) first. Then run this, and install the `-merged.bin` image again:

```sh
espflash erase-flash
```

## nRF boards

1. Connect the board over USB and put it in its update mode:
   - If it runs MCRS, run `ota start usb`.
   - Otherwise, or when that doesn't work, press its reset button twice, quickly.
2. It shows up as a USB drive. Copy the `.uf2` file to it. The board restarts by itself.

To update over Bluetooth, run `ota start` and send the `.zip` file with the nRF Device Firmware Update app. This needs the [OTAFIX bootloader](https://github.com/oltaco/Adafruit_nRF52_Bootloader_OTAFIX). The repeater stops working until the update is done, so have a way to reach the board in case it fails.

Updating to a newer version of MCRS keeps the settings. An older version, or [upstream MCRS](https://github.com/neilalexander/mcrs), can't read them.

## A repeater out of reach

`tools/nearby_update.py` reads a repeater over the mesh through your companion radio, and saves its settings on your computer before an update. It doesn't install anything yet. It needs Python 3.10 or newer and `meshcore_py`:

```sh
pip install meshcore==2.3.25
python3 tools/nearby_update.py --ble "Tower"
```

Instead of `--ble`, use `--serial <port>` for a companion on USB, or `--tcp <host>:<port>` for one on the network. Close the MeshCore app first, as the companion takes one connection at a time. Name the repeater as it appears in the app, or give the start of its public key when two have the same name.

It asks the admin password and doesn't keep it. It shows the board, version, public key and battery, and writes the settings as `set` commands to a file in the current folder, or in `--out <folder>`. Passwords and other secrets are left out. A wrong password gets no answer from the repeater, just like one out of reach. Messages that reach the companion meanwhile are shown in the terminal, not in the app.

## First settings

Open a serial terminal on the USB port, or log in from the MeshCore app with the password `meshcore`. Then set at least a password and a name:

```text
set password <password>
set name <name>
```

The password can have at most 15 characters, because the app can't send more. A letter with an accent counts as two.

In the Netherlands, also add the regions of your place. Look them up with a [region tool](https://meshcore.envoyage.io/regions/) and paste the commands. Until then the repeater only passes on messages for `eu`, `bx` and `nl`.

Outside the Netherlands, [choose the settings of your own mesh](settings.md#another-country-or-mesh) first, or the repeater may hear nobody. See [Settings](settings.md) for the rest.

# Switch from the official firmware

Your repeater has a private key, which is its identity. Without that key it comes back as a new node.

- **nRF boards** (RAK4631, Solar P1, XIAO nRF52840, T096) take over the key and the settings at the first start of MCRS. This has only been tested in simulation, not on a real board.
- **Heltec V3, V4 and WSL3** lose both: the full image erases them. Keeping them is [being worked on](https://github.com/borrowcheckmate/mcrs/issues/18).

Not everything can be taken over. The access list only keeps admins, and guest passwords are lost. After switching, check the settings with `export config`.

So always make a backup first. You need a USB cable and a computer.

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

After installing MCRS, set the key and restart. Then set the rest.

```text
set prv.key <the 128 characters>
reboot
```

## Keep in mind

- Anyone with the private key can pretend to be your repeater. Keep the backup private.
- Never run two repeaters with the same key at once.
- To go back, install the official firmware and give it the same key with `set prv.key`.

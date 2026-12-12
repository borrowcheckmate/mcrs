# Switch from the official firmware

The official firmware stores its settings in a way that MCRS can't read yet. **The first start of MCRS erases them on nRF boards, and the full image erases them on Heltec V3, V4 and WSL3.** The private key is the identity of your repeater: without it, the repeater comes back as a new node. Taking the settings over by itself is [being worked on](https://github.com/borrowcheckmate/mcrs/issues/18).

So make a backup first. You need a USB cable and a computer.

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

# Everyday commands

Run these over USB or Telnet, or log in from the MeshCore app with the admin password. Without that password, the app can only use `status` and `neighbours`.

| Command | What it does |
| --- | --- |
| `status` | How the repeater is doing |
| `ver` | Firmware version, as [`firmware.ident`](settings.md#device) sets it |
| `board` | Type of board |
| `identity` | Public key, name and location |
| `neighbours` | Repeaters it heard directly |
| `discover.neighbours` | Asks the repeaters around to answer |
| `advert` | Announces itself to the whole mesh |
| `advert.zerohop` | Announces itself only to who hears it directly |
| `clock` | Current time, in seconds since 1970 |
| `clock sync` | Takes over the time of the app. Only works from the app, and only forward |
| `export config` | Shows the settings without secrets, only over USB or Telnet. `export config all` includes the secrets |
| `reboot` | Restarts |
| `ota start`, `ota stop` | Starts or stops taking a [firmware update](install.md) over Bluetooth (nRF boards) or Wi-Fi |
| `ota start usb` | Restarts an nRF board into the [update mode for USB](install.md#nrf-boards). Only over USB or Telnet |
| `ota status` | How the update stands |
| `hibernate <minutes>` | Sleeps for 1 to 44640 minutes. You can't reach it until then |
| `erase config` | **Erases all settings and the private key,** and restarts as a new node |

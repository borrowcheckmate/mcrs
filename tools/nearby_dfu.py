"""Updates an nRF52840 repeater over Bluetooth, for nearby_update.py: checks the
DFU package, finds the board's bootloader and sends the package with the
legacy Nordic DFU of nrf-ota (Apache-2.0).

The Adafruit bootloader, and its OTAFIX version, advertises as "AdaDFU" at the
board's address plus one in the last byte, or at the address itself when the
official firmware handed over to it. After a lost connection it advertises
again, and without a working application it stays in its update mode.
"""

import asyncio
import collections
import pathlib
import re

# The answers of `board` on MCRS and on the official firmware, by the board
# names in the published file names.
NRF_BOARDS = {
    "rak4631": ("RAK4631", "RAK 4631"),
    "solar-p1": ("SenseCAP Solar Node P1", "Seeed SenseCap Solar"),
    "xiao-nrf52840": ("XIAO nRF52840", "Seeed Xiao-nrf52"),
    "heltec-t096": ("Heltec T096",),
}
ESP_BOARDS = ("heltec-v3", "heltec-v4", "heltec-wsl3")
# From the lowest application start to the settings, as tools/nrf-uf2.py.
MAX_APPLICATION = 0xED000 - 0x27000
DFU_SERVICE = "00001530-1212-efde-1523-785feabcd123"
DFU_CONTROL_POINT = "00001531-1212-efde-1523-785feabcd123"
START_APPLICATION = bytes([0x01, 0x04])
SCAN_S = 5
SCANS = 12
TRIES = 3
MAC = re.compile(r"(?:[0-9A-F]{2}:){5}[0-9A-F]{2}")

# After `ota start`: MCRS has restarted into the bootloader, the official
# firmware waits for a connection until it restarts.
WAITING = ("The repeater may wait for its firmware: send the file with the nRF Device "
           "Firmware Update app, or install it over USB.")

Advert = collections.namedtuple("Advert", "address name uuids")


class Stop(Exception):
    """Ends the run with a message for the owner."""


def failures():
    """What a Bluetooth transfer raises when it breaks off."""
    from bleak.exc import BleakError
    from nrf_ota import DFUError
    return (DFUError, BleakError, OSError, EOFError, TimeoutError)


def board_of(file_name):
    """The board a file is for, going by its name, or None."""
    names = "|".join(list(NRF_BOARDS) + list(ESP_BOARDS))
    found = re.search(names, file_name, re.IGNORECASE)
    return found[0].lower() if found else None


def commit_of(file_name):
    """The commit in the name of a published file, which `ver` also shows."""
    found = re.search(r"-g([0-9a-f]{8})", file_name)
    return found[1] if found else None


def fits(board, answer):
    """Whether a repeater that answers `board` with `answer` is `board`."""
    plain = lambda text: re.sub(r"[^a-z0-9]", "", text.lower())
    return plain(answer) in map(plain, NRF_BOARDS[board])


def check_file(path):
    """The board of a DFU package and its contents, or Stop when it is damaged
    or not for an nRF board."""
    from nrf_ota import DFUError, parse_dfu_zip
    from nrf_ota.dfu import crc16_ccitt
    name = pathlib.Path(path).name
    board = board_of(name)
    if board is None:
        raise Stop(f"The name {name} doesn't say which board it is for. "
                   "Keep the name the file was downloaded with.")
    if board in ESP_BOARDS:
        raise Stop(f"{name} is for a Heltec board, which updates over Wi-Fi. "
                   "This updates nRF boards over Bluetooth.")
    try:
        package = parse_dfu_zip(str(path))
    except (DFUError, OSError) as error:
        raise Stop(f"{name} is damaged or not a DFU package: {error}") from error
    crc = crc16_ccitt(package.firmware)
    if package.crc16 is None or package.init_packet[-2:] != crc.to_bytes(2, "little"):
        raise Stop(f"{name} is damaged: the firmware doesn't match its CRC.")
    if len(package.firmware) > MAX_APPLICATION:
        raise Stop(f"{name} is larger than an application may be.")
    return board, package


def mac_of(reply):
    """The Bluetooth address in an answer to `start ota`, as the official firmware gives it."""
    found = MAC.search(reply.upper())
    return found[0] if found else None


def is_bootloader(advert):
    return "DFU" in advert.name.upper() or (DFU_SERVICE in advert.uuids
                                            and not is_handover(advert))


def is_handover(advert):
    """The official firmware after `start ota`: its DFU service, under the name `<board>_OTA`."""
    return advert.name.upper().endswith("_OTA")


def near(mac):
    """Where the board with address `mac` advertises its bootloader."""
    last = (int(mac[-2:], 16) + 1) % 256
    return {mac, f"{mac[:-2]}{last:02X}"}


def pick(adverts, wanted, mac):
    """The address of our board among the `adverts` that are `wanted`, None
    when it isn't there yet. Stops when it can't tell which one is ours."""
    waiting = [a for a in adverts if wanted(a)]
    # macOS gives its own identifiers instead of addresses.
    if mac and waiting and all(MAC.fullmatch(a.address.upper()) for a in waiting):
        mine = [a for a in waiting if a.address.upper() in near(mac)]
        if len(mine) == 1:
            return mine[0].address
        waiting = mine
    if len(waiting) > 1:
        raise Stop(f"{len(waiting)} boards wait for an update over Bluetooth, and this "
                   "computer can't tell which one is ours, so it sends nothing. " + WAITING)
    return waiting[0].address if waiting else None


class Bluetooth:
    """This computer's Bluetooth, through bleak."""

    def __init__(self):
        self.devices = {}

    async def scan(self, seconds):
        from bleak import BleakScanner
        found = await BleakScanner.discover(timeout=seconds, return_adv=True)
        self.devices = {address: device for address, (device, _) in found.items()}
        return [Advert(address, advert.local_name or device.name or "",
                       [uuid.lower() for uuid in advert.service_uuids])
                for address, (device, advert) in found.items()]

    async def connect(self, address):
        from bleak import BleakClient
        client = BleakClient(self.devices.get(address, address))
        await client.connect(timeout=30)
        return client


async def scan(bluetooth):
    try:
        return await bluetooth.scan(SCAN_S)
    except failures() as error:
        raise Stop(f"Bluetooth isn't available: {error}") from error


async def ready(bluetooth):
    """Stops when Bluetooth doesn't work, or when another board already waits
    for an update, which could be taken for ours."""
    waiting = [a for a in await scan(bluetooth) if is_bootloader(a) or is_handover(a)]
    if waiting:
        raise Stop(f"{waiting[0].name or 'A board'} nearby already waits for an update over "
                   "Bluetooth, and could be taken for this one. Finish or restart it first.")


async def find(bluetooth, wanted, mac, what):
    for _ in range(SCANS):
        address = pick(await scan(bluetooth), wanted, mac)
        if address:
            return address
    raise Stop(f"Found no {what} over Bluetooth. " + WAITING)


async def disconnect(client):
    try:
        await client.disconnect()
    except failures():
        pass


async def hand_over(bluetooth, mac, say):
    """Asks the official firmware, after `start ota`, to restart into its bootloader."""
    address = await find(bluetooth, is_handover, mac, "repeater waiting for an update")
    say("Restarting it into its bootloader.")
    try:
        client = await bluetooth.connect(address)
    except failures() as error:
        raise Stop(f"Can't connect to the repeater over Bluetooth: {error}") from error
    try:
        await client.start_notify(DFU_CONTROL_POINT, lambda *_: None)
        await client.write_gatt_char(DFU_CONTROL_POINT, START_APPLICATION, response=True)
    except failures():
        pass  # The restart may cut the answer off; finding the bootloader tells.
    finally:
        await disconnect(client)


async def send(bluetooth, address, package, say):
    from nrf_ota.dfu import DEFAULT_PRN, LegacyDFU
    shown = set()

    def progress(percent):
        quarter = int(percent // 25) * 25
        if 0 < quarter < 100 and quarter not in shown:
            shown.add(quarter)
            say(f"Sent {quarter}%.")

    client = await bluetooth.connect(address)
    try:
        dfu = LegacyDFU(client, on_progress=progress)
        await dfu.start()
        await dfu.start_dfu(len(package.firmware))
        await dfu.init_dfu(package.init_packet)
        await dfu.send_firmware(package.firmware, packets_per_notification=DEFAULT_PRN)
        await dfu.activate_and_reset()
    finally:
        await disconnect(client)


async def install(bluetooth, package, mac, say):
    """Sends `package` to our board's bootloader, and again after a failed transfer."""
    for attempt in range(1, TRIES + 1):
        address = await find(bluetooth, is_bootloader, mac, "bootloader")
        say(f"Sending the firmware to the bootloader ({attempt} of {TRIES}).")
        try:
            await send(bluetooth, address, package, say)
            return
        except failures() as error:
            say(f"The transfer failed: {error or type(error).__name__}")
        await asyncio.sleep(1)
    raise Stop(f"The transfer failed {TRIES} times. " + WAITING)

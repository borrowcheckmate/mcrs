"""Bluetooth for the tests of nearby_update.py: nRF boards whose Adafruit
bootloader takes a legacy DFU, linked to the repeaters of
simulated_companion.py. It stands in for nearby_dfu.Bluetooth, and answers
like the OTAFIX bootloader does in lib/sdk11/.../dfu_transport_ble.c: it
advertises as AdaDFU at the board's address plus one, or at the address
itself after the official firmware handed over, advertises again after a
lost connection, and checks the image's CRC before it starts it.
"""

import asyncio
import binascii
import struct
import uuid

from bleak.exc import BleakError

from nearby_dfu import DFU_SERVICE, Advert, near

CONTROL_POINT = "00001531-1212-efde-1523-785feabcd123"
PACKET = "00001532-1212-efde-1523-785feabcd123"
SUCCESS, CRC_ERROR = 0x01, 0x05


class Board:
    """The Bluetooth side of a repeater. `official` boards answer `start ota`
    with their address and wait for a hand-over, MCRS boards restart into the
    bootloader at `ota start`. `drops` are the image sizes at which a
    transfer loses its connection, once each. `comes_back` changes the
    repeater after an update: a version, key or settings."""

    def __init__(self, repeater, mac, official=False, drops=(), comes_back=None):
        self.repeater, self.mac, self.official = repeater, mac, official
        self.drops = list(drops)
        self.comes_back = comes_back or {}
        self.mode = "app"
        self.address = mac
        self.installed = None
        repeater.ota = self.ota

    def ota(self, command):
        if command != ("start ota" if self.official else "ota start"):
            return "Err - ??"
        if self.official:
            self.mode = "handover"
            return f"OK - mac: {self.mac}"
        self.enter_bootloader(max(near(self.mac) - {self.mac}))
        return "OTA: rebooting into the bootloader"

    def enter_bootloader(self, address):
        self.mode, self.address = "bootloader", address
        self.repeater.answers = False

    def advert(self):
        if self.mode == "handover":
            return Advert(self.mac, "XIAO_NRF52_OTA", [DFU_SERVICE])
        if self.mode == "bootloader":
            return Advert(self.address, "AdaDFU", [DFU_SERVICE])
        return None

    def restart(self, image):
        self.installed, self.mode, self.address = image, "app", self.mac
        for name, value in self.comes_back.items():
            setattr(self.repeater, name, bytes.fromhex(value) if name == "key" else value)
        self.repeater.answers, self.repeater.admin = True, False


class Client:
    """One connection to a board, as bleak's client gives it."""

    def __init__(self, board):
        self.board, self.is_connected = board, True
        self.notify = None
        self.state, self.size, self.init, self.image = None, 0, b"", b""
        self.prn, self.packets, self.valid = 0, 0, False

    async def disconnect(self):
        self.is_connected = False

    async def start_notify(self, characteristic, callback):
        self.check()
        self.notify = callback

    async def write_gatt_char(self, characteristic, data, response=False):
        self.check()
        await asyncio.sleep(0)
        data = bytes(data)
        if self.board.mode == "handover":
            if data == bytes([0x01, 0x04]):
                # The official firmware keeps the address for its bootloader.
                self.board.enter_bootloader(self.board.mac)
                self.lose()
            return
        if characteristic == PACKET:
            self.packet(data)
        else:
            self.command(data)

    def check(self):
        if not self.is_connected:
            raise BleakError("Not connected")

    def lose(self):
        self.is_connected = False
        raise BleakError("Disconnected")

    def answer(self, *data):
        self.notify(CONTROL_POINT, bytearray(data))

    def command(self, data):
        if data == bytes([0x01, 0x04]):
            self.state = "size"
        elif data == bytes([0x02, 0x00]):
            self.state, self.init = "init", b""
        elif data == bytes([0x02, 0x01]):
            self.answer(0x10, 0x02, SUCCESS)
        elif data[0] == 0x08:
            self.prn = int.from_bytes(data[1:3], "little")
        elif data == bytes([0x03]):
            self.state, self.image, self.packets = "image", b"", 0
        elif data == bytes([0x04]):
            self.valid = binascii.crc_hqx(self.image, 0xFFFF) == int.from_bytes(self.init[-2:], "little")
            self.answer(0x10, 0x04, SUCCESS if self.valid else CRC_ERROR)
        elif data == bytes([0x05]) and self.valid:
            self.board.restart(self.image)
            self.is_connected = False

    def packet(self, data):
        if self.state == "size":
            self.size = struct.unpack("<III", data)[2]
            self.answer(0x10, 0x01, SUCCESS)
        elif self.state == "init":
            self.init += data
        elif self.state == "image":
            self.image += data
            self.packets += 1
            if self.board.drops and len(self.image) >= self.board.drops[0]:
                self.board.drops.pop(0)
                self.lose()
            if len(self.image) >= self.size:
                self.answer(0x10, 0x03, SUCCESS)
            elif self.prn and self.packets % self.prn == 0:
                self.answer(0x11, *struct.pack("<I", len(self.image)))


class Bluetooth:
    """This computer's Bluetooth with `boards` in reach. `hide_addresses` gives
    identifiers instead, as macOS does. `later` are adverts of other boards
    that show from the second scan on."""

    def __init__(self, boards, hide_addresses=False, available=True, later=()):
        self.boards, self.hide, self.available = boards, hide_addresses, available
        self.later = list(later)
        self.scans = 0

    def shown(self, address):
        return str(uuid.uuid5(uuid.NAMESPACE_OID, address)).upper() if self.hide else address

    async def scan(self, seconds):
        await asyncio.sleep(0)
        if not self.available:
            raise BleakError("Bluetooth is turned off")
        self.scans += 1
        adverts = [b.advert() for b in self.boards] + (self.later if self.scans > 1 else [])
        return [a._replace(address=self.shown(a.address)) for a in adverts if a]

    async def connect(self, address):
        await asyncio.sleep(0)
        for board in self.boards:
            if board.advert() and self.shown(board.address) == address:
                return Client(board)
        raise BleakError(f"Device with address {address} was not found")

"""A companion radio and the repeaters it reaches over the mesh, for the tests
of nearby_update.py. It speaks the companion protocol over TCP, as the
official companion firmware does over Wi-Fi, and answers like the official
firmware and Terp do: a wrong password gets no answer, an empty one a guest
login, and a CLI command whose timestamp is not newer than the last is ignored.
"""

import asyncio
import struct
import time

GET_CONTACTS, GET_TIME, APP_START, SEND_TEXT, SYNC_NEXT = 0x04, 0x05, 0x01, 0x02, 0x0A
LOGIN, LOGOUT, BINARY_REQUEST = 0x1A, 0x1D, 0x32
REPEATER_TYPE, STATUS_REQUEST = 2, 0x01
# Short, so that a run without an answer takes half a second.
SUGGESTED_TIMEOUT_MS = 400


class Repeater:
    """A repeater in the companion's contacts."""

    def __init__(self, name, key, password="secret", board="Heltec V3",
                 version="v0.1.5 MCRS", settings=None, battery_mv=4012, answers=True):
        self.name, self.key, self.password = name, bytes.fromhex(key), password
        self.board, self.version, self.battery_mv = board, version, battery_mv
        self.settings = settings if settings is not None else {"name": name, "tx": "22"}
        self.answers = answers
        # Answers `ota start` and `start ota`, as simulated_bluetooth.Board does.
        self.ota = None
        self.admin = False
        self.last_timestamp = 0
        self.commands = []

    def cli(self, command):
        if command == "ver":
            return self.version
        if command == "board":
            return self.board
        if command == "get public.key":
            return "> " + self.key.hex()
        if command in ("ota start", "start ota") and self.ota:
            return self.ota(command)
        key = command.removeprefix("get ")
        if key in self.settings:
            return "> " + self.settings[key]
        return "Unknown config: " + key


class Companion:
    """Serves one client at a time on 127.0.0.1. `drop_when` may close the
    connection when it returns true for a received frame."""

    def __init__(self, repeaters, clock_ahead=100, drop_when=None):
        self.repeaters, self.clock_ahead, self.drop_when = repeaters, clock_ahead, drop_when
        self.inbox = []
        self.writer = None
        self.server = None

    async def start(self):
        self.server = await asyncio.start_server(self.serve, "127.0.0.1", 0)
        return self.server.sockets[0].getsockname()[1]

    async def stop(self):
        self.server.close()
        await self.server.wait_closed()

    def now(self):
        return int(time.time()) + self.clock_ahead

    def send(self, frame):
        if self.writer and not self.writer.is_closing():
            self.writer.write(b">" + len(frame).to_bytes(2, "little") + frame)

    def push(self, frame):
        # Answers over the mesh come later than the companion's own.
        asyncio.get_running_loop().call_later(0.05, self.send, frame)

    async def serve(self, reader, writer):
        self.writer = writer
        try:
            while True:
                head = await reader.readexactly(3)
                data = await reader.readexactly(int.from_bytes(head[1:], "little"))
                if head[0] != 0x3C or (self.drop_when and self.drop_when(data)):
                    break
                for frame in self.answer(data):
                    self.send(frame)
                await writer.drain()
        except (asyncio.IncompleteReadError, ConnectionError):
            pass
        finally:
            writer.close()

    def find(self, prefix):
        return next((r for r in self.repeaters if r.key.startswith(prefix)), None)

    def sent(self):
        return bytes([0x06, 1]) + bytes(4) + struct.pack("<I", SUGGESTED_TIMEOUT_MS)

    def answer(self, data):
        code = data[0]
        if code == APP_START:
            return [bytes([0x05, 1, 22, 22]) + bytes(32) + bytes(8) + bytes(4)
                    + struct.pack("<II", 869618, 62500) + bytes([8, 8]) + b"companion"]
        if code == GET_TIME:
            return [bytes([0x09]) + struct.pack("<I", self.now())]
        if code == GET_CONTACTS:
            return ([bytes([0x02]) + struct.pack("<I", len(self.repeaters))]
                    + [self.contact(r) for r in self.repeaters]
                    + [bytes([0x04]) + bytes(4)])
        if code == LOGIN:
            self.login(self.find(data[1:33]), data[33:].decode())
            return [self.sent()]
        if code == SEND_TEXT:
            timestamp = int.from_bytes(data[3:7], "little")
            self.command(self.find(data[7:13]), timestamp, data[13:].decode())
            return [self.sent()]
        if code == SYNC_NEXT:
            return [self.inbox.pop(0) if self.inbox else bytes([0x0A])]
        if code == BINARY_REQUEST:
            repeater = self.find(data[1:33])
            tag = b"\x01\x02\x03\x04"
            if repeater and repeater.answers and repeater.admin and data[33] == STATUS_REQUEST:
                self.push(bytes([0x8C, 0]) + tag + struct.pack("<H", repeater.battery_mv) + bytes(56))
            return [bytes([0x06, 1]) + tag + struct.pack("<I", SUGGESTED_TIMEOUT_MS)]
        if code == LOGOUT:
            repeater = self.find(data[1:33])
            if repeater:
                repeater.admin = False
            return [bytes([0x00])]
        return [bytes([0x01, 1])]

    def contact(self, repeater):
        name = repeater.name.encode().ljust(32, b"\0")
        return (bytes([0x03]) + repeater.key + bytes([REPEATER_TYPE, 0, 0]) + bytes(64) + name
                + bytes(16))

    def login(self, repeater, password):
        if not repeater or not repeater.answers or password not in ("", repeater.password):
            return
        repeater.admin = password == repeater.password
        repeater.last_timestamp = self.now()
        self.push(bytes([0x85, int(repeater.admin)]) + repeater.key[:6]
                  + struct.pack("<I", self.now()) + bytes([3 if repeater.admin else 0, 1]))

    def command(self, repeater, timestamp, text):
        if not repeater or not repeater.answers:
            return
        repeater.commands.append(text)
        if not repeater.admin or timestamp <= repeater.last_timestamp:
            return
        repeater.last_timestamp = timestamp
        self.inbox.append(bytes([0x10, 0, 0, 0]) + repeater.key[:6] + bytes([0, 1])
                          + struct.pack("<I", timestamp) + repeater.cli(text).encode())
        self.push(bytes([0x83]))

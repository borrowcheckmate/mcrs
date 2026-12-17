#!/usr/bin/env python3
"""Reads a repeater over the mesh through your companion radio, and saves its
settings on this computer. It finds the repeater among the companion's
contacts by name or public key, and asks for the admin password.

Needs meshcore_py: pip install meshcore==2.3.25
"""

import argparse
import asyncio
import datetime
import getpass
import logging
import pathlib
import re
import sys
import time

# Settings that both firmwares may know. Secrets are left out: they would end
# up in a file on this computer.
SETTINGS = [
    "name", "radio", "tx", "lat", "lon", "repeat", "advert.interval",
    "flood.advert.interval", "af", "owner.info", "flood.max.unscoped",
    "flood.max.advert", "path.hash.mode", "multi.acks", "loop.detect",
    "dutycycle", "rxdelay", "txdelay", "direct.txdelay", "agc.reset.interval",
    "int.thresh", "radio.rxgain", "allow.read.only", "flood.max", "bridge.type",
    "bridge.enabled", "bridge.delay", "bridge.source", "bridge.baud",
    "bridge.channel", "adc.multiplier", "wifi.ssid",
]
REPEATER = 2
# Below this, wait at least this long for an answer over the mesh.
MIN_WAIT_S = 0.5
COMPANION_TIMEOUT_S = 5


class Stop(Exception):
    """Ends the run with a message for the owner."""


def find(contacts, wanted):
    """The repeater whose name is `wanted`, or whose public key starts with it."""
    wanted = wanted.strip()
    key = wanted.lower() if re.fullmatch(r"[0-9a-fA-F]{2,64}", wanted) else None
    found = [c for c in contacts.values() if c["type"] == REPEATER
             and (c["adv_name"] == wanted or (key and c["public_key"].startswith(key)))]
    if not found:
        raise Stop(f"No repeater {wanted!r} among the companion's contacts. "
                   "Wait for its advert, or add it in the app.")
    if len(found) > 1:
        keys = ", ".join(c["public_key"][:12] for c in found)
        raise Stop(f"{len(found)} repeaters match {wanted!r}: {keys}. "
                   "Give the start of the public key instead.")
    return found[0]


class Session:
    """A login on one repeater, through the companion `mc`."""

    def __init__(self, mc, contact, say):
        self.mc, self.contact, self.say = mc, contact, say
        self.prefix = contact["public_key"][:12]
        self.timestamp = 0

    def check(self, event, what):
        from meshcore import EventType
        if not self.mc.is_connected:
            raise Stop("Lost the connection to the companion.")
        if event is None or event.type == EventType.ERROR:
            raise Stop(f"The companion refused {what}.")
        return event

    def wait_s(self, sent):
        return max(sent.payload["suggested_timeout"] / 800, MIN_WAIT_S)

    async def first(self, events, timeout):
        """The first of `events` within `timeout`, or None. Stops early when
        the companion goes away."""
        tasks = [asyncio.ensure_future(self.mc.wait_for_event(e, f, timeout)) for e, f in events]
        try:
            pending = set(tasks)
            while pending:
                done, pending = await asyncio.wait(pending, timeout=0.2,
                                                   return_when=asyncio.FIRST_COMPLETED)
                for task in done:
                    if task.result():
                        return task.result()
                if not self.mc.is_connected:
                    raise Stop("Lost the connection to the companion.")
            return None
        finally:
            for task in tasks:
                task.cancel()

    async def login(self, password):
        from meshcore import EventType
        mine = {"pubkey_prefix": self.prefix}
        waiting = [(EventType.LOGIN_SUCCESS, mine), (EventType.LOGIN_FAILED, mine)]
        # Subscribe before sending, so a quick answer isn't missed.
        answer = asyncio.ensure_future(self.first(waiting, 60))
        try:
            sent = self.check(await self.mc.commands.send_login(self.contact, password), "the login")
            done, _ = await asyncio.wait([answer], timeout=self.wait_s(sent))
        finally:
            answer.cancel()
        result = answer.result() if done else None
        if result is None:
            raise Stop("No answer to the login: a wrong password gets none, or the "
                       "repeater is out of reach.")
        if result.type == EventType.LOGIN_FAILED or not result.payload.get("is_admin"):
            raise Stop("Logged in without admin rights: wrong password.")
        # A command needs a newer timestamp than the login, which the companion's clock gave.
        now = self.check(await self.mc.commands.get_time(), "the time")
        self.timestamp = max(int(time.time()), now.payload["time"])

    async def drain(self):
        """Reads what waits in the companion, so an old answer isn't taken for a new one."""
        from meshcore import EventType
        while True:
            event = self.check(await self.mc.commands.get_msg(), "reading messages")
            if event.type == EventType.NO_MORE_MSGS:
                return
            self.note(event)

    def note(self, event):
        # The tool takes these from the companion, so the app won't show them.
        if "text" in event.payload:
            self.say(f"Received meanwhile: {event.payload['text']}")

    async def ask(self, command):
        """Sends a CLI command and returns the repeater's answer."""
        from meshcore import EventType
        self.timestamp += 1
        sent = self.check(await self.mc.commands.send_cmd(self.contact, command, self.timestamp),
                          f"'{command}'")
        deadline = asyncio.get_running_loop().time() + self.wait_s(sent)
        while (left := deadline - asyncio.get_running_loop().time()) > 0:
            event = self.check(await self.mc.commands.get_msg(), "reading messages")
            if event.type == EventType.NO_MORE_MSGS:
                # In slices, in case the push came before this listens.
                await self.first([(EventType.MESSAGES_WAITING, None)], min(left, 1))
            elif event.payload.get("pubkey_prefix") == self.prefix:
                return event.payload["text"].strip()
            else:
                self.note(event)
        raise Stop(f"No answer to '{command}'.")

    async def battery_mv(self):
        status = await self.mc.commands.req_status_sync(self.contact, min_timeout=MIN_WAIT_S)
        if not self.mc.is_connected:
            raise Stop("Lost the connection to the companion.")
        if not status:
            raise Stop("No answer to the status request.")
        return status["bat"]


async def read(mc, wanted, ask_password, say):
    """Logs in on the repeater and reads it. Returns its details and settings."""
    contacts = await mc.commands.get_contacts()
    if contacts.payload is None or "reason" in contacts.payload:
        raise Stop("The companion didn't give its contacts.")
    contact = find(contacts.payload, wanted)
    say(f"Found {contact['adv_name']} ({contact['public_key'][:12]}).")
    session = Session(mc, contact, say)
    await session.drain()
    await session.login(ask_password(f"Admin password of {contact['adv_name']}: "))
    say("Logged in.")
    try:
        details = {
            "board": await session.ask("board"),
            "version": await session.ask("ver"),
            "public key": (await session.ask("get public.key")).removeprefix("> ").lower(),
        }
        if details["public key"] != contact["public_key"]:
            raise Stop("The repeater answers with another public key than its contact has.")
        settings = {}
        for key in SETTINGS:
            answer = await session.ask("get " + key)
            if answer.startswith("> "):
                settings[key] = answer[2:].strip()
        details["battery"] = f"{await session.battery_mv()} mV"
    finally:
        if mc.is_connected:
            await mc.commands.send_logout(contact)
    return contact["adv_name"], details, settings


def save(folder, name, details, settings):
    """Writes the settings as `set` commands, which the console and the setup
    page take back. Never overwrites a file."""
    now = datetime.datetime.now(datetime.timezone.utc)
    safe = re.sub(r"[^A-Za-z0-9_.-]+", "_", name).strip("._") or "repeater"
    path = pathlib.Path(folder) / f"{safe}-{details['public key'][:8]}-{now:%Y%m%d-%H%M%S}.txt"
    lines = [f"# Settings of {name}, read {now:%Y-%m-%d %H:%M} UTC"]
    lines += [f"# {key}: {value}" for key, value in details.items()]
    lines += [f"set {key} {value}" for key, value in settings.items()]
    with path.open("x", encoding="utf-8") as file:
        file.write("\n".join(lines) + "\n")
    return path


async def connect(args):
    from meshcore import MeshCore
    options = {"default_timeout": COMPANION_TIMEOUT_S, "only_error": True}
    try:
        if args.tcp:
            host, _, port = args.tcp.rpartition(":")
            mc = await MeshCore.create_tcp(host, int(port), **options)
        elif args.serial:
            mc = await MeshCore.create_serial(args.serial, **options)
        else:
            mc = await MeshCore.create_ble(args.ble or None, **options)
    except (OSError, ValueError, ConnectionError) as error:
        raise Stop(f"Can't reach the companion: {error}") from error
    if mc is None:
        raise Stop("The companion doesn't answer.")
    return mc


async def run(args, ask_password, say):
    mc = await connect(args)
    try:
        name, details, settings = await read(mc, args.repeater, ask_password, say)
    finally:
        await mc.disconnect()
    for key, value in details.items():
        say(f"{key.capitalize()}: {value}")
    say(f"Saved {len(settings)} settings in {save(args.out, name, details, settings)}")


def main(argv=None, ask_password=getpass.getpass, say=print):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    via = parser.add_mutually_exclusive_group(required=True)
    via.add_argument("--ble", nargs="?", const="", metavar="ADDRESS",
                     help="companion over Bluetooth; without an address, the first one found")
    via.add_argument("--serial", metavar="PORT", help="companion on a USB port")
    via.add_argument("--tcp", metavar="HOST:PORT", help="companion over the network")
    parser.add_argument("--out", default=".", type=pathlib.Path,
                        help="folder for the settings file (default: here)")
    parser.add_argument("repeater", help="name, or the start of the public key")
    args = parser.parse_args(argv)
    logging.basicConfig(level=logging.ERROR)
    try:
        asyncio.run(run(args, ask_password, say))
    except ImportError:
        print("Needs meshcore_py: pip install meshcore==2.3.25", file=sys.stderr)
        return 1
    except Stop as stop:
        print(stop, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

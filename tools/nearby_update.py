#!/usr/bin/env python3
"""Reads a repeater over the mesh through your companion radio, and saves its
settings on this computer. It finds the repeater among the companion's
contacts by name or public key, and asks for the admin password. With
--firmware it then updates an nRF52840 repeater over this computer's
Bluetooth, and checks that it comes back with the same identity and settings.

Needs meshcore_py, and nrf-ota to update:
pip install meshcore==2.3.25 nrf-ota==0.6.0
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

import nearby_dfu
from nearby_dfu import Stop

# Settings that both firmwares may know. Secrets are left out: they would end
# up in a file on this computer.
SETTINGS = [
    "name", "radio", "tx", "lat", "lon", "repeat", "advert.interval",
    "flood.advert.interval", "af", "owner.info", "flood.max.unscoped",
    "flood.max.advert", "path.hash.mode", "multi.acks", "loop.detect",
    "dutycycle", "rxdelay", "txdelay", "direct.txdelay", "agc.reset.interval",
    "int.thresh", "radio.rxgain", "allow.read.only", "flood.max", "bridge.type",
    "bridge.enabled", "bridge.delay", "bridge.source", "bridge.baud",
    "bridge.channel", "adc.multiplier", "wifi.ssid", "wifi.telnet", "usb.console",
    "lowvoltage.enabled", "lowvoltage.sleep", "lowvoltage.wake", "lowvoltage.interval",
    "sensor.interval", "tier", "firmware.ident", "dc.gate", "dc.gate.thresh",
    "dc.gate.hyst", "advert.limit", "radio.preamble", "ntp",
]
# `get` keys of the firmware that are deliberately not copied: secrets, what
# `radio` already holds, and read-only status. A test checks cli.rs against both lists.
NOT_COPIED = ["public.key", "prv.key", "password", "wifi.pass", "freq", "status", "dc.gate.status"]
# Read with `filter ...`, written back as `filter ...` lines.
FILTERS = ["malformed", "age", "rate"]
REPEATER = 2
# Below this, wait at least this long for an answer over the mesh.
MIN_WAIT_S = 0.5
COMPANION_TIMEOUT_S = 5
# Below this the board could die halfway, and a half update needs a visit.
MIN_BATTERY_MV = 3600
# The bootloader that keeps waiting after a failed transfer from `ota start`.
SAFE_BOOTLOADER = "OTAFIX"
RESTART_S = 15
LOGINS = 6
LOGIN_PAUSE_S = 10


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


async def read(mc, wanted, ask_password, say, then=None):
    """Logs in on the repeater and reads it. Returns its details and settings.
    `then(session, details, settings)` runs before the logout."""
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
        for name in FILTERS:
            answer = await session.ask(f"filter {name}")
            if answer.startswith("> "):
                settings[f"filter {name}"] = answer[2:].strip()
        watched = await session.ask("filter watch")
        if watched.startswith("> "):
            # Public is always watched; the rest is shown as a comma list.
            settings["filter watch"] = ",".join(c for c in watched[2:].split(",") if c and c != "Public")
        details["battery"] = f"{await session.battery_mv()} mV"
        if then:
            await then(session, details, settings)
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
    for key, value in settings.items():
        if key == "filter watch":
            lines += [f"filter watch add {name}" for name in value.split(",") if name]
        elif key.startswith("filter "):
            lines.append(f"{key} {value}")
        else:
            lines.append(f"set {key} {value}")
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


async def start_update(session, board, details, bluetooth, say):
    """Refuses another board or an almost empty battery, and otherwise sends
    `ota start`. Returns the Bluetooth address the repeater answers with."""
    if not nearby_dfu.fits(board, details["board"]):
        raise Stop(f"The file is for {board}, and this repeater is a {details['board']}.")
    battery_mv = int(details["battery"].split()[0])
    if battery_mv == 0:
        say("The repeater doesn't measure its battery.")
    elif battery_mv < MIN_BATTERY_MV:
        raise Stop(f"The battery is almost empty ({battery_mv} mV). Update when it is above "
                   f"{MIN_BATTERY_MV} mV.")
    ours = is_ours(details["version"])
    # Terp doesn't know its bootloader.
    loader = "" if ours else await session.ask("get bootloader.ver")
    if SAFE_BOOTLOADER not in loader.upper():
        say(f"Warning: the bootloader is not known to be {SAFE_BOOTLOADER}. Others may not "
            "wait again after a failed transfer, and then the board needs a USB cable.")
    await nearby_dfu.ready(bluetooth)
    command = "ota start" if ours else "start ota"
    try:
        reply = await session.ask(command)
    except Stop as stop:
        raise Stop(f"{stop} {nearby_dfu.WAITING}") from stop
    if not reply.startswith("OTA: rebooting into the bootloader" if ours else "OK"):
        raise Stop(f"The repeater refused '{command}': {reply}")
    say(f"Sent '{command}'.")
    return nearby_dfu.mac_of(reply)


async def read_after(mc, before, ask_password, say):
    """Logs in again after the update, by the public key from before."""
    for attempt in range(LOGINS):
        await asyncio.sleep(RESTART_S if attempt == 0 else LOGIN_PAUSE_S)
        try:
            return await read(mc, before["public key"], ask_password, say)
        except Stop as stop:
            if not mc.is_connected:
                raise
            last = stop
    contacts = (await mc.commands.get_contacts()).payload or {}
    if any(c.get("type") == REPEATER and c["adv_name"] == before["name"]
           and c["public_key"] != before["public key"] for c in contacts.values()):
        raise Stop("A repeater with its name came back with another public key: it lost "
                   "its identity.")
    raise Stop(f"The repeater doesn't answer after the update. {last}")


def compare(before, after, commit, say):
    """Stops unless the repeater runs the new firmware with the same settings."""
    if commit and commit not in after[1]["version"]:
        raise Stop(f"The repeater runs {after[1]['version']}, not the new firmware.")
    say(f"Version: {before[1]['version']} -> {after[1]['version']}")
    changed = [key for key in {**before[2], **after[2]} if before[2].get(key) != after[2].get(key)]
    for key in changed:
        say(f"{key}: {before[2].get(key)} -> {after[2].get(key)}")
    if changed:
        raise Stop(f"{len(changed)} settings differ after the update. The file has the old ones.")
    say("Same public key and settings as before.")


async def run(args, ask_password, say, bluetooth):
    package = None
    if args.firmware:
        board, package = nearby_dfu.check_file(args.firmware)
    asked = []

    def password(prompt):
        # Kept for the login after the update, never saved.
        if not asked:
            asked.append(ask_password(prompt))
        return asked[0]

    async def prepare(session, details, settings):
        for key, value in details.items():
            say(f"{key.capitalize()}: {value}")
        say(f"Saved {len(settings)} settings in "
            f"{save(args.out, session.contact['adv_name'], details, settings)}")
        if package:
            details["mac"] = await start_update(session, board, details, bluetooth, say)

    mc = await connect(args)
    try:
        before = await read(mc, args.repeater, password, say, prepare)
        if not package:
            return
        mac = before[1].pop("mac")
        if not is_ours(before[1]["version"]):
            await nearby_dfu.hand_over(bluetooth, mac, say)
        await nearby_dfu.install(bluetooth, package, mac, say)
        say("Installed. Waiting for the repeater to restart.")
        details = {"name": before[0], **before[1]}
        after = await read_after(mc, details, password, say)
        compare(before, after, nearby_dfu.commit_of(pathlib.Path(args.firmware).name), say)
    finally:
        await mc.disconnect()


def is_ours(version):
    """Whether `ver` names this firmware, as Terp or by its old name MCRS."""
    return "Terp" in version or "MCRS" in version


def main(argv=None, ask_password=getpass.getpass, say=print, bluetooth=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    via = parser.add_mutually_exclusive_group(required=True)
    via.add_argument("--ble", nargs="?", const="", metavar="ADDRESS",
                     help="companion over Bluetooth; without an address, the first one found")
    via.add_argument("--serial", metavar="PORT", help="companion on a USB port")
    via.add_argument("--tcp", metavar="HOST:PORT", help="companion over the network")
    parser.add_argument("--out", default=".", type=pathlib.Path,
                        help="folder for the settings file (default: here)")
    parser.add_argument("--firmware", metavar="ZIP", type=pathlib.Path,
                        help="then update an nRF board over Bluetooth with this -dfu-ota.zip")
    parser.add_argument("repeater", help="name, or the start of the public key")
    args = parser.parse_args(argv)
    logging.basicConfig(level=logging.ERROR)
    try:
        asyncio.run(run(args, ask_password, say, bluetooth or nearby_dfu.Bluetooth()))
    except ImportError:
        print("Needs meshcore_py, and nrf-ota to update: "
              "pip install meshcore==2.3.25 nrf-ota==0.6.0", file=sys.stderr)
        return 1
    except Stop as stop:
        print(stop, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

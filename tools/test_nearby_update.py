"""Runs nearby_update.py against simulated_companion.py, over TCP on this
machine. Needs meshcore_py, as the tool does."""

import asyncio
import contextlib
import io
import pathlib
import re
import tempfile
import threading
import unittest
from unittest import mock

import nearby_update
from simulated_companion import Companion, Repeater

KEY_A = "a1" * 32
KEY_B = "b2" * 32


class Run:
    """The simulated companion on its own thread, and the tool against it."""

    def __init__(self, repeaters, **options):
        self.loop = asyncio.new_event_loop()
        self.companion = Companion(repeaters, **options)
        threading.Thread(target=self.loop.run_forever, daemon=True).start()
        self.port = asyncio.run_coroutine_threadsafe(self.companion.start(), self.loop).result()
        self.folder = tempfile.TemporaryDirectory()
        self.prompts = []

    def close(self):
        asyncio.run_coroutine_threadsafe(self.companion.stop(), self.loop).result()
        self.loop.call_soon_threadsafe(self.loop.stop)
        self.folder.cleanup()

    def tool(self, repeater, password="secret", options=(), bluetooth=None):
        out, err, said = io.StringIO(), io.StringIO(), []

        def ask(prompt):
            self.prompts.append(prompt)
            return password

        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(out):
            code = nearby_update.main(["--tcp", f"127.0.0.1:{self.port}", "--out",
                                       self.folder.name, *options, repeater], ask,
                                      said.append, bluetooth)
        self.output = "\n".join(said) + out.getvalue() + err.getvalue()
        return code

    def files(self):
        return list(pathlib.Path(self.folder.name).iterdir())


@mock.patch.object(nearby_update, "COMPANION_TIMEOUT_S", 1)
class NearbyUpdate(unittest.TestCase):
    def start(self, repeaters, **options):
        run = Run(repeaters, **options)
        self.addCleanup(run.close)
        return run

    def test_reads_and_saves_the_settings(self):
        repeater = Repeater("Tower", KEY_A, settings={"name": "Tower", "radio": "869.618,62.5,8,8",
                                                      "tx": "22", "guest.password": "hidden"})
        run = self.start([repeater, Repeater("Other", KEY_B)])
        self.assertEqual(run.tool("Tower"), 0, run.output)
        [saved] = run.files()
        text = saved.read_text()
        self.assertIn("# board: Heltec V3\n# version: v0.1.5 MCRS\n", text)
        self.assertIn(f"# public key: {KEY_A}\n# battery: 4012 mV\n", text)
        self.assertTrue(text.endswith("set name Tower\nset radio 869.618,62.5,8,8\nset tx 22\n"))
        self.assertNotIn("hidden", text)
        self.assertNotIn("secret", text + run.output)
        self.assertEqual(run.prompts, ["Admin password of Tower: "])
        self.assertFalse(repeater.admin, "logged out")
        self.assertIn("Battery: 4012 mV", run.output)

    def test_copies_the_filters_and_newer_settings(self):
        settings = {"name": "Tower", "dc.gate": "on", "radio.preamble": "short",
                    "firmware.ident": "mcrs", "lowvoltage.sleep": "3.3",
                    "filter malformed": "on", "filter age": "off",
                    "filter rate": "02 auto", "filter watch": "Public,#a,#b"}
        run = self.start([Repeater("Tower", KEY_A, settings=settings)])
        self.assertEqual(run.tool("Tower"), 0, run.output)
        lines = run.files()[0].read_text().splitlines()
        for line in ["set dc.gate on", "set radio.preamble short", "set firmware.ident mcrs",
                     "set lowvoltage.sleep 3.3", "filter malformed on", "filter age off",
                     "filter rate 02 auto", "filter watch add #a", "filter watch add #b"]:
            self.assertIn(line, lines)
        self.assertNotIn("filter watch add Public", lines)

    def test_every_setting_of_the_firmware_is_known(self):
        # Fails when cli.rs gains a `get` key that is neither copied nor left out on purpose.
        source = (pathlib.Path(__file__).parent.parent / "crates/terp-repeater/src/app/cli.rs").read_text()
        body = source.split("async fn handle_get_command")[1].split("async fn handle_set_command")[0]
        keys = set(re.findall(r'^        "([a-z.]+)"(?: if [^=]*)? =>', body, re.M))
        keys |= {"wifi." + k for k in re.findall(r'^                "([a-z]+)" => format!', body, re.M)}
        known = set(nearby_update.SETTINGS) | set(nearby_update.NOT_COPIED)
        self.assertEqual(keys - known, set(), "teach nearby_update.py these settings")

    def test_finds_a_repeater_by_the_start_of_its_key(self):
        run = self.start([Repeater("Tower", KEY_A), Repeater("Other", KEY_B)])
        self.assertEqual(run.tool("B2B2b2"), 0, run.output)
        self.assertIn("Found Other (b2b2b2b2b2b2)", run.output)

    def test_two_repeaters_with_the_same_name(self):
        run = self.start([Repeater("Tower", KEY_A), Repeater("Tower", KEY_B)])
        self.assertEqual(run.tool("Tower"), 1)
        self.assertIn("2 repeaters match 'Tower': a1a1a1a1a1a1, b2b2b2b2b2b2", run.output)
        self.assertEqual(run.prompts, [], "no password asked")
        self.assertEqual(run.tool("b2b2"), 0, run.output)

    def test_an_unknown_repeater(self):
        run = self.start([Repeater("Tower", KEY_A)])
        self.assertEqual(run.tool("Bridge"), 1)
        self.assertIn("No repeater 'Bridge'", run.output)

    def test_a_wrong_password(self):
        repeater = Repeater("Tower", KEY_A)
        run = self.start([repeater])
        self.assertEqual(run.tool("Tower", password="wrong"), 1)
        self.assertIn("No answer to the login: a wrong password gets none", run.output)
        self.assertEqual((run.files(), repeater.commands), ([], []))
        self.assertNotIn("wrong", run.output.replace("a wrong password", ""))

    def test_an_empty_password_gives_no_admin_rights(self):
        run = self.start([Repeater("Tower", KEY_A)])
        self.assertEqual(run.tool("Tower", password=""), 1)
        self.assertIn("without admin rights", run.output)
        self.assertEqual(run.files(), [])

    def test_a_repeater_that_does_not_answer(self):
        run = self.start([Repeater("Tower", KEY_A, answers=False)])
        self.assertEqual(run.tool("Tower"), 1)
        self.assertIn("No answer to the login", run.output)
        self.assertEqual(run.files(), [])

    def test_a_lost_connection(self):
        repeater = Repeater("Tower", KEY_A)
        run = self.start([repeater], drop_when=lambda data: b"get radio" in data)
        self.assertEqual(run.tool("Tower"), 1)
        self.assertIn("Lost the connection to the companion", run.output)
        self.assertEqual(run.files(), [], "nothing saved halfway")

    def test_commands_are_newer_than_a_login_from_a_clock_ahead(self):
        # The repeater ignores a command that isn't newer than the login.
        run = self.start([Repeater("Tower", KEY_A)], clock_ahead=3600)
        self.assertEqual(run.tool("Tower"), 0, run.output)

    def test_another_public_key(self):
        repeater = Repeater("Tower", KEY_A)
        repeater.cli = lambda command: "> " + KEY_B if command == "get public.key" else "x"
        run = self.start([repeater])
        self.assertEqual(run.tool("Tower"), 1)
        self.assertIn("another public key", run.output)

    def test_no_companion(self):
        run = self.start([])
        asyncio.run_coroutine_threadsafe(run.companion.stop(), run.loop).result()
        self.assertEqual(run.tool("Tower"), 1)
        self.assertIn("Can't reach the companion", run.output)


if __name__ == "__main__":
    unittest.main()

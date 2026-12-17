"""Runs nearby_update.py --firmware against simulated_companion.py and
simulated_bluetooth.py: a repeater over the mesh, and its bootloader over
Bluetooth. Needs meshcore_py and nrf-ota, as the tool does."""

import binascii
import json
import pathlib
import struct
import tempfile
import unittest
import zipfile
from unittest import mock

import nearby_dfu
import nearby_update
from nearby_dfu import DFU_SERVICE, Advert
from nrf_ota.dfu import LegacyDFU
from simulated_bluetooth import Board, Bluetooth
from simulated_companion import Repeater
from test_nearby_update import KEY_A, KEY_B, Run

MAC = "D4:3A:2C:11:22:33"
OTHER_MAC = "C1:00:00:00:00:01"
FIRMWARE = bytes(range(256)) * 9
NEW = "MCRS 0.3.3+1234abcd"
SETTINGS = {"name": "Tower", "tx": "22", "radio": "869.618,62.5,8,8"}


def package(folder, name="mcrs-xiao-nrf52840-v0.3.3-1-g1234abcd-dfu-ota.zip",
            firmware=FIRMWARE, crc=None):
    """A DFU package as `adafruit-nrfutil dfu genpkg` makes it."""
    crc = binascii.crc_hqx(firmware, 0xFFFF) if crc is None else crc
    manifest = {"manifest": {"application": {
        "bin_file": "app.bin", "dat_file": "app.dat",
        "init_packet_data": {"application_version": 0xFFFFFFFF, "device_revision": 0xFFFF,
                             "device_type": 0x52, "firmware_crc16": crc,
                             "softdevice_req": [0xFFFE]}}, "dfu_version": 0.5}}
    path = pathlib.Path(folder) / name
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps(manifest))
        archive.writestr("app.bin", firmware)
        archive.writestr("app.dat", struct.pack("<HHIHHH", 0x52, 0xFFFF, 0xFFFFFFFF, 1,
                                                0xFFFE, crc))
    return path


def tower(**options):
    options = {"board": "XIAO nRF52840", "version": "MCRS 0.3.2+6829e35a",
               "settings": dict(SETTINGS), **options}
    return Repeater("Tower", KEY_A, **options)


@mock.patch.multiple(nearby_update, COMPANION_TIMEOUT_S=1, RESTART_S=0, LOGIN_PAUSE_S=0)
@mock.patch.object(LegacyDFU, "_response_timeout", 1)
class NearbyDfu(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name

    def update(self, repeaters, bluetooth, file=None):
        run = Run(repeaters)
        self.addCleanup(run.close)
        code = run.tool("Tower", options=["--firmware", str(file or package(self.folder))],
                        bluetooth=bluetooth)
        return code, run

    def board(self, repeater, **options):
        options.setdefault("comes_back", {"version": NEW})
        return Board(repeater, MAC, **options)

    def test_updates_an_mcrs_repeater(self):
        repeater = tower()
        board = self.board(repeater)
        code, run = self.update([repeater], Bluetooth([board]))
        self.assertEqual(code, 0, run.output)
        self.assertEqual(board.installed, FIRMWARE)
        self.assertIn("ota start", repeater.commands)
        self.assertLess(run.output.index("Saved 3 settings"), run.output.index("Sent 'ota start'"))
        self.assertIn(f"Version: MCRS 0.3.2+6829e35a -> {NEW}", run.output)
        self.assertIn("Same public key and settings as before.", run.output)
        self.assertEqual(run.prompts, ["Admin password of Tower: "], "asked once")
        self.assertIn("Warning: the bootloader is not known to be OTAFIX", run.output)

    def test_updates_an_official_repeater_through_its_hand_over(self):
        repeater = tower(version="v1.19.0 (Build: 1 Dec 2026)", board="Seeed Xiao-nrf52",
                         settings={**SETTINGS, "bootloader.ver": "0.9.2-OTAFIX2.3-BP1.4"})
        board = self.board(repeater, official=True)
        code, run = self.update([repeater], Bluetooth([board]))
        self.assertEqual(code, 0, run.output)
        self.assertIn("start ota", repeater.commands)
        self.assertNotIn("ota start", repeater.commands)
        self.assertEqual(board.installed, FIRMWARE)
        self.assertNotIn("Warning", run.output)

    def test_a_damaged_file_stops_before_anything(self):
        repeater = tower()
        board = self.board(repeater)
        damaged = package(self.folder, crc=0x1234)
        code, run = self.update([repeater], Bluetooth([board]), damaged)
        self.assertEqual(code, 1)
        self.assertIn("is damaged", run.output)
        self.assertEqual((repeater.commands, board.mode), ([], "app"))

    def test_a_file_that_is_no_zip(self):
        file = pathlib.Path(self.folder) / "mcrs-xiao-nrf52840-dfu-ota.zip"
        file.write_bytes(b"PK\x03\x04 cut off")
        code, run = self.update([tower()], Bluetooth([]), file)
        self.assertEqual(code, 1)
        self.assertIn("damaged or not a DFU package", run.output)

    def test_a_file_for_another_board(self):
        repeater = tower()
        file = package(self.folder, name="mcrs-rak4631-v0.3.3-dfu-ota.zip")
        code, run = self.update([repeater], Bluetooth([self.board(repeater)]), file)
        self.assertEqual(code, 1)
        self.assertIn("The file is for rak4631, and this repeater is a XIAO nRF52840", run.output)
        self.assertNotIn("ota start", repeater.commands)
        self.assertEqual(len(run.files()), 1, "settings saved all the same")

    def test_a_file_for_a_heltec_board(self):
        file = package(self.folder, name="mcrs-heltec-v3-v0.3.3-upgrade.bin")
        code, run = self.update([tower()], Bluetooth([]), file)
        self.assertEqual(code, 1)
        self.assertIn("updates over Wi-Fi", run.output)

    def test_an_almost_empty_battery(self):
        repeater = tower(battery_mv=3400)
        code, run = self.update([repeater], Bluetooth([self.board(repeater)]))
        self.assertEqual(code, 1)
        self.assertIn("The battery is almost empty (3400 mV)", run.output)
        self.assertNotIn("ota start", repeater.commands)

    def test_no_bluetooth_stops_before_ota_start(self):
        repeater = tower()
        code, run = self.update([repeater], Bluetooth([self.board(repeater)], available=False))
        self.assertEqual(code, 1)
        self.assertIn("Bluetooth isn't available", run.output)
        self.assertNotIn("ota start", repeater.commands)

    def test_another_board_already_waiting_stops_before_ota_start(self):
        repeater = tower()
        other = Board(Repeater("Other", KEY_B), OTHER_MAC)
        other.enter_bootloader(OTHER_MAC)
        code, run = self.update([repeater], Bluetooth([self.board(repeater), other]))
        self.assertEqual(code, 1)
        self.assertIn("already waits for an update", run.output)
        self.assertNotIn("ota start", repeater.commands)

    def test_two_boards_waiting_without_addresses(self):
        repeater = tower()
        board = self.board(repeater)
        later = [Advert(OTHER_MAC, "AdaDFU", [DFU_SERVICE])]
        code, run = self.update([repeater], Bluetooth([board], hide_addresses=True, later=later))
        self.assertEqual(code, 1)
        self.assertIn("2 boards wait for an update over Bluetooth", run.output)
        self.assertIsNone(board.installed, "sent to neither")

    def test_two_boards_waiting_with_the_address_from_the_official_firmware(self):
        repeater = tower(version="v1.19.0", board="Seeed Xiao-nrf52")
        board = self.board(repeater, official=True)
        later = [Advert(OTHER_MAC, "AdaDFU", [DFU_SERVICE])]
        code, run = self.update([repeater], Bluetooth([board], later=later))
        self.assertEqual(code, 0, run.output)
        self.assertEqual(board.installed, FIRMWARE)

    def test_a_lost_connection_is_tried_again(self):
        repeater = tower()
        board = self.board(repeater, drops=[1000])
        code, run = self.update([repeater], Bluetooth([board]))
        self.assertEqual(code, 0, run.output)
        self.assertIn("The transfer failed", run.output)
        self.assertIn("(2 of 3)", run.output)
        self.assertEqual(board.installed, FIRMWARE)

    def test_a_connection_lost_every_time(self):
        repeater = tower()
        board = self.board(repeater, drops=[1000, 500, 2000])
        code, run = self.update([repeater], Bluetooth([board]))
        self.assertEqual(code, 1)
        self.assertIn("The transfer failed 3 times. The repeater may wait for its firmware", run.output)
        self.assertEqual((board.installed, board.mode), (None, "bootloader"))

    def test_a_repeater_that_comes_back_with_another_public_key(self):
        repeater = tower()
        board = self.board(repeater, comes_back={"version": NEW, "key": KEY_B})
        code, run = self.update([repeater], Bluetooth([board]))
        self.assertEqual(code, 1)
        self.assertIn("came back with another public key: it lost its identity", run.output)

    def test_a_repeater_that_comes_back_with_other_settings(self):
        repeater = tower()
        board = self.board(repeater, comes_back={"version": NEW,
                                                 "settings": {**SETTINGS, "tx": "14"}})
        code, run = self.update([repeater], Bluetooth([board]))
        self.assertEqual(code, 1)
        self.assertIn("tx: 22 -> 14", run.output)
        self.assertIn("1 settings differ after the update", run.output)

    def test_a_repeater_that_still_runs_the_old_version(self):
        repeater = tower()
        code, run = self.update([repeater], Bluetooth([self.board(repeater, comes_back={})]))
        self.assertEqual(code, 1)
        self.assertIn("not the new firmware", run.output)


class Picking(unittest.TestCase):
    def test_the_bootloader_is_at_the_address_or_one_further(self):
        adverts = [Advert("D4:3A:2C:11:22:34", "AdaDFU", []), Advert(OTHER_MAC, "AdaDFU", [])]
        self.assertEqual(nearby_dfu.pick(adverts, nearby_dfu.is_bootloader, MAC),
                         "D4:3A:2C:11:22:34")
        self.assertEqual(nearby_dfu.near("AA:BB:CC:DD:EE:FF"),
                         {"AA:BB:CC:DD:EE:FF", "AA:BB:CC:DD:EE:00"})

    def test_the_hand_over_is_no_bootloader(self):
        adverts = [Advert(MAC, "RAK4631_OTA", [DFU_SERVICE])]
        self.assertIsNone(nearby_dfu.pick(adverts, nearby_dfu.is_bootloader, None))

    def test_board_answers_of_both_firmwares(self):
        self.assertTrue(nearby_dfu.fits("rak4631", "RAK 4631"))
        self.assertTrue(nearby_dfu.fits("solar-p1", "SenseCAP Solar Node P1"))
        self.assertFalse(nearby_dfu.fits("rak4631", "Heltec T096"))
        self.assertEqual(nearby_dfu.mac_of("OK - mac: d4:3a:2c:11:22:33"), MAC)


if __name__ == "__main__":
    unittest.main()

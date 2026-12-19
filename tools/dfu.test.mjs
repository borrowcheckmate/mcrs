// Installing on an nRF52840 board, against a simulated bootloader.

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { frame } from './dfu.mjs';
import { crc16 } from './firmware-settings.mjs';
import { enterUpdateMode, installNrf, NRF_BOARDS, NRF_IMAGE_MAX } from './install.mjs';
import { simulatedBootloader } from './simulated-bootloader.mjs';

const read = (path) => readFileSync(new URL(path, import.meta.url)).toString();
const temp = mkdtempSync(join(tmpdir(), 'dfu-'));
after(() => rmSync(temp, { recursive: true }));

// Bytes that SLIP has to escape are among them.
const bin = Uint8Array.from({ length: 3000 }, (_, i) => [0xc0, 0xdb, 0xdc, 0xdd, i & 0xff, i >> 8][i % 6]);
const dat = new Uint8Array(14);
new DataView(dat.buffer).setUint16(0, 0x52, true);
new DataView(dat.buffer).setUint16(8, 1, true);
new DataView(dat.buffer).setUint16(10, 0xfffe, true);
new DataView(dat.buffer).setUint16(12, crc16(bin), true);

/** A package as `adafruit-nrfutil dfu genpkg` makes it: stored entries. */
function zip(firmware = bin, packet = dat) {
  writeFileSync(join(temp, 'app.bin'), firmware);
  writeFileSync(join(temp, 'app.dat'), packet);
  const manifest = {
    manifest: {
      application: { bin_file: 'app.bin', dat_file: 'app.dat', init_packet_data: { firmware_crc16: crc16(firmware) } },
      dfu_version: 0.5,
    },
  };
  writeFileSync(join(temp, 'manifest.json'), JSON.stringify(manifest));
  const script = `
import sys, zipfile
with zipfile.ZipFile('dfu.zip', 'w') as package:
    for name in ('app.dat', 'app.bin', 'manifest.json'):
        package.writestr(zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0)), open(name, 'rb').read())
`;
  execFileSync('python3', ['-I', '-c', script], { cwd: temp });
  return new Uint8Array(readFileSync(join(temp, 'dfu.zip')));
}

const image = { esp: false, suffix: '-dfu-ota', ext: 'zip', board: 'rak4631', bytes: zip() };
const fast = { sleep: async () => {}, ackMs: 30 };

async function run(options, over) {
  const board = simulatedBootloader(options);
  const progress = [];
  const result = await installNrf({
    serial: { requestPort: async () => board.port },
    image: { ...image, ...over },
    onProgress: (...args) => progress.push(args),
    ...fast,
  }).then(
    () => 'installed',
    (error) => error,
  );
  return { board, result, progress };
}

const types = (board) => board.packets.map(({ payload }) => payload[0]);

test('the packets, in order, with their numbers', async () => {
  const { board, result, progress } = await run();
  assert.equal(result, 'installed');
  assert.deepEqual(board.opened, [115200]);
  assert.deepEqual(types(board), [3, 1, 4, 4, 4, 4, 4, 4, 5]);
  assert.deepEqual(board.packets.map((p) => p.sequence), [1, 2, 3, 4, 5, 6, 7, 0, 1]);
  assert.deepEqual(Uint8Array.from(board.received), bin);
  assert.deepEqual(progress.map(([step]) => step), ['connect', 'erase', ...Array(7).fill('write'), 'restart']);
  // The init packet of the package, and two bytes of padding.
  assert.deepEqual(board.packets[1].payload.slice(4), Uint8Array.from([...dat, 0, 0]));
  assert.ok(board.restarted);
  assert.deepEqual(progress[0], ['connect']);
  assert.deepEqual(progress.at(-1), ['restart']);
  assert.equal(board.port.readable, null);
});

test('a packet as the wire has it', () => {
  // Number 1, acknowledgement 2, a payload of 4 bytes and a CRC.
  assert.deepEqual([...frame(1, new Uint8Array([5, 0, 0, 0])).slice(0, 9)], [0xc0, 0xd1, 0x4e, 0, 0xe1, 5, 0, 0, 0]);
});

test('a lost answer or packet is made up for by sending again', async () => {
  for (const options of [{ mute: [0] }, { mute: [3, 4] }, { deaf: [5] }, { mute: [8] }]) {
    const { board, result } = await run(options);
    // The last packet of all can't be answered again: the board has gone.
    assert.equal(result, 'installed', JSON.stringify(options));
    assert.deepEqual(Uint8Array.from(board.received), bin);
    assert.equal(board.packets.length, 9);
  }
});

const fails = async (options, kind, words) => {
  const { board, result } = await run(options);
  assert.equal(result.kind, kind, result.stack);
  assert.match(result.message, words);
  assert.equal(board.port.readable, null);
  return board;
};

test('a board that is not in update mode', async () => {
  const board = await fails({ silent: true }, 'nrf-no-answer', /press its reset button twice/);
  assert.deepEqual(board.packets, []);
});

test('a bootloader that still waits for more of an earlier try', async () => {
  const board = await fails({ expected: 5 }, 'nrf-no-answer', /nothing was changed/);
  assert.deepEqual(board.packets, []);
});

test('the cable comes out halfway', async () => {
  await fails({ unplugAfter: 4 }, 'nrf-lost', /settings are still there/);
  await fails({ deaf: [4, 5, 6] }, 'nrf-lost', /press reset twice/);
});

test('a board that does not accept what it got', { timeout: 20_000 }, async () => {
  await fails({ spoil: 100 }, 'nrf-refused', /did not restart/);
});

test('the port is in use', async () => {
  const board = simulatedBootloader();
  board.port.open = async () => {
    throw new DOMException('taken', 'NetworkError');
  };
  const serial = { requestPort: async () => board.port };
  await assert.rejects(installNrf({ serial, image, ...fast }), { kind: 'busy' });
});

test('no port chosen, a .uf2 and a file that is too large', async () => {
  const serial = {
    requestPort: async () => {
      throw new DOMException('none', 'NotFoundError');
    },
  };
  await assert.rejects(installNrf({ serial, image, ...fast }), { kind: 'no-port' });
  await assert.rejects(installNrf({ serial, image: { ...image, ext: 'uf2' }, ...fast }), { kind: 'refused' });
  await assert.rejects(installNrf({ serial, image: { ...image, board: null }, ...fast }), { kind: 'refused' });

  const large = new Uint8Array(NRF_IMAGE_MAX + 4);
  const packet = dat.slice();
  new DataView(packet.buffer).setUint16(12, crc16(large), true);
  const { board, result } = await run({}, { bytes: zip(large, packet) });
  assert.equal(result.kind, 'refused');
  assert.deepEqual(board.opened, []);
});

test('a port of another board is refused, one that can not tell is not', async () => {
  const cases = [
    ['rak4631', [0x239a, 0x8029], true],
    ['rak4631', [0x2886, 0x0044], false],
    ['rak4631', [0x239a, 0x0071], false],
    // The official firmware of the T096 says it is a RAK4631.
    ['heltec-t096', [0x239a, 0x8029], true],
    ['heltec-t096', [0x239a, 0x0071], true],
    ['xiao-nrf52840', [0x239a, 0x002a], false],
    ['solar-p1', [0x2886, 0x0044], true],
    ['solar-p1', [0x2886, 0x8044], true],
    ['xiao-nrf52840', [0x2886, 0x0059], true],
    // Something unknown: the owner said which board it is.
    ['solar-p1', [0x1234, 0x5678], true],
  ];
  for (const [name, id, fits] of cases) {
    const board = simulatedBootloader({ id });
    const serial = { requestPort: async () => board.port };
    const done = enterUpdateMode({ serial, image: { ...image, board: name }, sleep: fast.sleep });
    if (fits) await done;
    else await assert.rejects(done, { kind: 'wrong-board' }, `${name} ${id}`);
    assert.deepEqual(board.opened, fits ? [1200] : []);
  }
});

test('every board of this project is known by its own USB ID', async () => {
  for (const name of Object.keys(NRF_BOARDS)) {
    const [, vendor, product] = /Config::new\((0x\w+), (0x\w+)\)/.exec(read(`../boards/${name}.rs`));
    const board = simulatedBootloader({ id: [Number(vendor), Number(product)] });
    const serial = { requestPort: async () => board.port };
    await enterUpdateMode({ serial, image: { ...image, board: name }, sleep: fast.sleep });
  }
});

test('the touch opens at 1200 baud and drops DTR', async () => {
  const board = simulatedBootloader();
  await enterUpdateMode({ serial: { requestPort: async () => board.port }, image, sleep: fast.sleep });
  assert.deepEqual(board.opened, [1200]);
  assert.deepEqual(board.signals, [{ dataTerminalReady: true }, { dataTerminalReady: false }]);
  assert.equal(board.port.readable, null);
  assert.deepEqual(board.packets, []);
});

test('an image ends before the settings', () => {
  const layout = read('../crates/terp-nrf52840/memory.x');
  const settings = Number(/LITTLEFS\s+:\s+ORIGIN = (0x\w+)/.exec(layout)[1]);
  const origins = [...read('../Makefile').matchAll(/UF2_BASE := (0x\w+)/g)].map((match) => Number(match[1]));
  assert.equal(NRF_IMAGE_MAX, settings - Math.min(...origins));
});

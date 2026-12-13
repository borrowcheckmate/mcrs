// The steps of install.mjs with the real library, against a simulated chip.

import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { install } from './install.mjs';
import { simulatedPort } from './simulated-chip.mjs';

// Through a data URL, as the file is not a module to every Node without a package.json.
const bundle = readFileSync(new URL('./vendor/esptool-js/bundle.js', import.meta.url));
const library = await import(`data:text/javascript;base64,${bundle.toString('base64')}`);
// The library logs what happens on the port.
console.log = () => {};

const md5 = (bytes) => createHash('md5').update(bytes).digest('hex');
// Hardly compressible, so that it takes more than one block of 16 KiB.
let seed = 1;
const bytes = Uint8Array.from({ length: 70_000 }, () => {
  seed ^= seed << 13;
  seed ^= seed >>> 17;
  seed ^= seed << 5;
  return seed >>> 24;
});
const image = { esp: true, suffix: '-merged', board: 'heltec-v3', bytes };
const ERASE = [0xd0, 0xd1];

async function run(options) {
  const chip = simulatedPort({ md5, ...options });
  const serial = { requestPort: async () => chip.port };
  const result = await install({ serial, load: async () => library, image }).catch((error) => error);
  assert.ok(!chip.commands.some((op) => ERASE.includes(op)), 'an erase command was sent');
  return { chip, result };
}

test('the image is written at 0, the rest of the flash stays', async () => {
  const { chip, result } = await run();
  assert.deepEqual(result, { restarted: true });
  assert.deepEqual(chip.written, [{ offset: 0, size: bytes.length }]);
  assert.deepEqual(chip.flash.subarray(0, bytes.length), bytes);
  const erased = Math.ceil(bytes.length / 4096) * 4096;
  assert.ok(chip.flash.subarray(erased).every((byte) => byte === 0xaa));
  // The reset line is pulled and released.
  assert.deepEqual(chip.signals.filter((s) => 'requestToSend' in s).slice(-2), [
    { requestToSend: true },
    { requestToSend: false },
  ]);
  // The port is free again.
  assert.equal(chip.port.readable, null);
});

test('a chip that stores it wrong', async () => {
  const { result } = await run({ corrupt: true });
  assert.equal(result.kind, 'verify');
});

test('another chip, and another flash size', async () => {
  const c3 = await run({ chipId: 5 });
  assert.equal(c3.result.kind, 'wrong-chip');
  assert.match(c3.result.message, /ESP32-C3/);
  const large = await run({ sizeId: 0x18 });
  assert.equal(large.result.kind, 'flash-size');
  for (const { chip } of [c3, large]) assert.deepEqual(chip.written, []);
});

test('a board that does not answer', { timeout: 60_000 }, async () => {
  const { result } = await run({ silent: true });
  assert.equal(result.kind, 'no-answer');
});

test('a port that goes away while writing', { timeout: 120_000 }, async () => {
  const { chip, result } = await run({ unplugAfter: 1 });
  assert.equal(result.kind, 'lost', result.stack);
  assert.deepEqual(chip.written, []);
});

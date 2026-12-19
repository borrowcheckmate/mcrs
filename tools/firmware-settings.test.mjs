// node --test tools/firmware-settings.test.mjs
//
// Every format is checked by comparing: filling an empty image has to give the
// same bytes as building the image with the settings already in it. The images
// are built here or by `cargo xtask`, as the release builds them, not by the
// module. Needs cargo and unzip.

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, describe, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { crc32 } from 'node:zlib';

import * as tool from './firmware-settings.mjs';

const { fillSettings, readSettings } = tool;
const temp = mkdtempSync(join(tmpdir(), 'firmware-settings-'));
after(() => rmSync(temp, { recursive: true }));
const file = (name) => join(temp, name);

const marker = Buffer.from('MCRS\xf1SETTINGS\x8b\x2e\xd4', 'latin1');

function block(text = '', version = 1) {
  const result = Buffer.alloc(4124);
  marker.copy(result);
  result.writeUInt32LE(version, 16);
  const bytes = Buffer.from(text);
  result.writeUInt32LE(bytes.length, 20);
  result.writeUInt32LE(crc32(bytes), 24);
  bytes.copy(result, 28);
  return result;
}

/** Firmware with `filled` at `at`, between bytes that have to stay. */
function firmware(filled, at = 100) {
  const bytes = Buffer.alloc(at + filled.length + 301, 0).map((_, index) => index % 251);
  filled.copy(bytes, at);
  return Buffer.from(bytes);
}

/** An ESP32-S3 image with two segments, as the format description has it. */
function espImage(second, chip = 9) {
  const header = Buffer.alloc(24);
  header.set([0xe9, 2, 2, 0x3f]);
  header.writeUInt16LE(chip, 12);
  header[23] = 1;
  const segments = [Buffer.from('first segment'), second];
  let checksum = 0xef;
  const parts = [header];
  for (const data of segments) {
    const length = Buffer.alloc(8);
    length.writeUInt32LE(data.length, 4);
    parts.push(length, data);
    for (const byte of data) checksum ^= byte;
  }
  const size = Buffer.concat(parts).length;
  const padding = Buffer.alloc(16 - (size % 16));
  padding[padding.length - 1] = checksum;
  const image = Buffer.concat([...parts, padding]);
  return Buffer.concat([image, createHash('sha256').update(image).digest()]);
}

/** Bootloader, partition table with MD5 entry and app, as `espflash --merge`. */
function merged(filled) {
  const entry = (type, subtype, offset, size, name) => {
    const bytes = Buffer.alloc(32);
    bytes.set([0xaa, 0x50, type, subtype]);
    bytes.writeUInt32LE(offset, 4);
    bytes.writeUInt32LE(size, 8);
    bytes.write(name, 12);
    return bytes;
  };
  const table = Buffer.concat([
    entry(1, 2, 0x9000, 0x6000, 'nvs'),
    entry(0, 0, 0x20000, 0x200000, 'factory'),
    entry(0, 0x10, 0x220000, 0x200000, 'ota_0'),
  ]);
  const md5 = Buffer.alloc(16, 0xff);
  md5.set([0xeb, 0xeb]);
  const app = espImage(firmware(filled));
  const image = Buffer.alloc(0x20000 + app.length, 0xff);
  espImage(Buffer.from('bootloader')).copy(image);
  Buffer.concat([table, md5, createHash('md5').update(table).digest()]).copy(image, 0x8000);
  app.copy(image, 0x20000);
  return image;
}

const root = fileURLToPath(new URL('..', import.meta.url));
const xtask = (...args) => execFileSync('cargo', ['xtask', ...args], { cwd: root });

/** Wrapped as the release wraps it. */
function uf2(filled, at) {
  writeFileSync(file('app.bin'), firmware(filled, at));
  xtask('uf2', '0x26000', file('app.bin'), file('app.uf2'));
  return readFileSync(file('app.uf2'));
}

/** The DFU package of the release. */
function zip(filled) {
  writeFileSync(file('app.bin'), firmware(filled));
  xtask('dfu-package', file('app.bin'), file('dfu.zip'));
  return readFileSync(file('dfu.zip'));
}

/** A zip of stored entries, with `method` written in its headers. */
function storedZip(entries, method = 0) {
  const locals = [];
  const central = [];
  let offset = 0;
  for (const [name, text] of entries) {
    const data = Buffer.from(text);
    const fields = Buffer.alloc(26);
    fields.writeUInt16LE(20, 0);
    fields.writeUInt16LE(method, 4);
    fields.writeUInt32LE(crc32(data), 10);
    fields.writeUInt32LE(data.length, 14);
    fields.writeUInt32LE(data.length, 18);
    fields.writeUInt16LE(name.length, 22);
    const local = Buffer.concat([Buffer.from('PK\x03\x04', 'latin1'), fields, Buffer.from(name), data]);
    const tail = Buffer.alloc(16);
    tail.writeUInt32LE(offset, 12);
    central.push(Buffer.concat([Buffer.from('PK\x01\x02\x14\x00', 'latin1'), fields, tail.subarray(4), Buffer.from(name)]));
    locals.push(local);
    offset += local.length;
  }
  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.write('PK\x05\x06', 'latin1');
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, directory, end]);
}

const formats = {
  'ESP32-S3 app image': (filled) => espImage(firmware(filled)),
  'ESP32-S3 merged image': merged,
  UF2: (filled) => uf2(filled),
  'UF2 with the marker across two blocks': (filled) => uf2(filled, 250),
  'DFU zip': (filled) => zip(filled),
};

const same = (actual, expected) => assert.ok(expected.equals(actual), 'the bytes differ');
const long = `node.name=Toren\nwifi.pass=${'geheim'.repeat(100)}\n`;
const full = `#${'é'.repeat(2047)}\n`;

for (const [name, make] of Object.entries(formats)) {
  describe(name, () => {
    test('filled, read back, filled again and emptied', async () => {
      const empty = make(block());
      const before = Buffer.from(empty);
      assert.equal(await readSettings(empty), '');
      const filled = await fillSettings(empty, long);
      same(filled, make(block(long)));
      same(empty, before);
      assert.equal(await readSettings(filled), long);
      // Nothing of the longer text may be left.
      same(await fillSettings(filled, 'node.name=Kort\n'), make(block('node.name=Kort\n')));
      same(await fillSettings(filled, ''), before);
    });

    test('takes as much text as the block holds, and no more', async () => {
      assert.equal(Buffer.byteLength(full), tool.TEXT_CAPACITY);
      const filled = await fillSettings(make(block()), full);
      same(filled, make(block(full)));
      assert.equal(await readSettings(filled), full);
      await assert.rejects(fillSettings(filled, `${full}x`), /4097 bytes; at most 4096/);
    });
  });
}

test('a filled zip is what the release makes of that firmware', async () => {
  const filled = await fillSettings(zip(block()), long);
  writeFileSync(file('filled.zip'), filled);
  execFileSync('unzip', ['-tq', file('filled.zip')]);
  const { bin, dat } = tool.readPackage(filled);
  writeFileSync(file('app.bin'), bin);
  xtask('dfu-package', file('app.bin'), file('again.zip'));
  same(Buffer.from(dat), Buffer.from(tool.readPackage(readFileSync(file('again.zip'))).dat));
});

test('refuses a private key', async () => {
  const image = espImage(firmware(block()));
  for (const line of ['identity.seed=00', ' identity.expanded = 00', '#identity.seed=00']) {
    await assert.rejects(fillSettings(image, `node.name=a\r\n${line}\r\n`), /private key/);
  }
  await fillSettings(image, 'owner.info=no identity.seed=here\n');
});

test('refuses a file of another kind', async () => {
  for (const bytes of [Buffer.alloc(0), firmware(block()), Buffer.from('\x7fELF....')]) {
    await assert.rejects(fillSettings(bytes, ''), /Unknown file/);
  }
  await assert.rejects(fillSettings(espImage(firmware(block()), 0), ''), /not an ESP32-S3/);
});

test('needs exactly one settings block of a known version', async () => {
  const refused = (filled, reason) =>
    assert.rejects(fillSettings(espImage(firmware(filled)), ''), reason);
  await refused(Buffer.alloc(4124), /no settings block/);
  await refused(Buffer.concat([block(), block()]), /more than one/);
  await refused(block('', 2), /format 2; only 1 is known/);
  await assert.rejects(fillSettings(espImage(block().subarray(0, 4000)), ''), /cut off/);
  const outside = merged(Buffer.alloc(4124));
  block().copy(outside, 0x10000);
  await assert.rejects(fillSettings(outside, ''), /not inside the app/);
  const tooLong = block();
  tooLong.writeUInt32LE(5000, 20);
  await refused(tooLong, /damaged/);
  // UF2 has no checksum of its own, so this is all that shows the damage.
  const wrongText = block('node.name=a');
  wrongText[28] ^= 1;
  await assert.rejects(fillSettings(uf2(wrongText), ''), /does not match its checksum/);
});

test('refuses a damaged image', async () => {
  const flipped = (image, at) => {
    const result = Buffer.from(image);
    result[at] ^= 1;
    return result;
  };
  const app = espImage(firmware(block()));
  const full = merged(block());
  const zipped = zip(block());
  const wrapped = uf2(block());
  const damaged = [
    flipped(app, 40), // segment data
    flipped(app, app.length - 33), // checksum byte
    flipped(app, app.length - 1), // SHA-256
    app.subarray(0, app.length - 1),
    flipped(full, 40), // bootloader
    flipped(full, 0x20000 + 40), // app
    flipped(full, 0x8000), // partition table
    full.subarray(0, full.length - 1),
    flipped(wrapped, 0),
    flipped(wrapped, 512 + 12), // address of the second block
    wrapped.subarray(0, wrapped.length - 512),
    wrapped.subarray(0, wrapped.length - 1),
    flipped(zipped, zipped.indexOf(marker) - 1),
    zipped.subarray(0, zipped.length - 1),
  ];
  for (const [index, image] of damaged.entries()) {
    await assert.rejects(fillSettings(image, 'node.name=a'), /damaged|Unknown file/, `${index}`);
  }
});

test('refuses another kind of zip', async () => {
  const { bin, dat } = tool.readPackage(zip(block()));
  const entries = [['app.dat', dat], ['app.bin', bin], ['manifest.json', '{}']];
  await assert.rejects(fillSettings(storedZip(entries, 8), ''), /as this project makes them/);
  await assert.rejects(fillSettings(storedZip([['a.txt', 'a']]), ''), /not a DFU package/);
});

test('has the layout of settings_block.rs', () => {
  const source = readFileSync(
    new URL('../crates/terp-repeater/src/app/settings_block.rs', import.meta.url),
    'utf8',
  );
  const constant = (name) => Number(source.match(new RegExp(`const ${name}: \\w+ = (\\d+);`))?.[1]);
  assert.equal(tool.TEXT_CAPACITY, constant('TEXT_CAPACITY'));
  assert.equal(tool.HEADER_LEN, constant('HEADER_LEN'));
  assert.equal(tool.MARKER.length, constant('MARKER_LEN'));
  assert.equal(tool.VERSION, constant('VERSION'));
  const literal = source.match(/= \*b"(.*)";/)[1];
  const bytes = literal.replace(/\\x(..)/g, (_, hex) => String.fromCharCode(parseInt(hex, 16)));
  same(Buffer.from(tool.MARKER), Buffer.from(bytes, 'latin1'));
  for (const offset of ['| 16 | 4 | Format version', '| 20 | 4 | Length', '| 24 | 4 | CRC-32']) {
    assert.ok(source.includes(offset), offset);
  }
});

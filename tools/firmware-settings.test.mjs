// node --test tools/firmware-settings.test.mjs
//
// Every format is checked by comparing: filling an empty image has to give the
// same bytes as building the image with the settings already in it. The images
// are built here or by Python, not by the module. Needs python3, no packages.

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

/** Wrapped by the script that makes the released files. */
function uf2(filled, at) {
  writeFileSync(file('app.bin'), firmware(filled, at));
  const script = fileURLToPath(new URL('nrf-uf2.py', import.meta.url));
  execFileSync('python3', [script, '--base', '0x26000', file('app.bin'), file('app.uf2')]);
  return readFileSync(file('app.uf2'));
}

// The package of `adafruit-nrfutil dfu genpkg`: the same entries, stored by
// Python's zipfile, with Python's own CRC-16.
const makeZip = `
import binascii, json, struct, sys, zipfile
data = open(sys.argv[1], 'rb').read()
crc = binascii.crc_hqx(data, 0xffff)
data_packet = struct.pack('<HHIHHH', 82, 65535, 0xffffffff, 1, 65534, crc)
manifest = {'manifest': {'application': {'bin_file': 'app.bin', 'dat_file': 'app.dat',
    'init_packet_data': {'application_version': 4294967295, 'device_revision': 65535,
    'device_type': 82, 'firmware_crc16': crc, 'softdevice_req': [65534]}}, 'dfu_version': 0.5}}
with zipfile.ZipFile(sys.argv[2], 'w', int(sys.argv[3])) as package:
    for name, content in (('app.dat', data_packet), ('app.bin', data),
                          ('manifest.json', json.dumps(manifest, indent=4))):
        info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
        info.compress_type = package.compression
        package.writestr(info, content)
`;

// Reads it back with Python, which checks the zip's own CRCs.
const checkZip = `
import binascii, json, struct, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as package:
    assert package.testzip() is None
    app = json.loads(package.read('manifest.json'))['manifest']['application']
    crc = binascii.crc_hqx(package.read(app['bin_file']), 0xffff)
    assert app['init_packet_data']['firmware_crc16'] == crc
    assert struct.unpack('<H', package.read(app['dat_file'])[-2:])[0] == crc
`;

function zip(filled, compression = 0) {
  writeFileSync(file('app.bin'), firmware(filled));
  execFileSync('python3', ['-I', '-c', makeZip, file('app.bin'), file('dfu.zip'), `${compression}`]);
  return readFileSync(file('dfu.zip'));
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

test('the zip still passes checks by Python', async () => {
  writeFileSync(file('filled.zip'), await fillSettings(zip(block()), long));
  execFileSync('python3', ['-I', '-c', checkZip, file('filled.zip')]);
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
  await assert.rejects(fillSettings(zip(block(), 8), ''), /as this project makes them/);
  execFileSync('python3', [
    '-I',
    '-c',
    "import sys, zipfile\nzipfile.ZipFile(sys.argv[1], 'w').writestr('a.txt', 'a')",
    file('other.zip'),
  ]);
  await assert.rejects(fillSettings(readFileSync(file('other.zip')), ''), /not a DFU package/);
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

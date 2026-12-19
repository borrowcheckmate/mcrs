import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { BOARDS, download, IMAGE_END, install, KINDS, loadIndex, md5, NRF_BOARDS, publishedFile, refuse, releaseFile } from './install.mjs';

const read = (path) => readFileSync(new URL(path, import.meta.url));
const nodeMd5 = (bytes) => createHash('md5').update(bytes).digest('hex');
const named = (name, message = name) => Object.assign(new Error(message), { name });

const image = (over = {}) => ({
  esp: true,
  suffix: '-merged',
  board: 'heltec-v3',
  bytes: Uint8Array.from({ length: 5000 }, (_, i) => i * 7),
  ...over,
});

/** A port, and a library that records its calls and fails where `fail` says. */
function fake({ chip = 'ESP32-S3', size = '8MB', fail = {}, flash } = {}) {
  const calls = [];
  const step = async (name) => {
    calls.push(name);
    if (fail[name]) throw fail[name];
  };
  const port = {};
  const serial = {
    requestPort: async () => {
      await step('requestPort');
      return port;
    },
  };
  const library = {
    Transport: class {
      constructor(given) {
        assert.equal(given, port);
      }
      setRTS = (value) => step(`setRTS ${value}`);
      disconnect = () => step('disconnect');
    },
    ESPLoader: class {
      main = async () => {
        await step('main');
        this.chip = { CHIP_NAME: chip };
      };
      detectFlashSize = async () => {
        await step('detectFlashSize');
        return size;
      };
      writeFlash = async (options) => {
        fake.options = options;
        await step('writeFlash');
        const [{ data }] = options.fileArray;
        options.reportProgress(0, 0, 100);
        options.reportProgress(0, 50, 100);
        options.reportProgress(0, 100, 100);
        // As the library does: compare the chip's MD5 with that of the file.
        if (options.calculateMD5Hash(data) !== nodeMd5(flash ?? data)) {
          throw new Error('MD5 of file does not match data in flash!');
        }
      };
      after = (mode) => step(`after ${mode}`);
      eraseFlash = () => assert.fail('the whole flash was erased');
    },
  };
  const progress = [];
  const run = (over) =>
    install({
      serial,
      load: async () => {
        await step('load');
        return library;
      },
      image: image(over),
      onProgress: (...args) => progress.push(args),
    });
  return { calls, progress, run };
}

const failsWith = async (promise, kind, words) => {
  await assert.rejects(promise, (error) => {
    assert.equal(error.kind, kind);
    if (words) assert.match(error.message, words);
    return true;
  });
};

test('the steps, in order', async () => {
  const { calls, progress, run } = fake();
  assert.deepEqual(await run(), { restarted: true });
  assert.deepEqual(calls, [
    'requestPort',
    'load',
    'main',
    'detectFlashSize',
    'writeFlash',
    'setRTS true',
    'after hard_reset',
    'disconnect',
  ]);
  assert.deepEqual(progress, [['connect'], ['write', 0], ['write', 0], ['write', 0.5], ['verify'], ['restart']]);
});

test('only the range of the image is written, at 0, and nothing erases the rest', async () => {
  await fake().run();
  const { fileArray, eraseAll, flashMode, flashFreq, flashSize, calculateMD5Hash } = fake.options;
  assert.deepEqual(fileArray, [{ address: 0, data: image().bytes }]);
  assert.equal(eraseAll, false);
  // Anything else would change the header of the image.
  assert.deepEqual([flashMode, flashFreq, flashSize], ['keep', 'keep', 'keep']);
  assert.equal(calculateMD5Hash, md5);
  for (const file of ['./install.mjs', './install-ui.mjs']) {
    assert.doesNotMatch(read(file).toString(), /eraseFlash|eraseAll:\s*true|erase_flash/);
  }
});

test('an image may not reach the settings', async () => {
  const table = read('../crates/terp-esp32/partitions.csv').toString();
  assert.equal(IMAGE_END, Number(/^meshcore,[^,]*,[^,]*,\s*(0x\w+)/m.exec(table)[1]));
  const { calls, run } = fake();
  await failsWith(run({ bytes: new Uint8Array(IMAGE_END + 1) }), 'refused', /settings/);
  assert.deepEqual(calls, []);
});

test('the flash sizes are those the images are built for', () => {
  const makefile = read('../Makefile').toString();
  for (const [board, { flashMB }] of Object.entries(BOARDS)) {
    const variable = board.toUpperCase().replaceAll('-', '_');
    assert.match(makefile, new RegExp(`^${variable}_FLASH_SIZE := ${flashMB}mb$`, 'm'));
  }
});

test('only a merged image of a known board is installed', async () => {
  assert.equal(refuse(image()), null);
  assert.match(refuse(image({ suffix: '-upgrade' })), /Wi-Fi/);
  assert.match(refuse(image({ board: null })), /name/);
  assert.match(refuse(image({ board: 'rak4631' })), /name/);
  assert.ok(refuse(image({ esp: false })));
  const { calls, run } = fake();
  await failsWith(run({ suffix: '-upgrade' }), 'refused');
  assert.deepEqual(calls, []);
});

/** Runs a failing install and checks that nothing was written. */
async function refused(options, kind, words) {
  const { calls, run } = fake(options);
  await failsWith(run(), kind, words);
  assert.ok(!calls.includes('writeFlash'), 'something was written');
  return calls;
}

test('no port chosen', async () => {
  const calls = await refused({ fail: { requestPort: named('NotFoundError') } }, 'no-port', /port/);
  assert.deepEqual(calls, ['requestPort']);
});

test('the library does not load', async () => {
  await refused({ fail: { load: new TypeError('Failed to fetch') } }, 'load', /Reload/);
});

test('the port is in use', async () => {
  for (const name of ['NetworkError', 'InvalidStateError']) {
    await refused({ fail: { main: named(name) } }, 'busy', /Close serial monitors/);
  }
});

test('the board is not in download mode', async () => {
  const calls = await refused(
    { fail: { main: new Error('Failed to connect with the device') } },
    'no-answer',
    /hold the PRG button.*press RST/,
  );
  assert.equal(calls.at(-1), 'disconnect');
});

test('another chip', async () => {
  await refused({ chip: 'ESP32-C3' }, 'wrong-chip', /This is an ESP32-C3, not an ESP32-S3/);
  const unknown = new Error('Unexpected CHIP magic value 0x1. Failed to autodetect chip type.');
  await refused({ fail: { main: unknown } }, 'wrong-chip');
});

test('a flash size that is not of the board', async () => {
  await refused({ size: '16MB' }, 'flash-size', /16 MB.*Heltec V3 has 8 MB/);
  await refused({ size: '4MB' }, 'flash-size');
  const v4 = fake({ size: '8MB' });
  await failsWith(v4.run({ board: 'heltec-v4' }), 'flash-size');
  await fake({ size: '16MB' }).run({ board: 'heltec-v4' });
});

test('a flash size that can not be read', async () => {
  await refused({ size: null }, 'unknown-size');
  await refused({ size: '512KB' }, 'unknown-size');
  await refused({ fail: { detectFlashSize: new Error('timeout') } }, 'unknown-size');
});

test('the cable comes out while writing', async () => {
  const { calls, run } = fake({ fail: { writeFlash: named('NetworkError', 'The device has been lost.') } });
  await failsWith(run(), 'lost', /start again/);
  assert.equal(calls.at(-1), 'disconnect');
  assert.ok(!calls.includes('after hard_reset'));
});

test('a failed verification is reported, and the board is not restarted', async () => {
  const { calls, run } = fake({ flash: new Uint8Array(5000) });
  await failsWith(run(), 'verify', /not what was sent/);
  assert.ok(!calls.includes('after hard_reset'));
});

test('a failed restart is not a failed install', async () => {
  const { run } = fake({ fail: { 'after hard_reset': new Error('gone') } });
  assert.deepEqual(await run(), { restarted: false });
});

test('a port that can not be closed does not hang the page', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  let settled;
  const library = {
    Transport: class {
      disconnect = () => new Promise(() => {});
    },
    ESPLoader: class {
      main = async () => {
        throw new Error('gone');
      };
    },
  };
  const done = install({ serial: { requestPort: async () => ({}) }, load: async () => library, image: image() });
  done.catch((error) => (settled = error.kind));
  for (let i = 0; i < 10; i++) await new Promise(setImmediate);
  context.mock.timers.tick(2000);
  await assert.rejects(done);
  assert.equal(settled, 'no-answer');
});

test('MD5 is that of Node', () => {
  for (const length of [0, 1, 55, 56, 63, 64, 65, 1000, 1 << 20]) {
    const bytes = Uint8Array.from({ length }, (_, i) => (i * 31 + 7) ^ (i >> 8));
    assert.equal(md5(bytes), nodeMd5(bytes), `${length} bytes`);
  }
});

test('the library is the one that was taken in', () => {
  const written = /SHA-256 of bundle\.js:\s+([0-9a-f]{64})/.exec(read('./vendor/esptool-js/README.txt').toString())[1];
  const found = createHash('sha256').update(read('./vendor/esptool-js/bundle.js')).digest('hex');
  assert.equal(found, written);
  assert.equal(found, 'd6a4b0b7c9b747a7370cfa976164a962f56332d5faa7c3b45cdb95a2a8b1d456');
});

const published = [
  ...Object.keys(BOARDS).flatMap((board) => KINDS.esp.map((kind) => `terp-${board}-1a2b${kind}`)),
  ...Object.keys(NRF_BOARDS).flatMap((board) => KINDS.nrf.map((kind) => `terp-${board}-1a2b${kind}`)),
];
const answer = (body, ok = true) => async () => ({
  ok,
  status: ok ? 200 : 404,
  json: async () => JSON.parse(body),
  arrayBuffer: async () => new TextEncoder().encode(body).buffer,
});

test('every board and kind has its file in the index', async () => {
  const index = await loadIndex(answer(JSON.stringify({ version: '1a2b', files: published })), 'index.json');
  assert.equal(index.version, '1a2b');
  for (const board of Object.keys(BOARDS)) {
    assert.equal(releaseFile(index, board, KINDS.esp[0]), `terp-${board}-1a2b-merged.bin`);
    assert.equal(releaseFile(index, board, KINDS.esp[1]), `terp-${board}-1a2b-upgrade.bin`);
  }
  for (const board of Object.keys(NRF_BOARDS)) {
    assert.equal(releaseFile(index, board, KINDS.nrf[0]), `terp-${board}-1a2b-dfu-ota.zip`);
    assert.equal(releaseFile(index, board, KINDS.nrf[1]), `terp-${board}-1a2b.uf2`);
  }
  assert.equal(releaseFile(index, 'heltec-v2', KINDS.esp[0]), null);
  assert.equal(releaseFile(null, 'heltec-v3', KINDS.esp[0]), null);
});

test('a missing or broken index is as none', async () => {
  const offline = async () => {
    throw new TypeError('Failed to fetch');
  };
  for (const fetch of [answer('{}', false), answer('<html>'), answer('{"files":[]}'), answer('null'), offline]) {
    assert.equal(await loadIndex(fetch, 'index.json'), null);
  }
  const odd = await loadIndex(answer('{"version":"1","files":["../secret","https://x/y","a.uf2",null]}'), 'index.json');
  assert.deepEqual(odd.files, ['a.uf2']);
});

test('a failed download throws', async () => {
  assert.deepEqual([...(await download(answer('ab'), 'x'))], [97, 98]);
  await assert.rejects(download(answer('', false), 'x'), /404/);
});

const INDEX_URL = 'https://example.test/firmware/index.json';
const OLD = { version: '1a2b', files: ['terp-heltec-v3-1a2b-merged.bin'] };
const OLD_NAME = 'terp-heltec-v3-1a2b-merged.bin';

/** A fetch that answers `files` by name and `index` for the index, and records the asks. */
function web({ index, files = {} }) {
  const asked = [];
  const fetch = async (url) => {
    const name = String(url).split('/').pop();
    asked.push(name);
    if (name === 'index.json') return answer(JSON.stringify(index))();
    return answer(files[name] ?? '', files[name] !== undefined)();
  };
  return { fetch, asked };
}

test('a file that is still there is downloaded without reading the index again', async () => {
  const { fetch, asked } = web({ index: OLD, files: { [OLD_NAME]: 'bytes' } });
  const got = await publishedFile(fetch, INDEX_URL, OLD, OLD_NAME, 'heltec-v3', KINDS.esp[0]);
  assert.equal(got.index, OLD);
  assert.equal(got.file.name, OLD_NAME);
  assert.deepEqual([...got.file.bytes], [...new TextEncoder().encode('bytes')]);
  assert.deepEqual(asked, [OLD_NAME]);
});

test('a replaced file is downloaded from the new index, once', async () => {
  const fresh = { version: '3c4d', files: ['terp-heltec-v3-3c4d-merged.bin'] };
  const { fetch, asked } = web({ index: fresh, files: { 'terp-heltec-v3-3c4d-merged.bin': 'new' } });
  const got = await publishedFile(fetch, INDEX_URL, OLD, OLD_NAME, 'heltec-v3', KINDS.esp[0]);
  assert.equal(got.index.version, '3c4d');
  assert.equal(got.file.name, 'terp-heltec-v3-3c4d-merged.bin');
  assert.deepEqual([...got.file.bytes], [...new TextEncoder().encode('new')]);
  assert.deepEqual(asked, [OLD_NAME, 'index.json', 'terp-heltec-v3-3c4d-merged.bin']);
});

test('an index that did not change does not ask for the same file again', async () => {
  const { fetch, asked } = web({ index: OLD });
  const got = await publishedFile(fetch, INDEX_URL, OLD, OLD_NAME, 'heltec-v3', KINDS.esp[0]);
  assert.equal(got.file, null);
  assert.deepEqual(got.index, OLD);
  assert.deepEqual(asked, [OLD_NAME, 'index.json']);
});

test('an index that can not be read keeps the old one', async () => {
  const fetch = async (url) => {
    if (String(url).split('/').pop() === 'index.json') throw new TypeError('Failed to fetch');
    return answer('', false)();
  };
  const got = await publishedFile(fetch, INDEX_URL, OLD, OLD_NAME, 'heltec-v3', KINDS.esp[0]);
  assert.equal(got.file, null);
  assert.equal(got.index, OLD);
});

test('a second file that fails as well gives no file', async () => {
  const fresh = { version: '3c4d', files: ['terp-heltec-v3-3c4d-merged.bin'] };
  const { fetch, asked } = web({ index: fresh });
  const got = await publishedFile(fetch, INDEX_URL, OLD, OLD_NAME, 'heltec-v3', KINDS.esp[0]);
  assert.equal(got.file, null);
  assert.equal(got.index.version, '3c4d');
  assert.deepEqual(asked, [OLD_NAME, 'index.json', 'terp-heltec-v3-3c4d-merged.bin']);
});

// The steps of installing a merged ESP32-S3 image over Web Serial, without any
// DOM code. The library that talks to the chip is passed in, so that Node can
// test the steps.

/** Flash of the chip per board, as `--flash-size` in the Makefile. */
export const BOARDS = {
  'heltec-v3': { name: 'Heltec V3', flashMB: 8 },
  'heltec-v4': { name: 'Heltec V4', flashMB: 16 },
  'heltec-wsl3': { name: 'Heltec WSL3', flashMB: 8 },
};

// Where `meshcore` in platform/esp32/partitions.csv starts. The settings and
// the official firmware's files lie behind it, and a write must stay in front.
export const IMAGE_END = 0x620000;

const BAUD = 460800;

const AGAIN = 'Then try again and choose the port once more.';
const DOWNLOAD_MODE =
  'Put the board in download mode: hold the PRG button (also called BOOT or USER), ' +
  `press RST once, then let go of PRG. ${AGAIN}`;

export const MESSAGES = {
  'no-port':
    'No port was chosen. Connect the board with a USB cable that can carry data, not only charge, ' +
    'try again and pick its port in the list. If the list stays empty, the computer may need a ' +
    'driver for the USB chip of the board.',
  busy:
    'The port could not be opened. Close serial monitors, flash tools and other tabs that use the ' +
    'board, or unplug it and plug it in again. On Linux your user may also need access to serial ' +
    `ports (the dialout group). ${AGAIN}`,
  'no-answer': `The board did not answer. Nothing was written. ${DOWNLOAD_MODE}`,
  'unknown-size': `The size of the board's flash could not be read, so nothing was written. ${DOWNLOAD_MODE}`,
  lost:
    'The connection broke off while writing, for example because the cable came loose. The board ' +
    'can always be brought back: plug it in again and start again. If it does not answer, ' +
    DOWNLOAD_MODE.replace('Put', 'put'),
  verify:
    'What the board holds is not what was sent. Start again. If it happens again, use another ' +
    'cable or another USB port.',
  load: 'The part of this page that talks to the board could not be loaded. Reload the page and try again.',
};

export class InstallError extends Error {
  constructor(kind, message = MESSAGES[kind], cause) {
    super(message, { cause });
    this.kind = kind;
  }
}

/** Why `image`, as `recognise` in setup.mjs has it, can't be installed, or `null`. */
export function refuse(image) {
  if (!image.esp) return 'This file is not for an ESP32-S3 board.';
  if (image.suffix !== '-merged') {
    return (
      'This file is for an update over Wi-Fi and can not be installed over USB: it is only the ' +
      'program, without the start-up code that has to be at the start of the memory. ' +
      'For USB, choose the file that ends in -merged.bin.'
    );
  }
  if (!BOARDS[image.board]) {
    return (
      'The file name does not say which board the file is for, so this page can not check it. ' +
      'To install over USB, keep the name the file was downloaded with.'
    );
  }
  return null;
}

/**
 * Writes `image.bytes` to the start of the flash of the board on a port that
 * the user chooses, and verifies it. Nothing else is erased or written.
 * `load` gives the library: `{ ESPLoader, Transport }`. `onProgress` gets a
 * step and, while writing, how far it is from 0 to 1.
 *
 * Returns `{ restarted }`, or throws an `InstallError`.
 */
export async function install({ serial, load, image, onProgress = () => {} }) {
  const reason = refuse(image);
  if (reason) throw new InstallError('refused', reason);
  const board = BOARDS[image.board];
  if (image.bytes.length > IMAGE_END) {
    throw new InstallError('refused', 'This file is so large that it would overwrite the settings. Nothing was written.');
  }

  // First, while the browser still counts the click as the user's.
  let port;
  try {
    port = await serial.requestPort();
  } catch (error) {
    throw new InstallError('no-port', undefined, error);
  }

  let library;
  try {
    library = await load();
  } catch (error) {
    throw new InstallError('load', undefined, error);
  }

  onProgress('connect');
  const transport = new library.Transport(port);
  // The library logs to the console without a terminal.
  const terminal = { clean() {}, write() {}, writeLine() {} };
  const loader = new library.ESPLoader({ transport, baudrate: BAUD, terminal });
  try {
    try {
      await loader.main();
    } catch (error) {
      // What `port.open` throws for a port that is taken.
      if (error.name === 'NetworkError' || error.name === 'InvalidStateError') {
        throw new InstallError('busy', undefined, error);
      }
      if (/unexpected chip|failed to autodetect/i.test(error.message)) throw wrongChip(null, error);
      throw new InstallError('no-answer', undefined, error);
    }
    if (loader.chip.CHIP_NAME !== 'ESP32-S3') throw wrongChip(loader.chip.CHIP_NAME);
    await checkSize(loader, board);

    onProgress('write', 0);
    try {
      await loader.writeFlash({
        fileArray: [{ address: 0, data: image.bytes }],
        flashMode: 'keep',
        flashFreq: 'keep',
        flashSize: 'keep',
        eraseAll: false,
        compress: true,
        reportProgress: (_file, written, total) => {
          if (written < total) onProgress('write', written / total);
          else onProgress('verify');
        },
        // With this the library compares what the flash holds, and throws.
        calculateMD5Hash: md5,
      });
    } catch (error) {
      throw new InstallError(/md5/i.test(error.message) ? 'verify' : 'lost', undefined, error);
    }

    onProgress('restart');
    try {
      // The library only releases the reset line, so pull it first.
      await transport.setRTS(true);
      await loader.after('hard_reset');
    } catch {
      return { restarted: false };
    }
    return { restarted: true };
  } finally {
    await close(transport);
  }
}

function wrongChip(name, cause) {
  const found = name ? `This is an ${name}, not an ESP32-S3.` : 'This is not an ESP32-S3.';
  return new InstallError(
    'wrong-chip',
    `${found} The file is only for a Heltec V3, V4 or WSL3. Nothing was written.`,
    cause,
  );
}

async function checkSize(loader, board) {
  let size;
  try {
    size = await loader.detectFlashSize();
  } catch (error) {
    throw new InstallError('unknown-size', undefined, error);
  }
  const found = /^(\d+)MB$/.exec(size ?? '');
  if (!found) throw new InstallError('unknown-size');
  if (Number(found[1]) !== board.flashMB) {
    throw new InstallError(
      'flash-size',
      `The connected board has ${found[1]} MB of flash, but a ${board.name} has ${board.flashMB} MB. ` +
        'This file is for another board. Nothing was written. Get the file for your own board.',
    );
  }
}

/** Frees the port for a next try. After a pulled cable this may never end. */
async function close(transport) {
  let timer;
  try {
    await Promise.race([
      transport.disconnect(),
      new Promise((resolve) => {
        timer = setTimeout(resolve, 2000);
      }),
    ]);
  } catch {
    // The port is gone or was never opened.
  } finally {
    clearTimeout(timer);
  }
}

// MD5 as hex, which the chip computes over what it holds. Web Crypto has none.
const SHIFT = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
const SINES = Array.from({ length: 64 }, (_, i) => Math.floor(Math.abs(Math.sin(i + 1)) * 2 ** 32) >>> 0);

export function md5(bytes) {
  const data = new Uint8Array((((bytes.length + 8) >> 6) + 1) << 6);
  data.set(bytes);
  data[bytes.length] = 0x80;
  const view = new DataView(data.buffer);
  view.setUint32(data.length - 8, (bytes.length * 8) >>> 0, true);
  view.setUint32(data.length - 4, Math.floor(bytes.length / 2 ** 29), true);

  const state = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
  for (let at = 0; at < data.length; at += 64) {
    let [a, b, c, d] = state;
    for (let i = 0; i < 64; i++) {
      const round = i >> 4;
      const f = [(b & c) | (~b & d), (d & b) | (~d & c), b ^ c ^ d, c ^ (b | ~d)][round];
      const g = [i, 5 * i + 1, 3 * i + 5, 7 * i][round] % 16;
      const sum = (a + f + SINES[i] + view.getUint32(at + 4 * g, true)) | 0;
      const shift = SHIFT[4 * round + (i % 4)];
      [a, d, c, b] = [d, c, b, (b + ((sum << shift) | (sum >>> (32 - shift)))) | 0];
    }
    [a, b, c, d].forEach((word, i) => {
      state[i] = (state[i] + word) | 0;
    });
  }
  return state
    .flatMap((word) => [0, 8, 16, 24].map((shift) => ((word >>> shift) & 0xff).toString(16).padStart(2, '0')))
    .join('');
}

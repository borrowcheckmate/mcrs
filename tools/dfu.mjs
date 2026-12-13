// The serial update protocol of Adafruit's nRF52 bootloader, as
// `adafruit-nrfutil dfu serial` speaks it for an application, without any DOM
// code. The packet format and the waits follow that tool, see LICENSE-nrfutil:
// https://github.com/adafruit/Adafruit_nRF52_nrfutil/blob/master/nordicsemi/dfu/dfu_transport_serial.py
// The other end:
// https://github.com/adafruit/Adafruit_nRF52_Bootloader/tree/master/lib/sdk11/components/libraries/bootloader_dfu

import { crc16 } from './firmware-settings.mjs';

const [INIT, START, DATA, STOP] = [1, 3, 4, 5];
const APPLICATION = 4;
const CHUNK = 512;
const PAGE = 4096;
// What nrfutil allows the chip per page of flash, with its processor stopped.
const ERASE_MS = 89.7;
const WRITE_MS = 102.4;

export class DfuError extends Error {
  /** `stage` is `start` before anything changed, `transfer` or `restart`. */
  constructor(stage) {
    super(`DFU failed at ${stage}`);
    this.stage = stage;
  }
}

const words = (...values) => new Uint8Array(new Uint32Array(values).buffer);
const join = (...parts) => Uint8Array.from(parts.flatMap((part) => [...part]));
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** One packet as it goes over the wire: header, payload and CRC, in SLIP. */
export function frame(sequence, payload) {
  const header = [
    // Data integrity and reliable packet, this number and the next.
    sequence | (((sequence + 1) % 8) << 3) | 0xc0,
    14 | ((payload.length & 0x0f) << 4),
    payload.length >> 4,
  ];
  header.push(-(header[0] + header[1] + header[2]) & 0xff);
  const packet = join(header, payload);
  const crc = crc16(packet);
  const wire = [0xc0];
  for (const byte of [...packet, crc & 0xff, crc >> 8]) {
    if (byte === 0xc0) wire.push(0xdb, 0xdc);
    else if (byte === 0xdb) wire.push(0xdb, 0xdd);
    else wire.push(byte);
  }
  wire.push(0xc0);
  return Uint8Array.from(wire);
}

/** The payloads of an update in order, each with the wait after it. */
export function messages(bin, dat) {
  const erase = Math.max(500, (Math.floor(bin.length / PAGE) + 1) * ERASE_MS);
  const all = [
    { payload: words(START, APPLICATION, 0, 0, bin.length), after: erase },
    { payload: join(words(INIT), dat, [0, 0]), after: 0 },
  ];
  const chunks = Math.ceil(bin.length / CHUNK);
  for (let i = 0; i < chunks; i++) {
    all.push({
      payload: join(words(DATA), bin.subarray(i * CHUNK, (i + 1) * CHUNK)),
      // A page is written after every eighth, and after the last.
      after: (i % 8 === 0 ? WRITE_MS : 0) + (i === chunks - 1 ? WRITE_MS : 0),
    });
  }
  all.push({ payload: words(STOP), after: 0 });
  return all;
}

/** How long the board may take to restart after the last packet. */
function activateMs(length) {
  const pages = Math.floor(length / PAGE) + 1;
  return pages * (ERASE_MS + WRITE_MS) + 5000;
}

/** Reads all that comes from an open port, so that its loss is noticed. */
function link(port) {
  const reader = port.readable.getReader();
  const writer = port.writable.getWriter();
  let bytes = [];
  let gone = false;
  let wake = () => {};
  const pump = (async () => {
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        bytes.push(...value);
        wake();
      }
    } catch {
      // The port was lost.
    } finally {
      gone = true;
      wake();
      reader.releaseLock();
    }
  })();

  /** Waits until `found` gives something, the port is gone or `ms` passed. */
  async function until(found, ms) {
    let late = false;
    const timer = setTimeout(() => {
      late = true;
      wake();
    }, ms);
    try {
      for (;;) {
        const result = found();
        if (result !== undefined || gone || late) return result;
        await new Promise((resolve) => (wake = resolve));
      }
    } finally {
      clearTimeout(timer);
    }
  }

  return {
    async send(data) {
      bytes = [];
      await writer.write(data);
    },
    /** The number the bootloader expects next, from its acknowledgement. */
    acknowledged: (ms) =>
      until(() => {
        const start = bytes.indexOf(0xc0);
        const end = bytes.indexOf(0xc0, start + 1);
        if (start < 0 || end < 0) return undefined;
        let first = bytes[start + 1];
        if (first === 0xdb) first = bytes[start + 2] === 0xdc ? 0xc0 : 0xdb;
        return (first >> 3) & 7;
      }, ms),
    lost: (ms) => until(() => (gone ? true : undefined), ms),
    async close() {
      await reader.cancel().catch(() => {});
      await pump;
      writer.releaseLock();
      await port.close().catch(() => {});
    },
  };
}

/**
 * Sends an application and its init packet to a board in update mode on a
 * port that is not open yet, and waits until the board restarts. The
 * bootloader only does that when the CRC of what it wrote is right.
 *
 * Throws what `port.open` throws, or a `DfuError`.
 */
export async function transfer(port, { bin, dat }, { onProgress = () => {}, sleep = wait, ackMs = 1000 } = {}) {
  await port.open({ baudRate: 115200 });
  let connection;
  let stage = 'start';
  try {
    await port.setSignals({ dataTerminalReady: true });
    await sleep(100);
    connection = link(port);
    const all = messages(bin, dat);
    for (const [index, { payload, after }] of all.entries()) {
      const sequence = (index + 1) % 8;
      const data = frame(sequence, payload);
      let answered = false;
      // The bootloader drops a packet it had already, so sending again is safe.
      for (let attempt = 0; attempt < 3 && !answered; attempt++) {
        // A port that is gone gives no answer either.
        await connection.send(data).catch(() => {});
        answered = (await connection.acknowledged(ackMs)) === (sequence + 1) % 8;
      }
      // The board may restart before the answer to the last packet arrives.
      if (!answered && index < all.length - 1) throw new DfuError(stage);
      stage = 'transfer';
      onProgress(index + 1, all.length);
      if (after) await sleep(after);
    }
    stage = 'restart';
    if (!(await connection.lost(activateMs(bin.length)))) throw new DfuError(stage);
  } catch (error) {
    throw error instanceof DfuError ? error : new DfuError(stage);
  } finally {
    if (connection) await connection.close();
    else await port.close().catch(() => {});
  }
}

/**
 * Opens a port at 1200 baud and drops DTR, which restarts a board that answers
 * the touch, with Adafruit's Arduino core or with MCRS, into update mode. It
 * then is another port.
 */
export async function touch(port, { sleep = wait } = {}) {
  await port.open({ baudRate: 1200 });
  try {
    await port.setSignals({ dataTerminalReady: true });
    await sleep(100);
    await port.setSignals({ dataTerminalReady: false });
    await sleep(100);
  } catch {
    // The board may be gone already.
  } finally {
    await port.close().catch(() => {});
  }
}

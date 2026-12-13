// A Web Serial port with a simulated nRF52840 bootloader behind it, for tests.
// It checks packets as hci_transport.c and dfu_single_bank.c of the Adafruit
// bootloader do, as far as an application update needs it. It says nothing
// about timing, USB or flash of a real board.
// https://github.com/adafruit/Adafruit_nRF52_Bootloader

const words = (bytes) => new DataView(bytes.buffer, bytes.byteOffset).getUint32(0, true);

/** crc16_compute of the Nordic SDK, written as it is there. */
function crc16(bytes) {
  let crc = 0xffff;
  for (const byte of bytes) {
    crc = ((crc >> 8) | (crc << 8)) & 0xffff;
    crc ^= byte;
    crc ^= (crc & 0xff) >> 4;
    crc ^= (crc << 12) & 0xffff;
    crc ^= ((crc & 0xff) << 5) & 0xffff;
  }
  return crc & 0xffff;
}

/**
 * `silent` never answers. `deaf` lists received packets, counted from 0, that
 * are lost on the way, `mute` those whose answer is lost. `unplugAfter` drops
 * the port after that many packets. `spoil` changes a byte that was received.
 * `expected` is the number it waits for, other than 1 after an earlier try.
 */
export function simulatedBootloader(options = {}) {
  const { silent, deaf = [], mute = [], unplugAfter, spoil, delay = 0 } = options;
  const [vendor, product] = options.id ?? [0x239a, 0x0029];
  // `packets` holds the sequence number and payload of each packet taken.
  const log = { packets: [], opened: [], signals: [], received: [], restarted: false };
  let expected = options.expected ?? 1;
  let size;
  let init;
  let seen = 0;
  let controller;
  let incoming;

  function drop(name) {
    controller?.error(new DOMException(name, 'NetworkError'));
    controller = undefined;
  }

  function answer() {
    const ack = [expected << 3, 0, 0];
    ack.push(-ack[0] & 0xff);
    controller.enqueue(Uint8Array.from([0xc0, ...ack, 0xc0]));
  }

  function process(payload) {
    const type = words(payload);
    if (type === 3) {
      const [mode, softdevice, bootloader, app] = [4, 8, 12, 16].map((at) => words(payload.subarray(at)));
      if (mode !== 4 || softdevice || bootloader || app % 4) throw new Error('not an application');
      size = app;
      log.received = [];
    } else if (type === 1) {
      init = payload.slice(4, -2);
    } else if (type === 4) {
      for (let at = 4; at < payload.length; at++) log.received.push(payload[at]);
    } else if (type === 5) {
      const image = Uint8Array.from(log.received);
      if (spoil) image[spoil] ^= 1;
      const wanted = init[init.length - 2] | (init[init.length - 1] << 8);
      // As dfu_image_validate: only a right image is started.
      if (image.length === size && crc16(image) === wanted) {
        log.restarted = true;
        setTimeout(() => drop('The device has been lost.'), 5);
      }
    }
  }

  async function packet(bytes) {
    const number = seen++;
    if (number === unplugAfter) return drop('The device has been lost.');
    if (silent || deaf.includes(number)) return;
    const length = (bytes[1] >> 4) | (bytes[2] << 4);
    const crc = bytes[bytes.length - 2] | (bytes[bytes.length - 1] << 8);
    const sound =
      (bytes[0] & 0xc0) === 0xc0 &&
      (bytes[1] & 0x0f) === 14 &&
      ((bytes[0] + bytes[1] + bytes[2] + bytes[3]) & 0xff) === 0 &&
      bytes.length === length + 6 &&
      crc16(bytes.subarray(0, -2)) === crc;
    if (!sound) throw new Error(`packet ${number} is not sound`);
    const sequence = bytes[0] & 7;
    const wanted = sequence === expected;
    if (wanted) expected = (expected + 1) % 8;
    await new Promise((resolve) => setTimeout(resolve, delay));
    if (!controller) return;
    if (!mute.includes(number)) answer();
    if (wanted) {
      const payload = bytes.slice(4, -2);
      log.packets.push({ sequence, payload });
      process(payload);
    }
  }

  async function receive(data) {
    for (const byte of data) {
      if (byte === 0xc0) {
        const bytes = incoming;
        incoming = [];
        if (bytes?.length) {
          const plain = [];
          for (let i = 0; i < bytes.length; i++) {
            plain.push(bytes[i] === 0xdb ? (bytes[++i] === 0xdc ? 0xc0 : 0xdb) : bytes[i]);
          }
          await packet(Uint8Array.from(plain));
        }
      } else {
        incoming?.push(byte);
      }
    }
  }

  log.port = {
    readable: null,
    writable: null,
    getInfo: () => ({ usbVendorId: vendor, usbProductId: product }),
    async setSignals(signals) {
      log.signals.push(signals);
    },
    async open({ baudRate }) {
      log.opened.push(baudRate);
      incoming = [];
      this.readable = new ReadableStream({ start: (c) => (controller = c) });
      this.writable = new WritableStream({ write: (data) => (controller ? receive(data) : undefined) });
    },
    async close() {
      this.readable = this.writable = null;
    },
  };
  return log;
}

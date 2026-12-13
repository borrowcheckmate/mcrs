// A Web Serial port with a simulated ESP32 behind it, for tests: it answers the
// serial protocol of the ROM and the flasher stub as far as installing needs
// it, and keeps a flash in memory. It does not run any code of the stub, so it
// says nothing about timing, reset wiring or a real chip.
// https://docs.espressif.com/projects/esptool/en/latest/esp32s3/advanced-topics/serial-protocol.html

const SPI_W0 = 0x60002058;
const SECTOR = 4096;

const word = (bytes, at) => new DataView(bytes.buffer, bytes.byteOffset).getUint32(at, true);
const words = (...values) => new Uint8Array(new Uint32Array(values).buffer);

async function inflate(chunks) {
  const stream = new Blob(chunks).stream().pipeThrough(new DecompressionStream('deflate'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/**
 * `md5` gives the hex digest of bytes. `silent` never answers, `unplugAfter`
 * drops the port after that many data blocks, and `corrupt` stores one byte wrong.
 */
export function simulatedPort({ md5, chipId = 9, sizeId = 0x17, flash, silent, unplugAfter, corrupt, delay = 0 }) {
  flash ??= new Uint8Array(8 << 20).fill(0xaa);
  const log = { flash, commands: [], written: [], signals: [] };
  let stub = false;
  let incoming = [];
  let escaped = false;
  let download;
  let controller;
  let blocks = 0;

  function send(payload) {
    const framed = [0xc0];
    for (const byte of payload) {
      if (byte === 0xc0) framed.push(0xdb, 0xdc);
      else if (byte === 0xdb) framed.push(0xdb, 0xdd);
      else framed.push(byte);
    }
    framed.push(0xc0);
    controller.enqueue(new Uint8Array(framed));
  }

  function reply(op, value = 0, data = []) {
    // The data ends in two status bytes, zero for success.
    const packet = new Uint8Array(8 + data.length + 2);
    packet.set([1, op, data.length + 2, 0]);
    packet.set(words(value), 4);
    packet.set(data, 8);
    send(packet);
  }

  async function handle(packet) {
    const op = packet[1];
    const data = packet.subarray(8);
    log.commands.push(op);
    if (silent) return;
    if (op === 0x08) {
      // The ROM answers a sync eight times, with a value that is not zero.
      for (let i = 0; i < 8; i++) reply(op, stub ? 0 : 1);
    } else if (op === 0x14) {
      const info = new Uint8Array(20);
      info.set(words(chipId), 12);
      reply(op, 0, info);
    } else if (op === 0x0a) {
      reply(op, word(data, 0) === SPI_W0 ? sizeId << 16 : 0);
    } else if (op === 0x06) {
      reply(op);
      stub = true;
      send(new TextEncoder().encode('OHAI'));
    } else if (op === 0x10) {
      download = { size: word(data, 0), offset: word(data, 12), chunks: [] };
      reply(op);
    } else if (op === 0x11) {
      if (blocks++ === unplugAfter) {
        controller.error(new DOMException('The device has been lost.', 'NetworkError'));
        controller = undefined;
        return;
      }
      download.chunks.push(data.slice(16, 16 + word(data, 0)));
      await new Promise((resolve) => setTimeout(resolve, delay));
      reply(op);
    } else if (op === 0x13) {
      await finish();
      const hex = md5(flash.subarray(word(data, 0), word(data, 0) + word(data, 4)));
      reply(op, 0, hex.match(/../g).map((byte) => parseInt(byte, 16)));
    } else {
      reply(op);
    }
  }

  async function finish() {
    if (!download) return;
    const { size, offset, chunks } = download;
    download = undefined;
    const image = await inflate(chunks);
    if (image.length !== size) throw new Error(`${image.length} bytes arrived, ${size} announced`);
    // The chip erases whole sectors.
    flash.fill(0xff, offset, offset + Math.ceil(size / SECTOR) * SECTOR);
    flash.set(image, offset);
    if (corrupt) flash[offset + 100] ^= 1;
    log.written.push({ offset, size });
  }

  async function receive(bytes) {
    for (const byte of bytes) {
      if (byte === 0xc0) {
        const packet = new Uint8Array(incoming);
        incoming = [];
        if (packet.length) await handle(packet);
      } else if (byte === 0xdb) {
        escaped = true;
      } else {
        incoming.push(escaped ? (byte === 0xdc ? 0xc0 : 0xdb) : byte);
        escaped = false;
      }
    }
  }

  log.port = {
    readable: null,
    writable: null,
    getInfo: () => ({ usbVendorId: 0x10c4, usbProductId: 0xea60 }),
    async setSignals(signals) {
      log.signals.push(signals);
    },
    async open() {
      stub = false;
      incoming = [];
      this.readable = new ReadableStream({ start: (c) => (controller = c) });
      this.writable = new WritableStream({ write: (bytes) => (controller ? receive(bytes) : undefined) });
    },
    async close() {
      this.readable = this.writable = null;
    },
  };
  return log;
}

// Puts an owner's settings into a finished firmware image, in the browser or in
// Node. The block it fills is described in crates/terp-repeater/src/app/settings_block.rs.
//
// Every format is opened as `{ data, save }`: the bytes the settings block is
// searched in, and a function that writes the changed block back and corrects
// the checksums around it. Both work on copies, so an error changes nothing.

export const MARKER = Uint8Array.from('MCRS\xf1SETTINGS\x8b\x2e\xd4', (c) => c.charCodeAt(0));
export const VERSION = 1;
export const HEADER_LEN = 28;
export const TEXT_CAPACITY = 4096;
const BLOCK_LEN = HEADER_LEN + TEXT_CAPACITY;

/** The settings text of an image, empty if none was filled in. */
export async function readSettings(image) {
  const { data } = await open(image);
  return findBlock(data).text;
}

/** A copy of `image` in the same format with `text` as its settings. */
export async function fillSettings(image, text) {
  // A commented-out key would still end up in the image.
  if (/(^|[\r\n])[\s#]*identity\.(seed|expanded)\s*=/.test(text)) {
    fail('The settings hold a private key (identity.seed or identity.expanded). Remove that line.');
  }
  const bytes = new TextEncoder().encode(text);
  if (bytes.length > TEXT_CAPACITY) {
    fail(`The settings are ${bytes.length} bytes; at most ${TEXT_CAPACITY} fit.`);
  }
  const { data, save } = await open(image);
  const { at } = findBlock(data);
  const block = data.subarray(at, at + BLOCK_LEN);
  const view = viewOf(block);
  view.setUint32(20, bytes.length, true);
  view.setUint32(24, crc32(bytes), true);
  // Zeros first: a longer old text may have held a password.
  block.fill(0, HEADER_LEN);
  block.set(bytes, HEADER_LEN);
  return save(at);
}

function findBlock(data) {
  const found = [];
  for (let at = data.indexOf(MARKER[0]); at >= 0; at = data.indexOf(MARKER[0], at + 1)) {
    if (MARKER.every((byte, index) => data[at + index] === byte)) found.push(at);
  }
  if (found.length === 0) fail('This image has no settings block. It may be too old or not Terp.');
  if (found.length > 1) fail('This image has more than one settings block.');
  const at = found[0];
  if (at + BLOCK_LEN > data.length) fail('The image is damaged: its settings block is cut off.');
  const view = viewOf(data.subarray(at, at + BLOCK_LEN));
  const version = view.getUint32(16, true);
  if (version !== VERSION) fail(`This image has settings format ${version}; only ${VERSION} is known.`);
  const length = view.getUint32(20, true);
  const bytes = data.subarray(at + HEADER_LEN, at + HEADER_LEN + Math.min(length, TEXT_CAPACITY));
  if (length > TEXT_CAPACITY || view.getUint32(24, true) !== crc32(bytes)) {
    fail('The image is damaged: its settings block does not match its checksum.');
  }
  return { at, text: new TextDecoder('utf-8', { fatal: true }).decode(bytes) };
}

async function open(input) {
  const image = new Uint8Array(input).slice();
  if (image.length >= 4) {
    const magic = viewOf(image).getUint32(0, true);
    if (magic === 0x04034b50) return openZip(image);
    if (magic === 0x0a324655) return openUf2(image);
    if (image[0] === 0xe9) return openEsp(image);
  }
  fail('Unknown file. Use a .bin for ESP32, or a .uf2 or .zip for nRF52840.');
}

// ESP32-S3: https://docs.espressif.com/projects/esptool/en/latest/esp32s3/advanced-topics/firmware-image-format.html

const TABLE_AT = 0x8000;

/** An app image on its own, or a merged one with bootloader and partition table. */
async function openEsp(file) {
  const images = [await openEspImage(file, 0)];
  if (images[0].end !== file.length) {
    const view = viewOf(file);
    const apps = [];
    for (let at = TABLE_AT; at + 32 <= Math.min(file.length, TABLE_AT + 0xc00); at += 32) {
      if (view.getUint16(at, true) !== 0x50aa) break;
      const offset = view.getUint32(at + 4, true);
      // Type 0 is an app. The merged image only holds the one it starts.
      if (file[at + 2] === 0 && offset < file.length) apps.push(offset);
    }
    if (apps.length === 0) fail('The image is damaged or not one of this project: no app in it.');
    for (const offset of apps) images.push(await openEspImage(file, offset));
  }
  return {
    data: file,
    async save(at) {
      const found = images.find((image) =>
        image.segments.some(([from, to]) => at >= from && at + BLOCK_LEN <= to),
      );
      if (!found) fail('The settings block is not inside the app of this image.');
      file[found.end - 33] = espChecksum(file, found.segments);
      file.set(await sha256(file.subarray(found.start, found.end - 32)), found.end - 32);
      return file;
    },
  };
}

async function openEspImage(file, start) {
  const damaged = () => fail('The image is damaged: it is cut off or its checksum is wrong.');
  if (start + 24 > file.length || file[start] !== 0xe9) damaged();
  const view = viewOf(file);
  if (view.getUint16(start + 12, true) !== 9) fail('This is not an ESP32-S3 image.');
  if (file[start + 23] !== 1) fail('This ESP image has no SHA-256, unlike those of this project.');
  const segments = [];
  let at = start + 24;
  for (let index = 0; index < file[start + 1]; index++) {
    if (at + 8 > file.length) damaged();
    const to = at + 8 + view.getUint32(at + 4, true);
    if (to > file.length) damaged();
    segments.push([at + 8, to]);
    at = to;
  }
  // The checksum is the last byte of the 16 that follow the segments.
  const end = start + (Math.floor((at - start) / 16) + 1) * 16 + 32;
  if (end > file.length || file[end - 33] !== espChecksum(file, segments)) damaged();
  const hash = await sha256(file.subarray(start, end - 32));
  if (!hash.every((byte, index) => file[end - 32 + index] === byte)) damaged();
  return { start, end, segments };
}

function espChecksum(file, segments) {
  let sum = 0xef;
  for (const [from, to] of segments) {
    for (let at = from; at < to; at++) sum ^= file[at];
  }
  return sum;
}

async function sha256(bytes) {
  return new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
}

// nRF52840 UF2, as `cargo xtask build` writes it.

function openUf2(file) {
  const view = viewOf(file);
  const count = file.length / 512;
  const data = new Uint8Array(Number.isInteger(count) ? count * 256 : 0);
  const word = (at) => view.getUint32(at, true);
  const fits = (index) => {
    const at = index * 512;
    const header = [0x0a324655, 0x9e5d5157, 0x2000, word(12) + index * 256, 256, index, count];
    return (
      header.every((value, i) => word(at + i * 4) === value) &&
      word(at + 28) === 0xada52840 &&
      word(at + 508) === 0x0ab16f30
    );
  };
  for (let index = 0; index < count && data.length; index++) {
    if (!fits(index)) fail('The .uf2 file is damaged or not one of this project.');
    data.set(file.subarray(index * 512 + 32, index * 512 + 288), index * 256);
  }
  if (!data.length) fail('The .uf2 file is damaged: it is cut off.');
  return {
    data,
    save() {
      for (let index = 0; index < count; index++) {
        file.set(data.subarray(index * 256, index * 256 + 256), index * 512 + 32);
      }
      return file;
    },
  };
}

// nRF52840 over the air: a legacy DFU package of adafruit-nrfutil.

function openZip(file) {
  const entries = readZip(file);
  const refuse = () => fail('This .zip is not a DFU package as this project makes them.');
  const manifestEntry = entries.find((entry) => entry.name === 'manifest.json') ?? refuse();
  const manifestText = new TextDecoder().decode(manifestEntry.data);
  let manifest;
  try {
    manifest = JSON.parse(manifestText).manifest;
  } catch {
    refuse();
  }
  const app = manifest?.application;
  const bin = entries.find((entry) => entry.name === app?.bin_file);
  const dat = entries.find((entry) => entry.name === app?.dat_file);
  const field = /("firmware_crc16"\s*:\s*)\d+/g;
  if (
    entries.length !== 3 ||
    manifest.dfu_version !== 0.5 ||
    Object.keys(manifest).length !== 2 ||
    !bin ||
    !dat ||
    manifestText.match(field)?.length !== 1
  ) {
    refuse();
  }
  // The init packet: 8 bytes of versions, the SoftDevices and the CRC-16.
  const init = viewOf(dat.data);
  if (dat.data.length < 12 || dat.data.length !== 12 + 2 * init.getUint16(8, true)) refuse();
  const crcAt = dat.data.length - 2;
  const crc = crc16(bin.data);
  if (init.getUint16(crcAt, true) !== crc || app.init_packet_data?.firmware_crc16 !== crc) {
    fail('The image is damaged: the firmware does not match its CRC.');
  }
  return {
    data: bin.data,
    dat: dat.data,
    save() {
      const changed = crc16(bin.data);
      init.setUint16(crcAt, changed, true);
      manifestEntry.data = new TextEncoder().encode(manifestText.replace(field, `$1${changed}`));
      return writeZip(file, entries);
    },
  };
}

/** The firmware and init packet of a DFU `.zip`, as a bootloader takes them. */
export function readPackage(zip) {
  const { data, dat } = openZip(new Uint8Array(zip).slice());
  return { bin: data, dat };
}

/** The entries of a zip without compression, comments or extra fields. */
function readZip(file) {
  const damaged = () => fail('The .zip is damaged or not a DFU package as this project makes them.');
  const view = viewOf(file);
  const u16 = (at) => view.getUint16(at, true);
  const u32 = (at) => view.getUint32(at, true);
  const tail = file.length - 22;
  if (tail < 0 || u32(tail) !== 0x06054b50 || u16(tail + 20) !== 0) damaged();
  const entries = [];
  let local = 0;
  let central = u32(tail + 16);
  for (let index = 0; index < u16(tail + 10); index++) {
    if (central + 46 > tail || u32(central) !== 0x02014b50) damaged();
    const size = u32(central + 20);
    const nameLen = u16(central + 28);
    const start = local + 30 + nameLen;
    if (
      u16(central + 8) !== 0 || // flags
      u16(central + 10) !== 0 || // stored
      u32(central + 24) !== size ||
      u32(central + 30) !== 0 || // no extra field or comment
      u32(central + 42) !== local ||
      start + size > tail ||
      u32(local) !== 0x04034b50 ||
      u32(local + 14) !== u32(central + 16) ||
      u32(local + 18) !== size ||
      u16(local + 26) !== nameLen ||
      u16(local + 28) !== 0
    ) {
      damaged();
    }
    const data = file.slice(start, start + size);
    if (crc32(data) !== u32(central + 16)) damaged();
    entries.push({
      name: new TextDecoder().decode(file.subarray(local + 30, start)),
      local: file.slice(local, start),
      central: file.slice(central, central + 46 + nameLen),
      data,
    });
    local = start + size;
    central += 46 + nameLen;
  }
  if (local !== u32(tail + 16) || central !== tail) damaged();
  return entries;
}

function writeZip(file, entries) {
  const parts = [];
  let length = 0;
  const add = (bytes) => {
    parts.push(bytes);
    length += bytes.length;
  };
  const offsets = entries.map((entry) => {
    const offset = length;
    // CRC and both sizes: at 14 in the local header, at 16 in the central one.
    for (const [header, at] of [[entry.local, 14], [entry.central, 16]]) {
      const view = viewOf(header);
      view.setUint32(at, crc32(entry.data), true);
      view.setUint32(at + 4, entry.data.length, true);
      view.setUint32(at + 8, entry.data.length, true);
    }
    add(entry.local);
    add(entry.data);
    return offset;
  });
  const directory = length;
  entries.forEach((entry, index) => {
    viewOf(entry.central).setUint32(42, offsets[index], true);
    add(entry.central);
  });
  const tail = file.slice(file.length - 22);
  viewOf(tail).setUint32(16, directory, true);
  add(tail);
  const result = new Uint8Array(length);
  let at = 0;
  for (const part of parts) {
    result.set(part, at);
    at += part.length;
  }
  return result;
}

function viewOf(bytes) {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

/** zlib's CRC-32. */
function crc32(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return ~crc >>> 0;
}

/** CRC-16/CCITT-FALSE, as adafruit-nrfutil calculates it. */
export function crc16(bytes) {
  let crc = 0xffff;
  for (const byte of bytes) {
    crc ^= byte << 8;
    for (let bit = 0; bit < 8; bit++) crc = (crc << 1) ^ (crc & 0x8000 ? 0x1021 : 0);
    crc &= 0xffff;
  }
  return crc;
}

function fail(message) {
  throw new Error(message);
}

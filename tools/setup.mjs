// What the setup page does with the owner's answers, without any DOM code. The
// settings text has the format of repeater/src/app/settings_block.rs.

/** Lengths in bytes of UTF-8, as repeater/src/app/config.rs and regions.rs have them. */
export const LIMITS = {
  name: 31,
  ownerInfo: 119,
  // The firmware saves 64, but the official MeshCore app sends only 15 at login.
  password: 15,
  wifiSsid: 32,
  wifiPassMin: 8,
  wifiPassMax: 63,
  regionName: 30,
  regions: 32,
};

export const PROFILE_FILES = ['defaults.conf', 'new-repeater.conf', 'uk.conf'];

function parseProfile(text) {
  const entries = text
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'))
    .map((line) => [line.slice(0, line.indexOf('=')), line.slice(line.indexOf('=') + 1)]);
  return Object.fromEntries(entries);
}

/**
 * The settings of each country, from the texts of `profiles/`: what the United
 * Kingdom sets differently, with the value each country has for it.
 */
export function countries(profiles) {
  const defaults = parseProfile(profiles['defaults.conf']);
  const uk = parseProfile(profiles['uk.conf']);
  delete uk.version;
  const keys = [...new Set([...Object.keys(uk), 'radio.tx_power_dbm'])];
  const pick = (from) => Object.fromEntries(keys.map((key) => [key, from[key]]));
  const usual = parseProfile(profiles['new-repeater.conf']);
  delete usual.version;
  return {
    nl: { settings: pick(defaults), regions: usual },
    // As "Another country or mesh" in CONFIG.md: no regions, pass on everything.
    uk: { settings: pick({ ...defaults, ...uk }), regions: { 'region.*': 'true', 'region.default': '<null>' } },
  };
}

export function describeRadio(settings) {
  const mhz = settings['radio.frequency_hz'] / 1e6;
  const khz = settings['radio.bandwidth_hz'] / 1e3;
  return (
    `Radio: ${mhz} MHz, ${khz} kHz wide, spreading factor ${settings['radio.spreading_factor']}, ` +
    `coding rate 4/${settings['radio.coding_rate']}, ${settings['radio.tx_power_dbm']} dBm, ` +
    `sends at most ${settings['radio.duty_cycle_percent']}% of the time.`
  );
}

const bytes = (text) => new TextEncoder().encode(text).length;
const control = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/;

/** A value as the settings format has it, so that it stays on its own line. */
export function escapeValue(value) {
  return value.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/\r/g, '\\r');
}

const wholeNumber = (min, max) => (value) =>
  /^-?\d{1,10}$/.test(value) && Number(value) >= min && Number(value) <= max;

/** The `set` commands the page reads: the settings key and what it may hold. */
const SET = {
  tx: ['radio.tx_power_dbm', wholeNumber(-9, 22)],
  dutycycle: ['radio.duty_cycle_percent', wholeNumber(1, 100)],
  'advert.interval': ['advert.interval', wholeNumber(0, 0xffffffff)],
  'flood.advert.interval': ['flood.advert.interval', wholeNumber(0, 0xffffffff)],
  'flood.max.unscoped': ['flood.max.unscoped', wholeNumber(0, 63)],
  'flood.max.advert': ['flood.max.advert', wholeNumber(0, 63)],
  'path.hash.mode': ['path.hash.mode', wholeNumber(0, 2)],
  'multi.acks': ['multi.acks', wholeNumber(0, 1)],
  'loop.detect': ['loop.detect', (value) => ['off', 'minimal', 'moderate', 'strict'].includes(value)],
  'owner.info': ['owner.info', (value) => bytes(value) <= LIMITS.ownerInfo && !control.test(value)],
};

/** An ignored line as it may be shown: without the secret it may hold. */
function shown(line) {
  const secret = line.match(/^(.*?(?:password|passwd|\.pass\b|\.pwd|prv\.?key|private|secret|identity\.\w+))/i);
  if (secret) return `${secret[1]} (hidden)`;
  return line.replace(/[0-9a-f]{32,}/gi, '(hidden)');
}

/** A name as the firmware stores it, or `null` if it can't be one. */
function regionName(name) {
  const bare = name.replace(/^#/, '');
  // The characters of `is_name_char`; `default` and `capture` are settings.
  const fits =
    bytes(name) <= LIMITS.regionName &&
    /^(?:[-$#0-9]|[A-Z[\\\]^_`a-z{|}~]|[^\u0000-\u007f])+$/.test(name) &&
    !control.test(name);
  return fits && bare && bare !== 'default' && bare !== 'capture' ? bare : null;
}

/**
 * Reads pasted commands. `regions` holds the `region.` settings they give, or
 * `null` if they name none. With any `errors`, nothing of the paste may be used.
 */
export function parsePaste(text) {
  const errors = [];
  const ignored = [];
  const settings = {};
  const allowed = new Map();
  let wildcard;
  let standard;
  let capture;
  let put = false;
  let last = '';

  const lines = text.split(/\r\n|\r|\n/);
  lines.forEach((raw, index) => {
    const line = raw.trim();
    if (!line) return;
    const wrong = (why) => errors.push(`Line ${index + 1} (${shown(line).slice(0, 60)}): ${why}`);
    const [command, action, ...rest] = line.split(/\s+/);

    if (command === 'set' && Object.hasOwn(SET, action ?? '')) {
      const [key, fits] = SET[action];
      const value = line.replace(/^set\s+\S+\s*/, '');
      if (!value || !fits(value)) return wrong(`this is not a value for ${action}.`);
      settings[key] = value;
      return;
    }
    if (command !== 'region') {
      // The start of the word "region": the copy was cut off.
      if (command.length > 2 && 'region'.startsWith(command)) return wrong('this command is not complete.');
      ignored.push(shown(line).slice(0, 80));
      return;
    }

    if (/.region (put|remove|allowf|denyf|default|home|save)\b/.test(line)) {
      return wrong('two commands are on one line.');
    }
    last = action;
    const [argument, ...more] = rest;
    if (action === 'save' || action === 'home' || action === 'load' || action === 'list' || action === 'get') return;
    if (action === 'capture') {
      if (argument !== 'on' && argument !== 'off') return wrong('use on or off.');
      capture = argument === 'on';
      return;
    }
    if (!['put', 'remove', 'allowf', 'denyf', 'default'].includes(action)) {
      return wrong('this command is not complete or not known.');
    }
    if (!argument) return wrong('the name of the region is missing.');
    // `put` may name a parent, which the firmware does not use.
    if (more.length > (action === 'put' ? 1 : 0)) return wrong('there is too much on this line.');
    if (argument === '*' && (action === 'allowf' || action === 'denyf')) {
      wildcard = action === 'allowf';
      return;
    }
    if (action === 'default' && (argument === '<null>' || argument === '*')) {
      standard = '<null>';
      return;
    }
    const name = regionName(argument);
    if (!name) return wrong('this is not a name for a region.');
    if (action === 'put') {
      put = true;
      allowed.set(name, true);
    } else if (action === 'remove') {
      allowed.delete(name);
      if (standard === name) standard = '<null>';
    } else if (action === 'default') {
      // The region tools add every region first, so an unknown one is a cut-off name.
      if (put && !allowed.has(name)) return wrong('this region is not added above.');
      allowed.set(name, true);
      standard = name;
    } else {
      if (!allowed.has(name)) return wrong('this region is not added above.');
      allowed.set(name, action === 'allowf');
    }
  });

  if (allowed.size > LIMITS.regions) {
    errors.push(`There are ${allowed.size} regions. A repeater holds at most ${LIMITS.regions}.`);
  }
  if (allowed.get(standard) === false) errors.push(`Region ${standard} is the default and also turned off.`);

  let regions = null;
  if (allowed.size || wildcard !== undefined || standard !== undefined) {
    regions = {};
    if (wildcard !== undefined) regions['region.*'] = String(wildcard);
    for (const [name, flood] of allowed) regions[`region.${name}`] = String(flood);
    // After the regions, so that the firmware finds the exact name.
    regions['region.default'] = standard ?? '<null>';
  }
  if (capture !== undefined) settings['region.capture'] = String(capture);
  return { errors, ignored, settings, regions, unfinished: regions !== null && last !== 'save' };
}

/** The regions a repeater gets: the pasted ones, or those of its country. */
export function regionsFor(country, paste) {
  if (!paste.regions) return country.regions;
  return { 'region.*': country.regions['region.*'], ...paste.regions };
}

export function describeRegions(regions) {
  const names = Object.entries(regions)
    .filter(([key, value]) => value === 'true' && key !== 'region.*')
    .map(([key]) => key.slice('region.'.length));
  const everything = regions['region.*'] === 'true';
  let text;
  if (names.length === 0) {
    text = everything ? 'Passes on messages without a region.' : 'Passes on no messages of others.';
  } else {
    text = `Passes on messages for ${names.join(', ')}${everything ? ', and messages without a region' : ''}.`;
  }
  const standard = regions['region.default'];
  return standard && standard !== '<null>' ? `${text} Its own adverts go to ${standard}.` : text;
}

/** `answers` as settings text, or what is wrong per field. */
export function buildSettings(profiles, answers) {
  const country = countries(profiles)[answers.country];
  const errors = {};
  const values = {};

  const name = answers.name.trim();
  if (!name) errors.name = 'Give the repeater a name.';
  else if (/[[\]\\:,?*]/.test(name)) errors.name = 'A name may not hold [ ] \\ : , ? or *.';
  else if (control.test(name)) errors.name = 'A name must be one line.';
  else if (bytes(name) > LIMITS.name) errors.name = tooLong(name, LIMITS.name);
  values['node.name'] = name;

  const password = answers.password;
  if (!password) errors.password = 'Choose a password.';
  else if (password === 'meshcore') errors.password = 'Everyone knows "meshcore". Choose another password.';
  else if (password !== password.trim() || control.test(password)) {
    errors.password = 'A password may not start or end with a space.';
  } else if (bytes(password) > LIMITS.password) {
    errors.password = `${tooLong(password, LIMITS.password)} The MeshCore app sends no more.`;
  }
  if (password !== answers.password2) errors.password2 = 'The two passwords are not the same.';
  values['remote.password'] = password;

  const lat = answers.lat.trim().replace(',', '.');
  const lon = answers.lon.trim().replace(',', '.');
  if (lat || lon) {
    coordinate(lat, 90, 'lat', errors);
    coordinate(lon, 180, 'lon', errors);
    values['identity.lat'] = lat;
    values['identity.lon'] = lon;
  }

  const { wifiSsid = '', wifiPass = '' } = answers;
  if (wifiSsid || wifiPass) {
    if (!wifiSsid) errors.wifiSsid = 'Give the name of the Wi-Fi network too.';
    else if (wifiSsid !== wifiSsid.trim() || control.test(wifiSsid)) {
      errors.wifiSsid = 'A Wi-Fi name that starts or ends with a space does not work here.';
    } else if (bytes(wifiSsid) > LIMITS.wifiSsid) errors.wifiSsid = tooLong(wifiSsid, LIMITS.wifiSsid);
    const length = bytes(wifiPass);
    if (wifiPass !== wifiPass.trim() || control.test(wifiPass)) {
      errors.wifiPass = 'A Wi-Fi password that starts or ends with a space does not work here.';
    } else if (length && (length < LIMITS.wifiPassMin || length > LIMITS.wifiPassMax)) {
      errors.wifiPass = `A Wi-Fi password has ${LIMITS.wifiPassMin} to ${LIMITS.wifiPassMax} characters.`;
    }
    values['wifi.ssid'] = wifiSsid;
    values['wifi.pass'] = wifiPass;
  }

  const paste = parsePaste(answers.paste);
  if (paste.errors.length) errors.paste = paste.errors.join('\n');
  if (Object.keys(errors).length) return { errors, paste };

  const all = { version: '1', ...country.settings, ...paste.settings, ...values, ...regionsFor(country, paste) };
  const text = Object.entries(all)
    .map(([key, value]) => `${key}=${escapeValue(value)}\n`)
    .join('');
  return { errors, paste, text };
}

const tooLong = (value, limit) =>
  `This is too long: ${bytes(value)} of at most ${limit}. Letters with accents and emoji count for more than one.`;

function coordinate(value, limit, field, errors) {
  if (!/^[+-]?\d{1,3}(\.\d*)?$/.test(value) || Math.abs(Number(value)) > limit) {
    errors[field] = `Fill in a number from -${limit} to ${limit}, or leave both fields empty.`;
  }
}

/** What kind of image `file` is. Call after `readSettings` has accepted it. */
export function recognise(file, fileName) {
  const board = fileName.match(/heltec-v3|heltec-v4|heltec-wsl3|heltec-t096|rak4631|solar-p1|xiao-nrf52840/i);
  let kind;
  if (file[0] === 0xe9) {
    // A merged image has a partition table at 0x8000.
    const merged = file[0x8000] === 0xaa && file[0x8001] === 0x50;
    kind = merged
      ? { esp: true, suffix: '-merged', ext: 'bin', what: 'ESP32-S3 (Heltec), first install over USB' }
      : { esp: true, suffix: '-upgrade', ext: 'bin', what: 'ESP32-S3 (Heltec), update over Wi-Fi' };
  } else if (file[0] === 0x50) {
    kind = { esp: false, suffix: '-dfu-ota', ext: 'zip', what: 'nRF52840, update over USB or Bluetooth' };
  } else {
    kind = { esp: false, suffix: '', ext: 'uf2', what: 'nRF52840, install over USB' };
  }
  return { ...kind, board: board ? board[0].toLowerCase() : null };
}

/** A file name of safe characters only. */
export function downloadName(image, name) {
  const safe = name
    .normalize('NFKD')
    .replace(/\p{M}/gu, '')
    .replace(/[^A-Za-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  const board = image.board ?? (image.esp ? 'esp32s3' : 'nrf52840');
  return `mcrs-${board}-${safe || 'repeater'}${image.suffix}.${image.ext}`;
}

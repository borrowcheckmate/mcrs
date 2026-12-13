// The DOM side of setup.html.

import { fillSettings, readSettings } from './firmware-settings.mjs';
import { installPanel } from './install-ui.mjs';
import { BOARDS } from './install.mjs';
import { describePower } from './power.mjs';
import * as setup from './setup.mjs';

const $ = (id) => document.getElementById(id);
const form = $('form');
const offerInstall = installPanel(form);
const country = () => form.elements.country.value;
const device = () => form.elements.device?.value ?? '';
const TEXTS = [
  'name', 'password', 'password2', 'lat', 'lon', 'wifiSsid', 'wifiPass', 'paste', 'power', 'antenna',
  'owner', 'advert', 'floodAdvert', 'mqttHost', 'mqttIata', 'mqttUser', 'mqttPass',
];
const CHECKS = ['lowVoltage', 'rxAmplifier', 'telnet'];
/** The fields a device fills in that the owner changed by hand. */
const changed = new Set();
let profiles;
let image; // The chosen file: its bytes and what it is.
let unreadable = ''; // Why the chosen file could not be read.
let chosen = 0;
let url;

const show = (id, text) => { $(id).textContent = text; };

function setError(field, message = '') {
  show(`${field}-error`, message);
  $(field).setAttribute('aria-invalid', Boolean(message));
}

function forget() {
  $('done').hidden = true;
  if (url) URL.revokeObjectURL(url);
  url = undefined;
}

function listDevices() {
  const choices = Object.entries(setup.DEVICES).flatMap(([id, board]) =>
    (board.models ?? [board.name]).map((name) => [id, name]),
  );
  choices.sort(([, a], [, b]) => a.localeCompare(b));
  $('devices').replaceChildren(
    ...choices.map(([id, name], index) => {
      const label = Object.assign(document.createElement('label'), { className: 'choice' });
      const input = Object.assign(document.createElement('input'), { type: 'radio', name: 'device', value: id });
      // Where an error puts the focus.
      if (!index) input.id = 'device';
      label.append(input, ` ${name}`);
      return label;
    }),
  );
}

/** Fills in what belongs to the device and shows only what it has. */
function pickDevice() {
  for (const [field, value] of Object.entries(setup.defaultsFor(device(), changed))) {
    $(field)[typeof value === 'boolean' ? 'checked' : 'value'] = value;
  }
  const esp = Object.hasOwn(BOARDS, device());
  $('wifi').hidden = !esp;
  $('network').hidden = !esp;
  $('rx').hidden = !setup.DEVICES[device()]?.rxSwitch;
  setError('device');
  checkFile();
}

function checkFile() {
  if (!image) return setError('file', unreadable);
  const name = setup.DEVICES[device()]?.name;
  const wrong = name ? setup.wrongFile(image, device()) : null;
  setError('file', wrong ?? '');
  let board = image.board
    ? `Going by its name it is for a ${setup.DEVICES[image.board].name}.`
    : `The file name does not say which device it is for. Check yourself that it is for your ${name ?? 'device'}.`;
  if (wrong) board = '';
  const old = image.settings ? ' It already has settings. They will be replaced.' : '';
  show('file-note', `Recognised: ${image.what}. ${board}${old}`);
}

function preview() {
  const name = [...$('name').value.trim()];
  show('sign', (name.length > 22 ? `${name.slice(0, 21).join('')}…` : name.join('')) || 'Your repeater');
  const picked = setup.countries(profiles)[country()];
  show('radio-note', setup.describeRadio(picked.settings));
  const paste = setup.parsePaste($('paste').value);
  const wrong = paste.errors.length > 0;
  setError('paste', wrong ? `${paste.errors.join('\n')}\nNothing from this text is used. Correct it or empty the field.` : '');
  show('regions', wrong ? '' : setup.describeRegions(setup.regionsFor(picked, paste)));
  show('unfinished', !wrong && paste.unfinished ? "The text does not end with 'region save'. Check that you copied all of it." : '');
  // A filled field wins over the paste.
  const fields = { 'owner.info': 'owner', 'advert.interval': 'advert', 'flood.advert.interval': 'floodAdvert' };
  const also = Object.entries(paste.settings)
    .filter(([key]) => !(fields[key] && $(fields[key]).value.trim()))
    .map(([key, value]) => `${key} = ${value}`);
  show('also', !wrong && also.length ? `Also sets: ${also.join(', ')}.` : '');
  $('ignored').hidden = wrong || !paste.ignored.length;
  $('ignored').querySelector('ul').replaceChildren(
    ...paste.ignored.map((line) => Object.assign(document.createElement('li'), { textContent: line })),
  );
  const power = describePower(setup.DEVICES[device()], country(), {
    output: $('power').value,
    antenna: $('antenna').value,
    pasted: wrong ? undefined : paste.settings['radio.tx_power_dbm'],
  });
  show('power-note', power.note);
  show('radiated', power.radiated);
  show('over', power.warning);
  for (const [field, key] of [['advert', 'advert.interval'], ['floodAdvert', 'flood.advert.interval']]) {
    $(field).placeholder = paste.settings[key] ?? picked.settings[key] ?? profileDefault(key);
  }
}

const profileDefault = (key) =>
  profiles['defaults.conf'].split('\n').find((line) => line.startsWith(`${key}=`))?.slice(key.length + 1) ?? '';

async function choose() {
  const turn = ++chosen;
  const file = $('file').files[0];
  image = undefined;
  unreadable = '';
  setError('file');
  show('file-note', file ? 'Reading…' : '');
  if (!file) return;
  try {
    // Far larger than any firmware: don't read a film into memory.
    if (file.size > 32 * 1024 * 1024) throw new Error('This file is too big to be firmware.');
    const bytes = new Uint8Array(await file.arrayBuffer());
    const settings = await readSettings(bytes);
    if (turn !== chosen) return;
    image = { bytes, settings, ...setup.recognise(bytes, file.name) };
    checkFile();
  } catch (error) {
    if (turn !== chosen) return;
    show('file-note', '');
    unreadable = error.message;
    setError('file', unreadable);
  }
}

async function make(event) {
  event.preventDefault();
  forget();
  show('form-error', '');
  const answers = { country: country(), device: device() };
  for (const id of TEXTS) answers[id] = $(id).value;
  for (const id of CHECKS) answers[id] = $(id).checked;
  const { text, errors } = setup.buildSettings(profiles, answers);
  for (const id of [...TEXTS, 'device']) if (id !== 'paste') setError(id, errors[id]);
  preview();
  checkFile();
  if (!image) setError('file', unreadable || 'Choose the firmware file first.');
  const bad = form.querySelector('[aria-invalid=true]');
  if (bad) {
    show('form-error', 'Something is not right yet. Look at the red text above.');
    if ($('more').contains(bad)) $('more').open = true;
    bad.focus();
    return;
  }
  try {
    const filled = await fillSettings(image.bytes, text);
    const name = setup.downloadName(image, $('name').value);
    url = URL.createObjectURL(new Blob([filled], { type: 'application/octet-stream' }));
    Object.assign($('again'), { href: url, download: name });
    $('again').click();
    show('done-name', `File name: ${name}`);
    offerInstall({ ...image, bytes: filled }, name);
    $('done').hidden = false;
    $('done').focus();
  } catch (error) {
    show('form-error', error.message);
  }
}

try {
  const texts = await Promise.all(
    setup.PROFILE_FILES.map(async (name) => {
      const response = await fetch(new URL(`../profiles/${name}`, import.meta.url));
      if (!response.ok) throw new Error(`profiles/${name}: ${response.status}`);
      return [name, await response.text()];
    }),
  );
  profiles = Object.fromEntries(texts);
  listDevices();
  show(
    'lowVoltage-text',
    `Low-voltage protection: sleep below ${profileDefault('lowvoltage.sleep')} V and wake above ` +
      `${profileDefault('lowvoltage.wake')} V. Only for a board that runs on a battery, such as with a solar panel.`,
  );
  $('file').addEventListener('change', choose);
  form.addEventListener('input', (event) => {
    forget();
    show('form-error', '');
    if (event.target.name === 'device') pickDevice();
    else if (Object.hasOwn(setup.defaultsFor(device()), event.target.id)) changed.add(event.target.id);
    preview();
  });
  form.addEventListener('submit', make);
  pickDevice();
  preview();
  $('loading').hidden = true;
  form.hidden = false;
  // The browser may bring back the file after a reload.
  choose();
} catch (error) {
  show('loading', `The page could not load the settings of the countries (${error.message}). Serve the whole repository, not only the tools folder.`);
}

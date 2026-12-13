// node --test tools/switch.test.mjs

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { BOARDS, KINDS, NRF_BOARDS } from './install.mjs';
import { compareBackup, fileKind, sameValue } from './switch.mjs';

const backup = (values = {}) => ({
  format: 'meshcore-to-mcrs',
  version: 1,
  values: {
    'prv.key': 'a1'.repeat(64),
    'public.key': 'b2'.repeat(32),
    name: 'Dak',
    radio: '869.618,125,7,5',
    tx: '22',
    lat: '52.1',
    lon: '4.3',
    repeat: '1',
    'advert.interval': '120',
    ...values,
  },
  raw: {},
});

test('the file for a board is the one a first install takes', () => {
  for (const board of Object.keys(BOARDS)) assert.equal(fileKind(board), '-merged.bin');
  for (const board of Object.keys(NRF_BOARDS)) assert.equal(fileKind(board), '-dfu-ota.zip');
  for (const board of Object.keys(BOARDS)) assert.equal(fileKind(board), KINDS.esp[0]);
  for (const board of Object.keys(NRF_BOARDS)) assert.equal(fileKind(board), KINDS.nrf[0]);
  assert.equal(fileKind('heltec-v2'), null);
  assert.equal(fileKind(''), null);
});

test('number formats that are equal', () => {
  assert.ok(sameValue('radio', '869.618,125,7,5', '869.618000,125.000,7,5'));
  assert.ok(sameValue('lat', '52.1', '52.100000'));
  assert.ok(sameValue('tx', '22', '22.0'));
  assert.ok(sameValue('advert.interval', '120', '120.0'));
  assert.ok(!sameValue('radio', '869.618,125,7,5', '869.62,125,7,5'));
  assert.ok(!sameValue('lat', '52.1', '52.2'));
  assert.ok(!sameValue('name', 'Dak', 'Other'));
  assert.ok(sameValue('name', 'Dak', 'Dak'));
  assert.ok(sameValue('public.key', 'AB'.repeat(32), 'ab'.repeat(32)));
  assert.ok(sameValue('prv.key', 'CD'.repeat(64), 'cd'.repeat(64)));
});

test('the same identity and settings: nothing to apply', () => {
  const b = backup();
  const cmp = compareBackup(b, { ...b.values, radio: '869.618000,125.0000,7,5', lat: '52.1000000' });
  assert.equal(cmp.identity, 'same');
  assert.deepEqual(cmp.differing, []);
});

test('the same identity but differing settings are named', () => {
  const b = backup();
  const cmp = compareBackup(b, { ...b.values, name: 'Other', tx: '10', radio: '868.1,125,7,5' });
  assert.equal(cmp.identity, 'same');
  assert.deepEqual(cmp.differing.sort(), ['name', 'radio', 'tx']);
  // Names only: no value of the backup or the answers may end up in the result.
  assert.ok(!JSON.stringify(cmp).includes('Other'));
  assert.ok(!JSON.stringify(cmp).includes('Dak'));
});

test('a setting the repeater does not answer is not a difference', () => {
  const b = backup({ 'wifi.ssid': 'thuis', 'guest.password': 'geheim', af: '3' });
  const answers = { ...b.values };
  delete answers['wifi.ssid'];
  answers['guest.password'] = null;
  answers.af = null;
  const cmp = compareBackup(b, answers);
  assert.equal(cmp.identity, 'same');
  assert.deepEqual(cmp.differing, []);
  assert.ok(!JSON.stringify(cmp).includes('geheim'));
});

test('another identity', () => {
  const b = backup();
  const cmp = compareBackup(b, { ...b.values, 'public.key': 'c3'.repeat(32) });
  assert.equal(cmp.identity, 'other');
  const missing = compareBackup(b, { ...b.values, 'public.key': null });
  assert.equal(missing.identity, 'other');
});

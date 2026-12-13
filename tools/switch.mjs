// The parts of the migration page that need no DOM: which published file a
// board takes for a first install, and what a repeater's answers mean against
// a backup.

import { BOARDS, KINDS, NRF_BOARDS } from './install.mjs';

/**
 * The kind of published file a first install of `board` takes, or `null` for
 * an unknown board: the `-merged.bin` for an ESP32 board, the `-dfu-ota.zip`
 * for an nRF board.
 */
export function fileKind(board) {
  if (Object.hasOwn(BOARDS, board)) return KINDS.esp[0];
  if (Object.hasOwn(NRF_BOARDS, board)) return KINDS.nrf[0];
  return null;
}

// Values of these settings are numbers, so 869.618 and 869.618000 are the same.
const NUMERIC = ['tx', 'lat', 'lon', 'advert.interval', 'flood.advert.interval', 'dutycycle',
  'multi.acks', 'path.hash.mode', 'flood.max.unscoped', 'flood.max.advert'];

/** Whether `a` and `b` are the same value of the setting `key`. */
export function sameValue(key, a, b) {
  if (key === 'prv.key' || key === 'public.key') return a.toLowerCase() === b.toLowerCase();
  if (key === 'radio') {
    const x = a.split(',').map(Number),
      y = b.split(',').map(Number);
    return x.length === 4 && y.length === 4 && x.every((n, i) => Number.isFinite(n) && Math.abs(n -
      y[i]) < (i === 0 ? .0011 : i === 1 ? .1 : .001));
  }
  if (NUMERIC.includes(key)) return Number.isFinite(Number(a)) && Math.abs(Number(a) - Number(b)) <
    .0000011;
  return a === b;
}

/**
 * What the answers of a repeater mean against `backup`. `answers` maps each of
 * the backup's settings to what the repeater answered for it, or `null` when
 * it does not have that setting. Returns the identity, `same` or `other`, and
 * the names of the settings that differ. A setting the repeater does not answer
 * is not a difference: the new firmware may not have it. The result holds
 * names only, never values, so no secret can end up in a log.
 */
export function compareBackup(backup, answers) {
  const identity = sameValue('public.key', answers['public.key'] ?? '', backup.values['public.key']) ?
    'same' : 'other';
  const differing = Object.keys(backup.values).filter((key) => key !== 'public.key' && answers[key] !=
    null && !sameValue(key, String(answers[key]), backup.values[key]));
  return {
    identity,
    differing
  };
}

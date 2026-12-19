// Transmit power, without any DOM code: what leaves the board, what the radio
// chip has to send for it, and what the antenna radiates.

/** What the SX1262 sends, as `RadioConfig::validate` in crates/terp-repeater/src/app/config.rs. */
const CHIP_MIN_DBM = -9;
const CHIP_MAX_DBM = 22;

/** As the official firmware: 22 dBm leaving the board. */
export const DEFAULT_OUTPUT_DBM = 22;

/** The antenna of the Solar P1, per wiki.seeedstudio.com/meshtastic_solar_node. */
export const DEFAULT_ANTENNA_DBI = 2;

// 500 mW e.r.p. on 869.4 to 869.65 MHz. e.r.p. is counted from a dipole, which
// itself has 2.15 dBi. nl: BWBR0036378 (in force from 2025-07-01), bijlage 11,
// row H4. uk: Ofcom IR 2030 (published 2026-10-23), IR2030/1/19.
const COUNTRIES = { nl: 'the Netherlands', uk: 'the United Kingdom' };
const LIMIT_MW = 500;
const LIMIT_DBM = 10 * Math.log10(LIMIT_MW);
const DIPOLE_DBI = 2.15;

/**
 * The least and most that can be chosen to leave `board`. Behind an amplifier
 * the gain is only known where it is constant: up to 22 dBm out, which is what
 * the official board files give it for. Above that it gives less.
 */
export function outputRange(board) {
  const gain = board?.amplifierDb;
  return gain ? [gain, DEFAULT_OUTPUT_DBM] : [CHIP_MIN_DBM, CHIP_MAX_DBM];
}

/** `radio.tx_power_dbm` for `output` dBm leaving `board`. */
export function chipPower(board, output) {
  return output - (board?.amplifierDb ?? 0);
}

/** What leaves `board` when its chip sends `chip` dBm, or `null` if unknown. */
export function outputPower(board, chip) {
  const output = chip + (board?.amplifierDb ?? 0);
  const [least, most] = outputRange(board);
  return output >= least && output <= most ? output : null;
}

/**
 * What the page says about the power: `note` about the board, `radiated` and,
 * above the limit of `country`, `warning`. `output` is what was typed, `pasted`
 * a `set tx` that wins over it.
 */
export function describePower(board, country, { output, antenna, pasted }) {
  if (!board) return { note: 'Choose your device first.', radiated: '', warning: '' };
  const [least, most] = outputRange(board);
  const gain = board.amplifierDb;
  let note = gain
    ? `This board has an amplifier that adds about ${gain} dB (sources differ by about 1 dB, and it has not ` +
      `been measured here). The page offers ${least} to ${most} dBm, where that is known.`
    : `From ${least} to ${most} dBm. The official MeshCore firmware uses ${DEFAULT_OUTPUT_DBM}.`;

  let leaves = /^-?\d+$/.test(output.trim()) ? Number(output) : null;
  if (leaves !== null && (leaves < least || leaves > most)) leaves = null;
  if (pasted !== undefined) {
    leaves = outputPower(board, Number(pasted));
    note += ` The pasted text sets the radio chip to ${pasted} dBm, which wins over this field.`;
    if (leaves === null) {
      return {
        note,
        radiated: '',
        warning: `At that value this page does not know what leaves the board. Check the limit yourself, or remove 'set tx'.`,
      };
    }
  } else if (leaves !== null && gain) {
    note += ` The radio chip is set to ${chipPower(board, leaves)} dBm.`;
  }

  const dbi = Number(antenna.trim().replace(',', '.') || NaN);
  if (leaves === null || Number.isNaN(dbi)) return { note, radiated: '', warning: '' };
  const erp = leaves + dbi - DIPOLE_DBI;
  const radiated =
    `Radiated: ${erp.toFixed(1)} dBm e.r.p. (${leaves} dBm out of the board, plus the antenna, counted from a ` +
    `simple dipole antenna). The limit in ${COUNTRIES[country]} is ${LIMIT_DBM.toFixed(0)} dBm (${LIMIT_MW} mW).`;
  if (erp <= LIMIT_DBM) return { note, radiated, warning: '' };
  const allowed = Math.floor(LIMIT_DBM + DIPOLE_DBI - dbi);
  const advice =
    allowed >= least ? `Set the power to ${Math.min(allowed, most)} dBm or less.` : 'Use an antenna with less gain.';
  return { note, radiated, warning: `This is above the limit of ${COUNTRIES[country]}. ${advice}` };
}

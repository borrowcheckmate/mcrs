// The part of the setup page below a finished file: installing it over USB, or
// how to do it by hand.

import { BOARDS, enterUpdateMode, install, installNrf, NRF_BOARDS, refuse } from './install.mjs';
import { updateOverWifi } from './wifi-update.mjs';

const STEPS = {
  connect: 'Connecting to the board…',
  erase: 'Preparing the board. Leave the cable in and this page open.',
  write: 'Writing. Leave the cable in and this page open.',
  verify: 'Checking what was written…',
  restart: 'Restarting the board…',
};

const WIFI_STEPS = {
  status: 'Asking the repeater which firmware it runs…',
  firmware: '',
  upload: 'Sending the file over Wi-Fi… Keep this page open.',
  reboot: 'Asking the repeater to restart…',
  done: 'The file was sent. The repeater restarts with the new firmware.',
};

// Downloaded only when someone installs.
const load = () => import('./vendor/esptool-js/bundle.js');

const $ = (id) => document.getElementById(id);
const stay = (event) => event.preventDefault();

/** `locked` can't be used while writing. Returns what shows a new file. */
export function installPanel(locked) {
  let image; // The file that was made: its bytes and what it is.

  function status(text, percent = '') {
    // Only on a change, so that a screen reader says each step once.
    if ($('usb-status').textContent !== text) $('usb-status').textContent = text;
    $('usb-percent').textContent = percent;
  }

  function onProgress(step, part) {
    $('usb-bar').hidden = step !== 'write';
    if (step === 'write') $('usb-bar').value = part;
    status(STEPS[step], step === 'write' ? `${Math.floor(part * 100)}%` : '');
  }

  /** Runs `action` with the page locked, and shows what went wrong. */
  async function run(action) {
    $('usb-error').textContent = '';
    $('usb-next').hidden = true;
    status('');
    const controls = [locked, $('usb-confirm'), $('usb-touch'), $('usb-install')];
    for (const control of controls) control.inert = true;
    window.addEventListener('beforeunload', stay);
    try {
      await action();
    } catch (error) {
      status('');
      $('usb-error').textContent = error.message;
      $('usb-install').textContent = 'Try again';
    } finally {
      $('usb-bar').hidden = true;
      $('usb-percent').textContent = '';
      for (const control of controls) control.inert = false;
      window.removeEventListener('beforeunload', stay);
    }
  }

  async function start() {
    if (!$('usb-confirm').checked) {
      $('usb-error').textContent = 'First check which board is connected and tick the box.';
      $('usb-confirm').focus();
      return;
    }
    await run(async () => {
      const serial = navigator.serial;
      if (image.esp) {
        const { restarted } = await install({ serial, load, image, onProgress });
        status(
          `Installed, and checked against the file. ${restarted ? 'The page restarted the board; if nothing happens, press RST once.' : 'Press RST once to start the board.'}`,
        );
      } else {
        await installNrf({ serial, image, onProgress });
        status('Installed: the board took the file and restarted with it.');
      }
      $('usb-next').hidden = false;
      $('usb-install').textContent = 'Install on another board';
      $('usb-confirm').checked = false;
    });
  }

  $('usb-install').addEventListener('click', start);
  $('usb-touch').addEventListener('click', () =>
    run(async () => {
      await enterUpdateMode({ serial: navigator.serial, image });
      status('Asked the board to restart into update mode. Now click Install over USB and choose its new port.');
    }),
  );

  return (made, fileName) => {
    image = made;
    const uf2 = made.ext === 'uf2';
    const reason = uf2 ? null : refuse(made);
    const supported = 'serial' in navigator;
    $('usb').hidden = uf2;
    $('uf2').hidden = !uf2;
    $('uf2-name').textContent = fileName;
    const button = made.board === 'solar-p1' ? 'RST button (not the power button)' : 'reset button';
    for (const name of document.querySelectorAll('.reset-name')) name.textContent = button;

    $('usb-why').textContent = reason ?? '';
    $('usb-browser').hidden = Boolean(reason) || supported;
    $('usb-go').hidden = Boolean(reason) || !supported;
    $('usb-esp').hidden = !made.esp;
    $('usb-nrf').hidden = made.esp;
    $('usb-mode').hidden = made.esp;
    $('ble').hidden = made.ext !== 'zip';
    $('usb-board').textContent = (made.esp ? BOARDS : NRF_BOARDS)[made.board]?.name ?? '';
    $('usb-confirm').checked = false;
    $('usb-install').textContent = 'Install over USB';
    $('usb-next').hidden = true;
    $('usb-error').textContent = '';
    status('');
  };
}

/**
 * The "Update over Wi-Fi" part below a finished `-upgrade.bin` file: one button
 * that sends the file to the repeater's own update page. `locked` can't be used
 * while it is sent. Returns what shows the part for a new file.
 */
export function wifiPanel(locked) {
  let file; // The file that was made: its bytes.

  function status(text) {
    // Only on a change, so that a screen reader says each step once.
    if ($('wifi-status').textContent !== text) $('wifi-status').textContent = text;
  }

  /** Runs `action` with the page locked, and shows what went wrong. */
  async function run(action) {
    $('wifi-error').textContent = '';
    status('');
    const controls = [locked, $('wifi-send')];
    for (const control of controls) control.inert = true;
    window.addEventListener('beforeunload', stay);
    try {
      await action();
    } catch (error) {
      status('');
      $('wifi-error').textContent = error.message;
      $('wifi-send').textContent = 'Try again';
    } finally {
      for (const control of controls) control.inert = false;
      window.removeEventListener('beforeunload', stay);
    }
  }

  $('wifi-send').addEventListener('click', () =>
    run(async () => {
      await updateOverWifi({
        fetch,
        address: $('wifi-addr').value,
        file,
        onStep: (step, detail) => status(`${WIFI_STEPS[step]} ${detail ?? ''}`.trim()),
      });
    }),
  );

  return (made) => {
    file = made.bytes;
    $('wifi-update').hidden = !(made.esp && made.suffix === '-upgrade');
    $('wifi-addr').value = '';
    $('wifi-error').textContent = '';
    $('wifi-send').textContent = 'Send the file over Wi-Fi';
    status('');
  };
}

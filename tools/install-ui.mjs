// The part of the setup page below a finished file: installing it over USB, or
// how to do it by hand.

import { install, BOARDS, refuse } from './install.mjs';

const STEPS = {
  connect: 'Connecting to the board…',
  write: 'Writing. Leave the cable in and this page open.',
  verify: 'Checking what was written…',
  restart: 'Restarting the board…',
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

  async function start() {
    $('usb-error').textContent = '';
    status('');
    if (!$('usb-confirm').checked) {
      $('usb-error').textContent = 'First check which board is connected and tick the box.';
      $('usb-confirm').focus();
      return;
    }
    const controls = [locked, $('usb-confirm'), $('usb-install')];
    for (const control of controls) control.inert = true;
    window.addEventListener('beforeunload', stay);
    try {
      const { restarted } = await install({ serial: navigator.serial, load, image, onProgress });
      status(
        `Installed, and checked against the file. ${restarted ? 'The page restarted the board; if nothing happens, press RST once.' : 'Press RST once to start the board.'}`,
      );
      $('usb-next').hidden = false;
      $('usb-install').textContent = 'Install on another board';
      $('usb-confirm').checked = false;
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

  $('usb-install').addEventListener('click', start);

  return (made, fileName) => {
    image = made;
    const usb = made.esp && made.suffix === '-merged';
    $('usb').hidden = !made.esp;
    $('uf2').hidden = made.ext !== 'uf2';
    $('ble').hidden = made.ext !== 'zip';
    $('uf2-name').textContent = fileName;
    $('uf2-button').textContent = made.board === 'solar-p1' ? 'RST button (not the power button)' : 'reset button';

    const reason = made.esp ? refuse(made) : null;
    const supported = 'serial' in navigator;
    $('usb-why').textContent = reason ?? '';
    $('usb-browser').hidden = !usb || Boolean(reason) || supported;
    $('usb-go').hidden = Boolean(reason) || !supported;
    $('usb-board').textContent = BOARDS[made.board]?.name ?? '';
    $('usb-confirm').checked = false;
    $('usb-install').textContent = 'Install over USB';
    $('usb-next').hidden = true;
    $('usb-error').textContent = '';
    status('');
  };
}

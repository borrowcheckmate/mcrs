// The steps of sending a finished file to a repeater over Wi-Fi, without any
// DOM code: `fetch` is passed in, so that Node can test the steps.

export const MESSAGES = {
  address:
    'Fill in only the address of the repeater, such as 192.168.4.1: an IPv4 address, ' +
    'with http:// and a port around it if you like.',
  'not-private':
    'This address is not in a private network (10…, 172.16… to 172.31…, 192.168… or 169.254…), ' +
    'so the file is not sent there. The file holds your password and Wi-Fi secrets.',
  'status-lost':
    'Could not reach the repeater there. This works in Chrome or Edge on a computer, and you have ' +
    'to choose "Allow" when the browser asks. An older version does not let ' +
    'this website in. The way that always works: download the file and upload it on the ' +
    "repeater's own page at that address.",
  'status-failed': 'The repeater answered an error to the status request. Check the address.',
  'not-mcrs': 'That answer is not from a Terp update page. Check the address.',
  'upload-lost':
    'The connection broke off while the file was being sent. The old firmware still runs on the ' +
    'repeater. Try again, and keep this page open.',
  'upload-failed': 'The repeater did not take the file.',
  'reboot-lost':
    'The repeater has the file. It may be restarting already, as the connection broke off. ' +
    'If it is not, restart it to start the new firmware.',
  'reboot-failed': 'The repeater has the file but did not restart. Restart it to start the new firmware.',
};

// The board takes one connection at a time, and needs a moment to end the last one.
const PAUSE_MS = 1000;

export class WifiUpdateError extends Error {
  constructor(kind, message = MESSAGES[kind], cause) {
    super(message, { cause });
    this.kind = kind;
  }
}

/**
 * The address of the repeater as `http://…`. Only an IPv4 address in a private
 * network is taken, optionally with `http://` in front, a port after and a
 * slash at the end, as `ota start` prints it: the file holds the password and
 * the Wi-Fi secrets, so it may never go to a public server.
 */
export function boardAddress(text) {
  let rest = String(text).trim();
  if (/^http:\/\//i.test(rest)) rest = rest.slice('http://'.length);
  if (rest.endsWith('/')) rest = rest.slice(0, -1);
  const found = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?::(\d{1,5}))?$/.exec(rest);
  if (!found) throw new WifiUpdateError('address');
  const octets = found.slice(1, 5).map(Number);
  if (octets.some((octet) => octet > 255)) throw new WifiUpdateError('address');
  const port = found[5] === undefined ? null : Number(found[5]);
  if (port !== null && port > 65535) throw new WifiUpdateError('address');
  if (!isPrivate(octets)) throw new WifiUpdateError('not-private');
  return `http://${octets.join('.')}${port === null ? '' : `:${port}`}`;
}

/** Whether the first two octets are in one of the private ranges. */
function isPrivate([first, second]) {
  return (
    first === 10 ||
    (first === 172 && second >= 16 && second <= 31) ||
    (first === 192 && second === 168) ||
    (first === 169 && second === 254)
  );
}

/**
 * Sends `file` to the repeater at `address`, and restarts it only after the
 * upload was accepted. `fetch` is the page's fetch, `onStep(step, detail)`
 * shows where it is. Returns the first line of the repeater's status, which
 * says what firmware it runs.
 *
 * Chrome and Edge from version 142 let a page reach a device on the local
 * network after the owner allows it, with `targetAddressSpace: 'local'`;
 * other browsers refuse the request here.
 */
export async function updateOverWifi({ fetch, address, file, onStep = () => {}, pause = PAUSE_MS }) {
  const base = boardAddress(address);
  // No redirects: they could take the file, with its secrets, to another server.
  const ask = (path, init = {}) => fetch(`${base}${path}`, { targetAddressSpace: 'local', redirect: 'error', ...init });

  const wait = () => new Promise((resolve) => setTimeout(resolve, pause));

  onStep('status');
  let response;
  let text;
  try {
    response = await ask('/status');
    if (!response.ok) throw new WifiUpdateError('status-failed');
    text = await response.text();
  } catch (error) {
    if (error instanceof WifiUpdateError) throw error;
    throw new WifiUpdateError('status-lost', undefined, error);
  }
  const line = text.split('\n', 1)[0] ?? '';
  // MCRS is the name of versions before Terp.
  if (!/^Current firmware: (Terp|MCRS) /.test(line)) {
    throw new WifiUpdateError('not-mcrs', `${MESSAGES['not-mcrs']} It answered: ${line.slice(0, 80)}`);
  }
  onStep('firmware', `The repeater runs ${line.slice('Current firmware: '.length)}.`);

  onStep('upload');
  await wait();
  let uploadText;
  try {
    response = await ask('/update', {
      method: 'POST',
      // No content type: with one, the browser first asks for permission in a
      // request of its own, with no pause before the file.
      body: file,
    });
    uploadText = await response.text();
  } catch (error) {
    throw new WifiUpdateError('upload-lost', undefined, error);
  }
  if (!response.ok) {
    // The board's own words say why, such as an invalid image. No restart.
    throw new WifiUpdateError('upload-failed', `${MESSAGES['upload-failed']} ${uploadText.trim()}`);
  }

  onStep('reboot');
  await wait();
  let rebootText;
  try {
    response = await ask('/reboot', { method: 'POST' });
    rebootText = await response.text();
  } catch (error) {
    throw new WifiUpdateError('reboot-lost', undefined, error);
  }
  if (!response.ok) {
    throw new WifiUpdateError('reboot-failed', `${MESSAGES['reboot-failed']} ${rebootText.trim()}`);
  }

  onStep('done');
  return line;
}

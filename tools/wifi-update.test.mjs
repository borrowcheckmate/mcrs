import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MESSAGES, WifiUpdateError, boardAddress, updateOverWifi } from './wifi-update.mjs';

const STATUS =
  'Current firmware: MCRS 0.3.2\nSelected for next boot: ota_0\nNext upload partition: ota_1\nUpload capacity: 3211264 bytes\n';

/**
 * A fetch that answers by path and records the asks. `fail` names the path
 * whose request throws, as a connection that breaks off does.
 */
function web({ status = STATUS, statusOk = true, update = 'OK - wrote 5000 bytes; reboot to apply\n', updateOk = true, reboot = 'Rebooting.\n', rebootOk = true, fail } = {}) {
  const asked = [];
  const fetch = async (url, init = {}) => {
    const path = new URL(url).pathname;
    asked.push({ url: String(url), path, method: init.method ?? 'GET', init });
    if (fail === path) throw new TypeError('Failed to fetch');
    if (path === '/status') {
      return { ok: statusOk, status: statusOk ? 200 : 500, text: async () => status };
    }
    if (path === '/update') {
      return { ok: updateOk, status: updateOk ? 200 : 400, text: async () => update };
    }
    if (path === '/reboot') {
      return { ok: rebootOk, status: rebootOk ? 200 : 400, text: async () => reboot };
    }
    throw new Error(`unexpected ${path}`);
  };
  return { fetch, asked };
}

const file = new Uint8Array([0xe9, 1, 2, 3, 4]);

test('the steps, in order, to the normalized address', async () => {
  const { fetch, asked } = web();
  const steps = [];
  const line = await updateOverWifi({
    pause: 0,
    fetch,
    address: 'http://192.168.4.1:8080/',
    file,
    onStep: (step, detail) => steps.push([step, detail]),
  });
  assert.deepEqual(
    asked.map(({ url, path, method }) => [url, path, method]),
    [
      ['http://192.168.4.1:8080/status', '/status', 'GET'],
      ['http://192.168.4.1:8080/update', '/update', 'POST'],
      ['http://192.168.4.1:8080/reboot', '/reboot', 'POST'],
    ],
  );
  for (const { init } of asked) {
    assert.equal(init.targetAddressSpace, 'local');
    assert.equal(init.redirect, 'error');
  }
  assert.equal(asked[1].init.body, file);
  assert.equal(asked[1].init.headers, undefined, 'a content type makes the browser send a preflight');
  assert.equal(line, 'Current firmware: MCRS 0.3.2');
  assert.deepEqual(steps, [
    ['status', undefined],
    ['firmware', 'The repeater runs MCRS 0.3.2.'],
    ['upload', undefined],
    ['reboot', undefined],
    ['done', undefined],
  ]);
});

test('a board with the new name is updated too', async () => {
  const { fetch, asked } = web({ status: STATUS.replace('MCRS', 'Terp') });
  const line = await updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file, onStep: () => {} });
  assert.equal(line, 'Current firmware: Terp 0.3.2');
  assert.equal(asked.length, 3);
});

test('private addresses are taken, with http://, a port and a slash', () => {
  assert.equal(boardAddress('192.168.4.1'), 'http://192.168.4.1');
  assert.equal(boardAddress('http://192.168.4.1'), 'http://192.168.4.1');
  assert.equal(boardAddress('HTTP://192.168.4.1:8080/'), 'http://192.168.4.1:8080');
  assert.equal(boardAddress(' 10.0.0.1 '), 'http://10.0.0.1');
  assert.equal(boardAddress('172.16.0.1'), 'http://172.16.0.1');
  assert.equal(boardAddress('172.31.255.254:80'), 'http://172.31.255.254:80');
  assert.equal(boardAddress('192.168.10.20'), 'http://192.168.10.20');
  assert.equal(boardAddress('169.254.1.1'), 'http://169.254.1.1');
});

test('an address that is not private is refused before anything is sent', async () => {
  for (const address of [
    '8.8.8.8',
    '1.1.1.1',
    '127.0.0.1',
    '172.15.0.1',
    '172.32.0.1',
    '192.169.0.1',
    '11.0.0.1',
    '0.0.0.0',
    '256.1.1.1',
    '192.168.4',
    '192.168.4.1.5',
    'example.org',
    '192.168.4.1.example.org',
    'https://192.168.4.1',
    'http://',
    '',
    '192.168.4.1:99999',
    '192.168.4.1:abc',
  ]) {
    const { fetch, asked } = web();
    await assert.rejects(
      updateOverWifi({ pause: 0, fetch, address, file }),
      (error) => {
        assert.ok(error instanceof WifiUpdateError, `${address}: ${error}`);
        assert.ok(['address', 'not-private'].includes(error.kind), `${address}: ${error.kind}`);
        return true;
      },
      address,
    );
    assert.deepEqual(asked, [], address);
  }
});

test('a public address never gets the file, and says why', async () => {
  const { fetch, asked } = web();
  await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '8.8.8.8', file }), (error) => {
    assert.equal(error.kind, 'not-private');
    assert.match(error.message, /not in a private network/);
    assert.match(error.message, /password/);
    return true;
  });
  assert.deepEqual(asked, []);
});

test('a server that is not a Terp update page is refused, and nothing is sent', async () => {
  const { fetch, asked } = web({ status: '<html><body>Some router</body></html>\n' });
  await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file }), (error) => {
    assert.equal(error.kind, 'not-mcrs');
    assert.match(error.message, /not from a Terp update page/);
    assert.match(error.message, /Some router/);
    return true;
  });
  assert.deepEqual(asked.map(({ path }) => path), ['/status']);
});

test('an error answer of the board is shown, and the board is not restarted', async () => {
  const { fetch, asked } = web({ update: 'Error - invalid image\n', updateOk: false });
  await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file }), (error) => {
    assert.equal(error.kind, 'upload-failed');
    assert.match(error.message, /Error - invalid image/);
    return true;
  });
  assert.deepEqual(asked.map(({ path }) => path), ['/status', '/update']);
});

test('a connection that breaks off during the upload changes nothing', async () => {
  const { fetch, asked } = web({ fail: '/update' });
  await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file }), (error) => {
    assert.equal(error.kind, 'upload-lost');
    assert.match(error.message, /broke off/);
    return true;
  });
  assert.deepEqual(asked.map(({ path }) => path), ['/status', '/update']);
});

test('no restart when the upload failed, also when the status request fails', async () => {
  for (const fail of ['/status', '/update']) {
    const { fetch, asked } = web({ fail });
    await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file }), WifiUpdateError);
    assert.ok(!asked.some(({ path }) => path === '/reboot'), fail);
  }
});

test('a repeater that can not be reached says what works instead', async () => {
  const { fetch, asked } = web({ fail: '/status' });
  await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file }), (error) => {
    assert.equal(error.kind, 'status-lost');
    assert.equal(error.message, MESSAGES['status-lost']);
    assert.match(error.message, /Chrome or Edge/);
    assert.match(error.message, /Allow/);
    assert.match(error.message, /older version/);
    assert.match(error.message, /repeater's own page/);
    return true;
  });
  assert.deepEqual(asked.map(({ path }) => path), ['/status']);
});

test('the file was sent, but the restart failed', async () => {
  const { fetch, asked } = web({ reboot: 'Error\n', rebootOk: false });
  await assert.rejects(updateOverWifi({ pause: 0, fetch, address: '192.168.4.1', file }), (error) => {
    assert.equal(error.kind, 'reboot-failed');
    assert.match(error.message, /has the file/);
    return true;
  });
  assert.deepEqual(asked.map(({ path }) => path), ['/status', '/update', '/reboot']);
});

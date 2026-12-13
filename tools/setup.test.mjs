// node --test tools/setup.test.mjs
//
// The settings texts in repeater/tests/setup-page/ are what the module makes of
// the answers below. repeater/tests/setup_page.rs gives them to the firmware.

import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { describe, test } from 'node:test';

import * as setup from './setup.mjs';

const { buildSettings, countries, parsePaste, LIMITS } = setup;

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const profiles = Object.fromEntries(setup.PROFILE_FILES.map((name) => [name, read(`../profiles/${name}`)]));

const answers = (more) => ({
  country: 'nl',
  name: 'Dak',
  password: 'geheim123',
  password2: 'geheim123',
  lat: '',
  lon: '',
  paste: '',
  ...more,
});
const build = (more) => buildSettings(profiles, answers(more));
const lines = (more) => build(more).text.split('\n');

// As https://meshcore.envoyage.io/regions/ writes them.
const envoyage = `region put eu
region put nl
region put nl-ut nl
region put nl-utc nl
region put nl-ut-utc nl-ut
region allowf eu
region allowf nl
region allowf nl-ut
region allowf nl-utc
region allowf nl-ut-utc
region default nl-ut
region home nl-ut-utc
region save`;

// As https://dashboard-elburg.f3dp.nl/region-configurator/ writes them.
const elburg = `region put eu
region put nl
region put europe
region put nl-oost nl
region put nl-ge nl
region put nl-ge-elb nl-ge

region allowf eu
region allowf nl
region allowf europe
region allowf nl-oost
region allowf nl-ge
region allowf nl-ge-elb

region default nl-ge
region home nl-ge-elb
region save`;

const fixtures = {
  nl: answers(),
  'nl-pasted': answers({
    name: 'Dak #2 = Ω',
    password: 'a=b #c \\n',
    password2: 'a=b #c \\n',
    lat: '52,09',
    lon: '5.12',
    wifiSsid: 'Thuis \\ net=1 #',
    wifiPass: 'wachtwoord #=\\',
    paste: `${envoyage}\nset tx 20\nset owner.info Post|Utrecht\nset advert.interval 180\nset loop.detect moderate`,
  }),
  uk: answers({ country: 'uk' }),
};

describe('the firmware gets what the page makes', () => {
  for (const [name, given] of Object.entries(fixtures)) {
    test(name, () => {
      const path = `../repeater/tests/setup-page/${name}.conf`;
      const { text } = buildSettings(profiles, given);
      if (process.env.UPDATE) writeFileSync(new URL(path, import.meta.url), text);
      assert.equal(text, read(path), 'run with UPDATE=1 and check the difference');
    });
  }
});

describe('countries come from profiles/', () => {
  const profile = (name) =>
    profiles[name].split('\n').filter((line) => line && !line.startsWith('#') && line !== 'version=1');

  test('the United Kingdom has every line of uk.conf', () => {
    const text = lines({ country: 'uk' });
    for (const line of profile('uk.conf')) assert.ok(text.includes(line), line);
    assert.ok(text.includes('region.*=true'));
    assert.ok(!text.some((line) => line.startsWith('region.nl')));
  });

  test('the Netherlands has the defaults for what the United Kingdom sets', () => {
    const text = lines();
    for (const key of Object.keys(countries(profiles).uk.settings)) {
      const usual = profile('defaults.conf').find((line) => line.startsWith(`${key}=`));
      assert.ok(usual && text.includes(usual), key);
    }
    for (const line of profile('new-repeater.conf')) assert.ok(text.includes(line), line);
  });

  test('a changed profile changes the page', () => {
    const changed = { ...profiles, 'uk.conf': `${profiles['uk.conf']}tier=3\n` };
    assert.equal(countries(changed).uk.settings.tier, '3');
    assert.equal(countries(changed).nl.settings.tier, '0');
  });

  test('the radio line', () => {
    assert.match(setup.describeRadio(countries(profiles).nl.settings), /869\.618 MHz, 62\.5 kHz.*factor 7.*4\/5/);
    assert.match(setup.describeRadio(countries(profiles).uk.settings), /factor 8, coding rate 4\/8/);
  });
});

describe('a value stays on its own line', () => {
  test('escaping', () => {
    assert.equal(setup.escapeValue('a\nradio.tx_power_dbm=22\r\\'), 'a\\nradio.tx_power_dbm=22\\r\\\\');
  });

  test('a name with a newline is refused', () => {
    assert.ok(build({ name: 'a\nrepeat=off' }).errors.name);
    assert.ok(build({ password: 'a\nb', password2: 'a\nb' }).errors.password);
    assert.ok(build({ wifiSsid: 'a\nrepeat=off' }).errors.wifiSsid);
  });

  test('= and # add no setting', () => {
    const plain = lines();
    const odd = lines({ name: '#=repeat=off', password: '# x=y', password2: '# x=y' });
    assert.equal(odd.length, plain.length);
    assert.ok(odd.includes('node.name=#=repeat=off'));
    assert.ok(odd.includes('remote.password=# x=y'));
  });
});

describe('answers', () => {
  test('a password is required, twice, and not the default', () => {
    assert.ok(build({ password: '', password2: '' }).errors.password);
    assert.ok(build({ password: 'meshcore', password2: 'meshcore' }).errors.password);
    assert.ok(build({ password2: 'other' }).errors.password2);
    assert.ok(build({ password: ' x', password2: ' x' }).errors.password);
    assert.equal(build({ password2: 'other' }).text, undefined);
  });

  test('lengths are those of the firmware, in bytes', () => {
    const config = read('../repeater/src/app/config.rs') + read('../repeater/src/app/regions.rs');
    const constant = (name) => Number(config.match(new RegExp(`const ${name}: usize = (\\d+);`))[1]);
    assert.equal(LIMITS.name, constant('MAX_NODE_NAME_LEN'));
    assert.equal(LIMITS.ownerInfo, constant('MAX_OWNER_INFO_LEN'));
    assert.equal(LIMITS.wifiSsid, constant('MAX_WIFI_SSID_LEN'));
    assert.equal(LIMITS.wifiPassMin, constant('MIN_WIFI_PASSWORD_LEN'));
    assert.equal(LIMITS.wifiPassMax, constant('MAX_WIFI_PASSWORD_LEN'));
    assert.equal(LIMITS.regionName, constant('MAX_REGION_NAME_LEN'));
    assert.equal(LIMITS.regions, constant('MAX_REGIONS'));
    assert.ok(LIMITS.password <= constant('MAX_REMOTE_PASSWORD_LEN'));

    const twice = (password) => ({ password, password2: password });
    for (const [field, limit, more] of [
      ['name', LIMITS.name, (name) => ({ name })],
      ['password', LIMITS.password, twice],
      ['wifiSsid', LIMITS.wifiSsid, (wifiSsid) => ({ wifiSsid })],
      ['wifiPass', LIMITS.wifiPassMax, (wifiPass) => ({ wifiSsid: 'net', wifiPass })],
    ]) {
      assert.equal(build(more('x'.repeat(limit))).errors[field], undefined, field);
      assert.ok(build(more('x'.repeat(limit + 1))).errors[field], field);
      assert.ok(build(more('é'.repeat(limit / 2 + 1))).errors[field], `${field} in bytes`);
    }
    assert.ok(build({ wifiSsid: 'net', wifiPass: 'x'.repeat(7) }).errors.wifiPass);
    assert.ok(build({ wifiPass: 'x'.repeat(8) }).errors.wifiSsid);
  });

  test('a name the firmware refuses', () => {
    for (const name of ['', '   ', 'a:b', 'a,b', '[a]', 'a?', 'a*', 'a\\b']) {
      assert.ok(build({ name }).errors.name, name);
    }
  });

  test('location is both or neither', () => {
    assert.ok(!build().text.includes('identity.'));
    assert.ok(lines({ lat: '-33,5', lon: '151' }).includes('identity.lat=-33.5'));
    assert.ok(build({ lat: '52' }).errors.lon);
    assert.ok(build({ lat: '91', lon: '0' }).errors.lat);
    assert.ok(build({ lat: '1e1', lon: '181' }).errors.lat);
    assert.ok(build({ lat: '1', lon: '181' }).errors.lon);
  });
});

describe('pasted regions', () => {
  test('exactly those of envoyage', () => {
    const { paste, text } = build({ paste: envoyage });
    assert.deepEqual(paste.errors, []);
    assert.deepEqual(paste.ignored, []);
    assert.equal(paste.unfinished, false);
    assert.deepEqual(
      text.split('\n').filter((line) => line.startsWith('region.')),
      ['*=false', 'eu=true', 'nl=true', 'nl-ut=true', 'nl-utc=true', 'nl-ut-utc=true', 'default=nl-ut'].map(
        (line) => `region.${line}`,
      ),
    );
    assert.equal(
      setup.describeRegions(setup.regionsFor(countries(profiles).nl, paste)),
      'Passes on messages for eu, nl, nl-ut, nl-utc, nl-ut-utc. Its own adverts go to nl-ut.',
    );
  });

  test('exactly those of elburg, with Windows line ends', () => {
    const { paste, text } = build({ paste: elburg.replaceAll('\n', '\r\n') });
    assert.deepEqual(paste.errors, []);
    assert.ok(text.includes('region.nl-ge-elb=true\nregion.default=nl-ge\n'));
    assert.ok(!text.includes('region.bx'));
  });

  test('without a paste, the usual ones', () => {
    assert.equal(
      setup.describeRegions(countries(profiles).nl.regions),
      'Passes on messages for eu, bx, nl. Its own adverts go to nl.',
    );
    assert.equal(setup.describeRegions(countries(profiles).uk.regions), 'Passes on messages without a region.');
  });

  test('junk is ignored and changes nothing', () => {
    const junk = 'hello\n<img src=x onerror=alert(1)>\nset radio 1,2,3,4\nset name Other\nset lat 1';
    const { paste, text } = build({ paste: junk });
    assert.deepEqual(paste.errors, []);
    assert.equal(paste.ignored.length, 5);
    assert.equal(paste.regions, null);
    assert.equal(text, build().text);
  });

  test('half a command is explained and nothing is made', () => {
    for (const cut of [
      'region',
      'regi',
      'region pu',
      'region put',
      'region put nl\nregion allowf n',
      'region put nl-ut\nregion default nl-u',
      'region put nlregion save',
      'region allowf nl extra',
      'region put a=b',
      'region put default',
      'region capture',
      'set tx',
      'set tx 99',
      'set loop.detect mode',
    ]) {
      const result = build({ paste: cut });
      assert.ok(result.errors.paste, cut);
      assert.equal(result.text, undefined, cut);
    }
  });

  test('a paste without an end is pointed out', () => {
    assert.equal(parsePaste(envoyage.replace('region save', '')).unfinished, true);
  });

  test('private keys and passwords are never taken or shown', () => {
    const key = 'ab'.repeat(32);
    const secrets = [
      `set prv.key ${key}`,
      'set password hunter2hunter2',
      'password hunter2hunter2',
      'set guest.password hunter2hunter2',
      'set wifi.pass hunter2hunter2',
      'set mqtt.1.password hunter2hunter2',
      `identity.seed=${key}`,
      `# identity.expanded = ${key}`,
      key,
    ].join('\n');
    const { paste, text } = build({ paste: `${secrets}\nset owner.info x` });
    const out = JSON.stringify(paste) + text;
    assert.ok(!out.includes('hunter2') && !out.includes(key));
    assert.ok(text.includes('remote.password=geheim123\n'));
  });

  test('a region line with a secret is not echoed in an error', () => {
    assert.ok(!parsePaste(`region password ${'cd'.repeat(32)}`).errors[0].includes('cdcd'));
  });

  test('too many regions', () => {
    const puts = (count) => Array.from({ length: count }, (_, i) => `region put r${i}`).join('\n');
    assert.deepEqual(parsePaste(puts(32)).errors, []);
    assert.match(parsePaste(puts(33)).errors[0], /at most 32/);
  });

  test('region names by length', () => {
    assert.deepEqual(parsePaste(`region put ${'x'.repeat(30)}`).errors, []);
    assert.ok(parsePaste(`region put ${'x'.repeat(31)}`).errors.length);
  });

  test('denyf, remove and the wildcard', () => {
    const { paste } = build({ paste: 'region put a\nregion put b\nregion denyf b\nregion remove a\nregion allowf *' });
    assert.deepEqual(paste.regions, { 'region.*': 'true', 'region.b': 'false', 'region.default': '<null>' });
    assert.ok(parsePaste('region put a\nregion default a\nregion denyf a').errors.length);
  });
});

describe('the file', () => {
  const esp = new Uint8Array(0x9000);
  esp[0] = 0xe9;

  test('is recognised', () => {
    assert.equal(setup.recognise(esp, 'x.bin').suffix, '-upgrade');
    esp.set([0xaa, 0x50], 0x8000);
    assert.equal(setup.recognise(esp, 'x.bin').suffix, '-merged');
    assert.equal(setup.recognise(Uint8Array.of(0x55, 0x46), 'mcrs-rak4631-1.uf2').board, 'rak4631');
    assert.equal(setup.recognise(Uint8Array.of(0x50, 0x4b), 'x.zip').ext, 'zip');
  });

  test('gets a safe name', () => {
    const image = setup.recognise(esp, 'mcrs-heltec-v3-1.0-merged.bin');
    assert.equal(setup.downloadName(image, '../Dak Zuid: é/ #1'), 'mcrs-heltec-v3-Dak-Zuid-e-1-merged.bin');
    assert.equal(setup.downloadName({ ...image, board: null }, '🙂'), 'mcrs-esp32s3-repeater-merged.bin');
  });
});

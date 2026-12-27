'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { parseServer, sameOrigin, PERMISSIONS, isPad } = require('../src/origin');
const { scrub, systemLines } = require('../src/report');
const { kind, tree } = require('../src/sampler');
const { shortcut, isGamePage } = require('../src/keys');
const { compare, newest } = require('../src/update');

test('a server address becomes an https origin and keeps the first link', () => {
  assert.deepEqual(parseServer(' box.example '), { origin: 'https://box.example', url: 'https://box.example/' });
  assert.equal(parseServer('https://box.example:8443/?s=abc').origin, 'https://box.example:8443');
  assert.equal(parseServer('https://box.example/?s=abc').url, 'https://box.example/?s=abc');
  assert.equal(parseServer('http://localhost:8443').origin, 'http://localhost:8443');
  for (const bad of ['', 'http://box.example', 'file:///etc/passwd', 'https://u:p@box.example', 'https://']) {
    assert.throws(() => parseServer(bad), bad);
  }
});

test('only the configured origin counts as Brisk', () => {
  const o = 'https://box.example';
  assert.ok(sameOrigin('https://box.example/stream?x=1', o));
  for (const u of ['https://box.example.evil.test/', 'http://box.example/', 'https://box.example:444/', 'about:blank', 'data:text/html,x', 'x']) {
    assert.ok(!sameOrigin(u, o), u);
  }
  assert.ok(!PERMISSIONS.has('geolocation') && !PERMISSIONS.has('notifications') && !PERMISSIONS.has('display-capture'));
});

test('one controller is the only HID device', () => {
  assert.ok(isPad({ vendorId: 0x2dc8, productId: 0x6012 }));
  for (const d of [{ vendorId: 0x2dc8, productId: 0x310b }, { vendorId: 0x1050, productId: 0x6012 }, {}, null, undefined]) assert.ok(!isPad(d));
});

test('a report never carries the server or an address, and keeps versions', () => {
  const out = scrub('box.lan.example box https://box.lan.example/ 192.0.2.7 Chromium 156.0.8078.159 Chrome/156.0.8078.159', 'https://box.lan.example');
  assert.doesNotMatch(out, /lan\.example|192\.0\.2|\bbox\b/);
  assert.match(out, /Chromium 156\.0\.8078\.159 Chrome\/156\.0\.8078\.159/);
});

test('scrubbing leaves words that only contain a piece of the server name', () => {
  assert.equal(scrub('i7-12700 at 127.0.0.1:18480', 'http://127.0.0.1:18480'), 'i7-12700 at <server>');
  assert.equal(scrub('toolbox box Box.lan', 'https://box.lan'), 'toolbox <server> <server>');
});

test('processes are named by role and followed to their children', () => {
  assert.equal(kind(['/opt/google/chrome/chrome']), 'browser (main)');
  assert.equal(kind(['chrome', '--type=gpu-process']), 'GPU');
  assert.equal(kind(['chrome', '--type=renderer', '--extension-process']), 'renderer (extension)');
  assert.equal(kind(['chrome', '--type=utility', '--utility-sub-type=audio.mojom.AudioService']), 'utility audio');
  const procs = new Map([[10, { ppid: 1 }], [11, { ppid: 10 }], [12, { ppid: 11 }], [20, { ppid: 1 }]]);
  assert.deepEqual([...tree(procs, [10])].sort(), [10, 11, 12]);
});

test('the report lines name the battery when there is none', () => {
  const lines = systemLines({ seconds: 60, cores: 8, systemCpu: 1, processes: [], others: [], engines: {}, gpuBlocked: false, heat: {}, flags: [] });
  assert.ok(lines.some((l) => l.includes('unplug the charger')));
});

const press = (code, mods = {}, key = '') => ({ type: 'keyDown', code, key, control: false, alt: false, shift: false, meta: false, ...mods });
const ctrl = { control: true };

test('reload, zoom and quit are off on a game page; full screen, menu and measure are not', () => {
  for (const [input, action] of [
    [press('KeyR', ctrl), 'reload'],
    [press('KeyR', { control: true, shift: true }), 'reload'],
    [press('F5'), 'reload'],
    [press('Equal', ctrl, '='), 'zoomIn'],
    [press('Slash', ctrl, '-'), 'zoomOut'], // another layout: by the character
    [press('Digit0', ctrl, '0'), 'zoomReset'],
    [press('KeyQ', { control: true, shift: true }), 'quit'],
  ]) {
    assert.equal(shortcut(input, false), action);
    assert.equal(shortcut(input, true), null, `${action} on a game page`);
  }
  const chord = { control: true, alt: true, shift: true };
  for (const game of [false, true]) {
    assert.equal(shortcut(press('F11'), game), 'fullscreen');
    assert.equal(shortcut(press('Period', chord), game), 'measure');
    assert.equal(shortcut(press('Comma', chord), game), 'menu');
  }
  assert.equal(shortcut(press('KeyS', { control: true, alt: true }), false), null); // Brisk's own
  assert.equal(shortcut(press('KeyW', ctrl), false), null);
  assert.equal(shortcut({ ...press('F5'), type: 'keyUp' }, false), null);
});

test('the stream page and the pop-out window are game pages', () => {
  for (const u of ['https://box.example/stream/', 'https://box.example/stream-legacy?x=1', 'about:blank']) assert.ok(isGamePage(u), u);
  for (const u of ['https://box.example/', 'https://box.example/library?q=stream', 'file:///app/shell.html', 'x']) assert.ok(!isGamePage(u), u);
});

test('an update is the newest published desktop release that has both files', () => {
  assert.ok(compare('0.10.0', '0.9.9') > 0 && compare('1.0.0', '1.0.0') === 0 && compare('0.2.0', '0.2.1') < 0);
  const release = (tag, extra = {}) => {
    const v = tag.replace('desktop-v', '');
    const names = [`brisk-desktop-${v}-linux-x64.tar.gz`, `brisk-desktop-${v}-linux-x64.tar.gz.sha256`];
    return { tag_name: tag, assets: names.map((name) => ({ name, browser_download_url: `https://x.example/${name}` })), ...extra };
  };
  const found = newest([
    release('desktop-v0.3.0'),
    release('desktop-v0.10.0'),
    release('desktop-v0.11.0', { draft: true }),
    release('desktop-v0.12.0', { prerelease: true }),
    release('desktop-v0.13.0', { assets: [] }),
    release('v9.0.0'),
  ]);
  assert.equal(found.version, '0.10.0');
  assert.deepEqual(found.files.map((f) => f.name), ['brisk-desktop-0.10.0-linux-x64.tar.gz', 'brisk-desktop-0.10.0-linux-x64.tar.gz.sha256']);
  assert.equal(newest([]), null);
});

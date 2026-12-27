'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { parseServer, sameOrigin, PERMISSIONS } = require('../src/origin');
const { scrub, systemLines } = require('../src/report');
const { kind, tree } = require('../src/sampler');
const { bookmarklet } = require('../src/bookmarklet');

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

test('the bookmarklet is one javascript: URL that parses', () => {
  const url = bookmarklet();
  assert.match(url, /^javascript:[^\s#]+$/);
  assert.doesNotThrow(() => new Function(decodeURIComponent(url.slice('javascript:'.length))));
});

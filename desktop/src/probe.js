// Runs inside the Brisk page (executeJavaScript). It wraps two browser methods for the length of the
// measurement and puts them back. It must stay one self-contained function: its source text is what runs.
'use strict';

async function briskProbe(ms) {
  const started = new Map(); // frame timestamp -> when it went to the decoder
  const stamps = [];
  const decodeMs = [];
  const drawMs = [];
  let drawn = 0;
  let size = null;
  let format = null;
  const D = window.VideoDecoder && window.VideoDecoder.prototype;
  const C = window.CanvasRenderingContext2D.prototype;
  const decode = D && D.decode;
  const drawImage = C.drawImage;
  if (D) {
    D.decode = function (chunk) {
      started.set(chunk.timestamp, performance.now());
      if (started.size > 240) started.delete(started.keys().next().value);
      stamps.push(chunk.timestamp);
      return decode.call(this, chunk);
    };
  }
  C.drawImage = function (src, ...rest) {
    if (!window.VideoFrame || !(src instanceof window.VideoFrame)) return drawImage.call(this, src, ...rest);
    const t0 = performance.now();
    const sent = started.get(src.timestamp);
    if (sent !== undefined) {
      decodeMs.push(t0 - sent);
      started.delete(src.timestamp);
    }
    size = `${src.displayWidth}x${src.displayHeight}`;
    format = src.format || 'opaque';
    drawImage.call(this, src, ...rest);
    drawMs.push(performance.now() - t0);
    drawn++;
  };

  // Counted for the first second only: a frame callback makes the browser run the page every refresh, and that
  // cost would be in the CPU numbers.
  let refreshes = 0;
  const t0 = performance.now();
  const until = t0 + Math.min(ms, 1000);
  let last = t0;
  const tick = () => {
    refreshes++;
    last = performance.now();
    if (last < until) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  try {
    await new Promise((r) => setTimeout(r, ms));
  } finally {
    if (D) D.decode = decode;
    C.drawImage = drawImage;
  }
  const seconds = (performance.now() - t0) / 1000;

  // A gap in the timestamps is a frame the page never gave to the decoder.
  const u = [...new Set(stamps)].sort((a, b) => a - b);
  let step = Infinity;
  for (let i = 1; i < u.length; i++) step = Math.min(step, u[i] - u[i - 1]);
  const missed = u.length > 1 ? Math.max(0, Math.round((u[u.length - 1] - u[0]) / step) + 1 - u.length) : 0;
  const pct = (a, p) => (a.length ? [...a].sort((x, y) => x - y)[Math.ceil((p / 100) * a.length) - 1] : null);

  const hardware = {};
  for (const [name, codec] of [['H.264', 'avc1.640028'], ['HEVC', 'hvc1.1.6.L123.B0']]) {
    hardware[name] = {};
    for (const hardwareAcceleration of ['prefer-hardware', 'no-preference']) {
      try {
        hardware[name][hardwareAcceleration] = (await window.VideoDecoder.isConfigSupported({ codec, hardwareAcceleration })).supported;
      } catch {
        hardware[name][hardwareAcceleration] = false;
      }
    }
  }
  const gl = document.createElement('canvas').getContext('webgl');
  const info = gl && gl.getExtension('WEBGL_debug_renderer_info');
  const renderer = info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : null;
  gl?.getExtension('WEBGL_lose_context')?.loseContext();

  // Brisk's own Stats card, when it is open (its delay is the page's estimate).
  const card = document.querySelector('section.stats');
  const stats = card ? [...card.querySelectorAll('h5 span, .l, .n, .meta')].map((e) => e.textContent.trim()) : null;

  return {
    seconds,
    decoded: stamps.length,
    drawn,
    missed,
    size,
    format,
    decodeMs: { p50: pct(decodeMs, 50), p95: pct(decodeMs, 95) },
    drawMs: { p50: pct(drawMs, 50), p95: pct(drawMs, 95) },
    refreshHz: refreshes / ((last - t0) / 1000 || 1),
    supported: hardware,
    renderer,
    stats,
    screen: `${window.innerWidth}x${window.innerHeight} at ${window.devicePixelRatio}x, fullscreen ${!!document.fullscreenElement}, visible ${document.visibilityState}`,
    browser: (navigator.userAgent.match(/(Electron|Chrome)\/[\d.]+/g) || []).join(' '),
  };
}

/** A short on-page note that does not take clicks or focus. */
function briskNote(text, ms) {
  const e = document.createElement('div');
  e.textContent = text;
  e.style.cssText =
    'position:fixed;left:50%;bottom:24px;translate:-50% 0;z-index:2147483647;pointer-events:none;' +
    'padding:10px 16px;border-radius:10px;background:#000d;color:#fff;font:14px system-ui,sans-serif';
  document.documentElement.append(e);
  setTimeout(() => e.remove(), ms);
}

/** The page numbers as report lines. Also self-contained: the bookmarklet carries it. */
function briskPageLines(p) {
  const n = (v, d = 1) => (v === null || v === undefined ? 'n/a' : v.toFixed(d));
  const yes = (v) => (v ? 'yes' : 'no');
  const out = [
    'Page',
    `  window: ${p.screen}`,
    `  graphics: ${p.renderer || 'n/a'}`,
    `  video: ${p.size || 'no frames seen'}, decoded frame format ${p.format || 'n/a'}`,
    `  frames: ${p.decoded} sent to the decoder, ${p.drawn} drawn (${n(p.drawn / p.seconds)} fps), ${p.missed} missed before the decoder`,
    `  decode ms: median ${n(p.decodeMs.p50)}, 95th ${n(p.decodeMs.p95)}`,
    `  draw ms:   median ${n(p.drawMs.p50, 2)}, 95th ${n(p.drawMs.p95, 2)}`,
    `  display refresh seen by the page: ${n(p.refreshHz, 0)} Hz`,
  ];
  for (const [name, s] of Object.entries(p.supported)) {
    out.push(`  ${name}: decodes ${yes(s['no-preference'])}, claims hardware ${yes(s['prefer-hardware'])}`);
  }
  out.push(p.stats ? `  Brisk Stats card: ${p.stats.join(' | ')}` : '  Brisk Stats card: not open (open it to record Delay)');
  return out;
}

if (typeof module !== 'undefined') module.exports = { briskProbe, briskNote, briskPageLines };

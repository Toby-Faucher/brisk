// Which addresses the shell may load and grant permissions to. Pure, tested in test/unit.test.js.
'use strict';

const LOOPBACK = new Set(['localhost', '127.0.0.1', '[::1]']);

/**
 * What the person typed -> { origin, url }. `url` keeps the path and query for the first load
 * (hostd's printed link carries `?s=...`); only `origin` is saved. Throws with a plain message.
 */
function parseServer(text) {
  const t = String(text || '').trim();
  if (!t) throw new Error('Enter the server address.');
  let u;
  try {
    u = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : `https://${t}`);
  } catch {
    throw new Error('That is not a web address.');
  }
  // Brisk needs a secure context (WebTransport, WebCodecs): https, or http on this computer.
  if (u.protocol !== 'https:' && !(u.protocol === 'http:' && LOOPBACK.has(u.hostname))) {
    throw new Error('Use an https:// address (http:// works only for localhost).');
  }
  if (u.username || u.password) throw new Error('Leave the user name and password out of the address.');
  return { origin: u.origin, url: u.href };
}

/** True when `url` is a page of `origin`. */
function sameOrigin(url, origin) {
  try {
    const u = new URL(url);
    return (u.protocol === 'https:' || u.protocol === 'http:') && u.origin === origin;
  } catch {
    return false;
  }
}

/** The permissions Brisk uses. Everything else is refused. */
const PERMISSIONS = new Set([
  'fullscreen',
  'pointerLock',
  'keyboardLock',
  'clipboard-read',
  'clipboard-sanitized-write',
  'media', // microphone only, see main.js
  'screen-wake-lock',
  'hid', // one controller only, see isPad
]);

/** The 8BitDo Ultimate 2 in the mode that sends its extra buttons: the only HID device a page may use. */
const isPad = (d) => d?.vendorId === 0x2dc8 && d.productId === 0x6012;

module.exports = { parseServer, sameOrigin, PERMISSIONS, isPad };

// The shell's few keyboard shortcuts. There is no menu bar, so these are all there are. Pure,
// tested in test/unit.test.js.
'use strict';

/** True on the pages where keys belong to a game: the stream page and the DS pop-out window. */
function isGamePage(url) {
  if (url === '' || url === 'about:blank') return true;
  try {
    return new URL(url).pathname.startsWith('/stream');
  } catch {
    return false;
  }
}

/**
 * What a key press means to the shell, or null to leave it to the page. `input` is Electron's
 * before-input-event input. With Ctrl+Alt+Shift the two shortcuts work everywhere; reload, zoom,
 * quit and developer tools are off on a game page, where the game gets the keys.
 */
function shortcut(input, game) {
  const { type, code, key, control: ctrl, alt, shift, meta } = input;
  if (type !== 'keyDown' || meta) return null;
  if (ctrl && alt && shift) return { Period: 'measure', Comma: 'menu' }[code] ?? null;
  if (alt) return null;
  if (code === 'F11' && !ctrl && !shift) return 'fullscreen';
  if (game) return null;
  if (code === 'F5') return 'reload';
  if (!ctrl) return null;
  if (code === 'KeyR') return 'reload';
  if (shift && code === 'KeyQ') return 'quit';
  if (shift && code === 'KeyI') return 'devtools';
  // By the character, not the physical key: + - 0 move around between layouts.
  return { '=': 'zoomIn', '+': 'zoomIn', '-': 'zoomOut', _: 'zoomOut', 0: 'zoomReset' }[key] ?? null;
}

module.exports = { shortcut, isGamePage };

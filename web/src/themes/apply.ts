import { DEFAULT_UI, isUiTheme, UI_IDS, type Mode, type Shade, type UiTheme } from './registry';

/** Theme CSS keys off html[data-ui]; unknown values fall back to the original look. */
export const applyUi = (root: { dataset: DOMStringMap }, ui: string) => void (root.dataset.ui = isUiTheme(ui) ? ui : DEFAULT_UI);

/** Keeps root in step with the store; returns the unsubscribe. */
export const bindUi = (store: { subscribe: (f: (s: { ui: UiTheme }) => void) => () => void }, root: { dataset: DOMStringMap }) =>
  store.subscribe((s) => applyUi(root, s.ui));

/** What the computer asks for, as `matchMedia(DARK_QUERY)` tells it. */
export const DARK_QUERY = '(prefers-color-scheme: dark)';
type DarkMedia = {
  matches: boolean;
  addEventListener(type: 'change', f: () => void): void;
  removeEventListener(type: 'change', f: () => void): void;
};

export const shadeOf = (mode: Mode, systemDark: boolean): Shade =>
  mode === 'dark' || (mode === 'system' && systemDark) ? 'dark' : 'light';

/** Keeps html[data-mode] in step with the setting and, on Match my computer, with the computer; returns the way to stop. */
export function bindMode(
  store: { subscribe: (f: (s: { mode: Mode }) => void) => () => void },
  root: { dataset: DOMStringMap },
  media: DarkMedia,
) {
  let mode: Mode = 'light';
  const apply = () => void (root.dataset.mode = shadeOf(mode, media.matches));
  const off = store.subscribe((s) => {
    mode = s.mode;
    apply();
  });
  media.addEventListener('change', apply);
  return () => {
    off();
    media.removeEventListener('change', apply);
  };
}

/** The style `d` steps from `ui` in the list (wraps), for the Alt+U cycle. */
export const nextUi = (ui: UiTheme, d = 1): UiTheme => UI_IDS[(UI_IDS.indexOf(ui) + d + UI_IDS.length) % UI_IDS.length];

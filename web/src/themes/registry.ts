/** The UI styles Settings > General offers. `brisk` is the original look; every other id owns web/src/themes/<id>/. */
export const UI_THEMES = [
  { id: 'brisk', name: 'Brisk', blurb: 'The original look' },
  { id: 'console', name: 'Console shelf', blurb: 'One row of big tiles, one focus' },
  { id: 'bento', name: 'Bento', blurb: 'Tiles of different sizes' },
  { id: 'aqua', name: 'Aqua glass', blurb: 'Glossy glass and soft gradients' },
  { id: 'poster', name: 'Poster wall', blurb: 'Cover art is the interface' },
  { id: 'panel', name: 'Hardware panel', blurb: 'Labelled controls, one loud colour' },
  { id: 'sheikah', name: 'Slate', blurb: 'Glowing cyan runes on a worn stone tablet' },
] as const;

export type UiTheme = (typeof UI_THEMES)[number]['id'];
export const UI_IDS: readonly UiTheme[] = UI_THEMES.map((t) => t.id);
export const DEFAULT_UI: UiTheme = 'brisk';
export const isUiTheme = (v: unknown): v is UiTheme => UI_IDS.includes(v as UiTheme);

/** Light or dark (Settings > General > Mode). Only Bento has both looks; every other style is one fixed look. */
export const MODES = [
  { id: 'light', name: 'Light' },
  { id: 'dark', name: 'Dark' },
  { id: 'system', name: 'Match my computer' },
] as const;

export type Mode = (typeof MODES)[number]['id'];
/** What `html[data-mode]` holds: `system` resolved to what the computer asks for. */
export type Shade = 'light' | 'dark';
export const DEFAULT_MODE: Mode = 'light'; // an update changes nobody's look
export const isMode = (v: unknown): v is Mode => MODES.some((m) => m.id === v);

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

import { writable } from 'svelte/store';
import type { Preset } from './api';
import { safeGet, safeSet } from './storage';
import { DEFAULT_MODE, DEFAULT_UI, isMode, isUiTheme, type Mode, type UiTheme } from '../themes/registry';

export type Accent = 'mint' | 'indigo' | 'pink' | 'orange' | 'lime' | 'sky';
/** Same values as tokens.css, for code that needs the colour itself (the smoke shader). */
export const ACCENT_HEX: Record<Accent, string> = {
  mint: '#5eead4',
  indigo: '#818cf8',
  pink: '#f472b6',
  orange: '#fb923c',
  lime: '#a3e635',
  sky: '#60a5fa',
};
/** Instant replay length; 0 = off (nothing is kept). */
export const REPLAY_SECONDS = [0, 15, 30, 60] as const;
export type ReplaySeconds = (typeof REPLAY_SECONDS)[number];
/** `clipboardSync`: the Stream page syncs the clipboard with the host both ways. `replaySeconds`: Save replay keeps this much.
 *  `keepAwake`: the Stream page holds a screen wake lock while live.
 *  `matchDisplay`: named presets stream at this display's size (bitrate scaled), not 1080p; a game's custom quality still wins. */
export type Settings = {
  accent: Accent;
  ui: UiTheme;
  mode: Mode;
  sounds: boolean;
  shaders: boolean;
  defaultPreset: Preset;
  clipboardSync: boolean;
  replaySeconds: ReplaySeconds;
  keepAwake: boolean;
  matchDisplay: boolean;
};

export const SETTINGS_KEY = 'brisk.settings';
export const DEFAULTS: Settings = {
  accent: 'mint',
  ui: DEFAULT_UI,
  mode: DEFAULT_MODE,
  sounds: true,
  shaders: true,
  defaultPreset: 'balanced',
  clipboardSync: true,
  replaySeconds: 0,
  keepAwake: true,
  matchDisplay: true,
};

function read(): Settings {
  try {
    const v = { ...DEFAULTS, ...JSON.parse(safeGet(() => localStorage, SETTINGS_KEY) ?? '{}') };
    if (!Object.hasOwn(ACCENT_HEX, v.accent)) v.accent = DEFAULTS.accent;
    if (!isUiTheme(v.ui)) v.ui = DEFAULTS.ui;
    if (!isMode(v.mode)) v.mode = DEFAULTS.mode;
    if (!REPLAY_SECONDS.includes(v.replaySeconds)) v.replaySeconds = DEFAULTS.replaySeconds;
    if (typeof v.matchDisplay !== 'boolean') v.matchDisplay = DEFAULTS.matchDisplay;
    return v;
  } catch {
    return { ...DEFAULTS }; // bad JSON
  }
}

export const settings = writable<Settings>(read());
settings.subscribe((v) => safeSet(() => localStorage, SETTINGS_KEY, JSON.stringify(v)));

# Bento

A light, cool grey ground with white 28px tiles on a 10px gap. Home cards for Host, Resume, Recent sessions, Library and
Machines carry vivid colour (blue, violet, tangerine, mint). The nav is a floating pill dock at the bottom centre: icons only,
and the hovered, focused or current item grows a label. The host pill is the last item in the dock and its menu opens upward.
Settings tabs are a segmented pill. The Library hero, the game detail header and /stream keep dark tokens inside.

Motion: tiles pop in on the settle spring, hover lifts and tilts a little, the dock and the tab indicator move on the snappy
spring. All of it is off under prefers-reduced-motion (base.css).

Font: `@fontsource-variable/nunito` 5.3.0 (published 2026-07-19), imported at the top of theme.css.

## Dark mode

Settings > General > Mode: Light, Dark or Match my computer, saved with the style (`brisk.settings`, default Light). Only
Bento has both looks, so picking a mode while another style is on switches to Bento; Alt+U keeps the mode. `html[data-mode]`
holds `light` or `dark`: `themes/head.ts` sets it before first paint and after each page swap, `bindMode` (themes/apply.ts)
keeps it current. The dark look is `dark.css`: token swaps plus a few rules (field and button edges at 3:1, the machine card
header, icons on tile buttons). Blue has two values there: `--accent` is the pale one, for text, icons and lines on a dark
surface, and `--bn-fill` the deeper one, for anything filled, which always carries white. A new filled control goes into
that list in `dark.css`. `theme.css` names its white surfaces and shades `--bn-*` so that one block swaps them.

## Needs shared change

Nothing. The default accent (mint) is mapped to a vivid blue for this style, so its swatch in Settings is teal and does not
match. The dock is not visible on /stream in the headless check (the stream page covers it); the rules for it are harmless.

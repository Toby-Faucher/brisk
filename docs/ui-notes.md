# Brisk UI notes

## Settings tabs
- Settings is split in Bits UI Tabs (arrow keys, Home/End, roving focus): General (accent, sounds, shaders), Streaming
  (default quality and Match my display, replay buffer, clipboard sync, keep the screen awake), Controller (the pad test), About (commit, host name and Sunshine state
  from the `host` store, shortcuts list, doc paths as plain text; hostd does not report a version). Pure helpers and
  tests: web/src/modules/settings/tabs.ts.
- The tab lives in the URL hash (`#general|streaming|controller|about`), written with `history.replaceState` (no history
  entries) and mirrored in localStorage `brisk.settingsTab`. No hash: last used tab, then General. An unknown hash: General.
  `hashchange` and `popstate` listeners are removed on destroy (the Shell remounts islands).
- The Controller panel is only rendered while its tab is active, so its polling loop is unmounted (not just paused) on
  leaving. The commit shown comes from `git rev-parse --short HEAD` at build time (vite `define` `__BRISK_COMMIT__`).
- The server render shows General and the real tab is applied on mount, so a deep link flashes General for a frame.
- Not done: the shell sidebar has no phone layout (every page is 450 px wide at 390 px); the tab strip itself scrolls.

## Motion
- Tokens in tokens.css: `--dur-page` 200 ms, `--dur-tab` 180 ms, `--dur-enter` 420 ms, `--rise-enter` 14 px, `--stagger` 55 ms, `--rise` 8 px,
  `--rise-scroll` 14 px, easing `--ease`. All motion is opacity + the independent `translate` property (never `transform`,
  which hover owns), no `will-change`, and sits in base.css under `prefers-reduced-motion: no-preference` (reduced motion:
  no animation, `scroll-behavior: auto`).
- Page: `<main class="page-in">` (Shell only, so the sidebar, host pill and frame never replay) is an opacity-only 200 ms
  fade. Not on /stream (anti-goal, docs/ui-design.md section 2; a `translate` on `<main>` would also trap the stream's
  `position: fixed`, and `reveal.ts` does nothing there).
- Load entrance (every reload and client navigation): items above the fold rise 14 px and fade in over 420 ms, delayed
  `--i` x 55 ms (`--i` 0..8, so the 9th item and later share 440 ms). Tagging helper `shell/reveal.ts`: `enter()` finds the
  untagged `.reveal` / `.enter` elements in `<main>` that intersect the viewport, sets `--i` (DOM order) and `data-enter`;
  CSS `.reveal[data-enter], .enter[data-enter]` plays `enter-rise` on the document timeline (its shorthand resets
  `animation-timeline` to auto, so it beats the scroll reveal). It is idempotent, a tagged element never replays. Pure part
  `planEnter` is unit-tested. Callers: Shell on mount (waits for the Astro islands to hydrate, max 1.5 s) and each place
  where content arrives late: Library games landing (hero, shelf headers; the cards pop in through `cardsIn`, see Game panel), History list,
  Machines host card, Home lazy widgets. Layout's head script sets `html[data-enter-pending]` (and again on
  `astro:after-swap`; 3 s failsafe) which hides `.reveal/.enter` in `main.page-in` until `enter()` has tagged them, so the
  SSR markup does not flash before it animates.
- Classes: `.reveal` = above the fold: load entrance, below: scroll reveal (`animation-timeline: view()`, `entry 0% entry
  35%`, inside `@supports`, unsupported means plain visible) on `Card`, page headings (`.top`), Library filters, hero and shelf
  headers, Add-a-module. `.enter` = entrance only, never scroll-driven, only tagged by `enter()` at route load / data arrival. Library cards
  no longer use it: they pop in through anime.js (`cardsIn`), and paging a shelf or scrolling mounts cards without any
  animation. `.fade-in` (opacity, 420 ms) is added by class when data lands: Home host card and resume card content.
- Library search: the results (`.body`) cross-fade 0.3 -> 1 over 140 ms via WAAPI, at most once per 150 ms. Filter chips:
  a view transition (see Platform features), the same fade when it is skipped.
- Dialogs (command menu, Quit and Restart confirms): CSS transitions in base.css. Enter from `@starting-style` (opacity
  over `--dur-page`, a small rise/scale on `--spring-snappy`), leave faster from Bits' `data-ending-style`
  (`--dur-exit` 140 ms, `--ease-exit`), so they no longer vanish. Tips enter over `--dur-tab` and leave over `--dur-exit`.
- Also animates: Settings tab panels and the History list/detail swap (`.swap-in` / `.live`, 180 ms, only after a user action).
- Does not animate: /stream (except the ghost bar's CSS slide), virtualised items when they mount while scrolling, tall
  blocks such as an open shelf grid, the ghost bar's own menus (they enter but do not exit: /stream), the host pill (apart from its dot's one ring on a state change, below).
- Springs (CSS only, zero runtime): `web/scripts/gen-spring-tokens.mjs` solves three springs with anime.js offline and writes
  `--spring-soft|snappy|settle` (CSS `linear()`) and `--spring-*-dur` (settling time, use it as the duration) into the
  generated block at the end of tokens.css; `npm run springs:check` and `src/styles/tokens.test.ts` fail if it is stale.
  soft (400/40, no overshoot, 90 % at 195 ms, capped at 450 ms): Card and game card hover lift. snappy (380/34, 0.4 %, 90 % at
  169 ms, 700 ms): link-card press, glides. settle (150/19, 2 %, 90 % at 237 ms, 900 ms): ghost bar slide-in (it leaves
  faster, 300 ms `--ease`), confirm dialog rise (`.rs`). These CSS springs are allowed on /stream; anime.js is not.
- anime.js 4.5.0 (exact pin, MIT; a runtime dependency because `ui/motion.ts` loads it) is used only where CSS cannot do it,
  all through `web/src/ui/motion.ts`, lazily by sub-path (`animejs/animation`, `/easings`, `/svg`, `/scope`), each on its first
  real use: numbers that change after load (`count` attachment / `tweenNumber`: Home host temps and ring `--p`, Machines GPU/CPU,
  Library widget installed count; first paint never animates; uptime is too coarse to roll; History has no polled numbers)
  and the History chart line draw-in (`drawIn`, `createDrawable`, 700 ms `--dur-draw`, once per open, spread onto LayerChart's
  line path through an attachment key; LayerChart's own `draw` prop redraws on every resize). The fill under it fades in
  with native WAAPI (`fadeIn`). `scope()` / `motionScope` wrap `createScope` for future multi-part effects (reverted on destroy).
- Glides (no library): `ui/motion-base.ts` `glide()` is native `Element.animate` on `translate` + `scale` of the selected
  item's `::before` highlight (server-rendered, `transform-origin: 0 0`, `z-index: -1` inside the list's stacking context so
  it passes under the neighbours). Sidebar: the previous active item's box lives in module state, so after a client
  navigation the highlight glides from it across the Shell remount (not on first load, not onto /stream). Library filter
  chips and Settings default-quality chips: `glideSwap` (measure, change, `flushSync`, FLIP). The Settings tab underline keeps
  its CSS transition.
- Motion pass 2A (research/anime-feature-map.md #6 #5 #11 #15 #12; check: `node web/scripts/motion2a-check.mjs [graph stream ring
  morph split chips reduce fail path]`, port 4480, screenshots to `$OUT`; unit tests in `motion.test.ts` / `motion.fail.test.ts`):
  - Status-dot ring (`ui/StatusDot.svelte`, `ringPulse` in motion-base): host pill and Machines dot. When the state changes
    (ready / busy / down) one aria-hidden sibling span `.halo` scales 1.3 -> 2.4 and fades .6 -> 0 over 700 ms (native
    `Element.animate`, `--ease`, no loop). Not on first paint (an `off` before the first real state is "still loading"), not on
    reduced motion, and not on /stream even though the pill is mounted there (silent no-op, no timers, no library).
  - Play -> spinner (`PlayIcon.svelte`, `swapIcon`): the play icon of Hero, game card and Resume card turns out (-90 deg, fade),
    its path `d` becomes a 270 degree ring, it turns in; while the start is in flight one compositor `rotate` loop turns the
    ring, back to the triangle if the start fails. `svg.morphTo` was tried and dropped: triangle -> ring crosses itself in the
    first frames (the pair has no matching structure), so it is a native swap (180 ms in two halves, nothing loaded, so no chunk
    to fail). Mute and chevrons were not done: the only mute toggle is the ghost bar's (/stream), and the chevrons never toggle.
    `Icon.svelte` itself is unchanged and `motion.ts` is not in the Stream chunk (38627 B before and after).
  - Hero title (`splitIn` + `splitWords` in motion.ts, no library: anime's `splitText` cost 10.1 kB gzip plus a ResizeObserver and a 150 ms timer, so an in-house `Intl.Segmenter` splitter replaced it; createElement/textContent only, never innerHTML):
    `<h3 {@attach titleIn}><span>{game.name}</span></h3>`. The split words are a COPY (`.split-fx`, aria-hidden) laid over the
    real text, which only fades (opacity, so it stays in the accessibility tree) and keeps the layout; the words rise out of
    clip masks (`translate` 100% -> 0, 500 ms, 45 ms apart, native), starting 120 ms after the hero's own entrance animation has finished (the real title is hidden meanwhile). The copy is removed at the end, leaving the
    exact original markup. Once per Library mount (`titled` flag in Library: a refresh or a search that re-mounts the hero does
    not replay it). The game name is the hero title; the "Continue where you left off" line above it is a small label and stays.
  - Drift result (`popIn`, `countUp`): after "Check drift" the Verdict chips pop in 60 ms apart (opacity + translate + scale,
    native) and Offset, Noise and Min deadzone count up from 0 (`tweenNumber`, `--dur-count`). Only the result table: the stick dots,
    numbers, bars and mapping rows stay raw. A second run re-animates (the table is gone while it measures).
  - Connection path (`ConnPath.svelte`, `travel` in motion.ts): bawn -> laptop lane on the Machines card. Direct: solid line,
    steady dot (1.6 s); relay: dashed line through a relay node, amber, 3.2 s; unknown path: dim dashed line, no dot. The dot is
    ONE infinite native `translate` animation (percent of its own width: nothing measured), paused while the tab is hidden,
    cancelled on destroy and when reduced motion switches on (it does not restart when reduced motion is switched off live, nor does the spinner); Chrome trace: never `compositeFailed`. aria-hidden; the Network
    row beside it carries the words. (`GET /api/host` has no RTT, so no "2 ms" text.)
  - Rule reminder for new motion: motion-base stays library-free (the Shell imports it: every byte is on /stream), a lazy
    helper's chunk failing must end in the end state, and a name you add (`.halo`) must not collide with a selector another
    check already uses (the first `.ring` here was the Home CPU ring's).
- Motion pass 2, F3b (#13 #9; check: `node web/scripts/f3b-check.mjs [status stream picker reduce fail]`, port 4490,
  screenshots to `$OUT`; unit tests `motion.test.ts` (dotFade, fadeOnChange, flipDelta), browser test `AddModule.browser.test.ts`).
  Both are native Web Animations: no anime.js chunk is needed, so a failed chunk load changes nothing.
  - Status transitions: `StatusDot` keeps an aria-hidden `.was` copy of the dot (resting at opacity 0, on top of the ring); on a
    state change it takes the old state (`data-s`, written only by the component's effect) and fades 1 -> 0 over 360 ms
    (`dotFade` in motion-base): a cross-fade, opacity only, together with the ring. Same guards as the ring (not on first
    paint, not on /stream, not under reduced motion). On the Machines card the big text, the Sunshine word and the uptime fade
    in from .35 when their text changes (`fadeOnChange` attachment, opacity only; first value and repeats do nothing). Rows
    are monospace tabular numbers in a fixed grid: nothing moves (checked: rows and card height identical through ready ->
    busy -> down and 1 h -> 2 h). Chrome still scores ~0.00015 CLS when the right-aligned Sunshine word gets longer, with or
    without motion. No live region on the card, so polling never speaks.
  - Module picker: the "Add a module" card is now a Bits `Dialog.Trigger` for a small picker (installed modules and what each
    contributes; adding one is still a folder in web/src/modules, so it lists, it does not install). Opening: the panel is laid out
    centred (`.mp`, no `transform`, `transform-origin: 0 0`) and `glide()` FLIPs it from the card's box (translate + scale,
    `--spring-snappy`), its opacity a CSS `@starting-style` transition. Closing: the card's box is measured in the open-change
    handler and passed as `--mp-t` / `--mp-s` (Svelte `style`), and `.mp[data-ending-style]` transitions translate, scale and
    opacity there in `--dur-page` with `--ease-exit` (faster than the 700 ms swell), so Bits waits for it. A close mid-swell cancels
    the swell first. Esc, Tab trap, focus return to the card and axe are unchanged/clean; reduced motion = no rule, instant.
    Non-uniform scale squashes the text for the first frames (card 386x120 -> panel 420x398); accepted for a 700 ms swell.
- Motion pass 2, F3c1 (#10 Home card drag-to-reorder; check: `node web/scripts/f3c1-check.mjs [load nojs pointer touch pen
  keyboard cancel persist race nav reduce stream axe]`, port 4491, stub hostd keeps homeOrder across reloads, screenshots to
  `$OUT`; unit tests `home.test.ts` (reconcileOrder, moveItem), `prefs.test.ts` (refreshPrefs), browser test
  `drag.browser.test.ts` (blur/hidden cancel, key repeat), hostd `prefs.rs` + `tests/prefs.rs`).
  Native Web Animations only (`modules/home/drag.ts`, an attachment on the bento), no anime.js.
  - Each Home card sits in a `home/Slot.svelte` (no markup, sets a context); `ui/Card.svelte` then renders `data-card=<id>`
    and a 28 px handle (`[data-grip]`, top right, `touch-action: none`, `aria-pressed`, described by `#grip-hint`). Only the
    handle drags, so card links and buttons click as before. Ids: host, resume, quick, recent, then module ids (widgets, soon
    cards). "Add a module" is not a card in the order and always stays last.
  - Pointer (mouse, touch, pen: pointer events, capture on the bento because the card's node moves in the DOM): the card lifts
    (`[data-lifted]`: scale 1.03, shadow, opaque, z-index; CSS transition on the snappy spring), follows the pointer through a
    zero-length held `translate` animation (above the CSS reveal animation, no inline style), and when the pointer is over
    another card's layout box (`offsetLeft/Top`, so cards in flight do not confuse the hit test) it takes that card's place:
    the others FLIP from where they are drawn on `translate` only (`--spring-snappy`). No swap back with the same card until
    the pointer leaves it (cards differ in size). Release lands it on `--spring-settle` (`[data-landing]` keeps it above until
    it is down). Esc, pointercancel, window blur or the tab hiding put everything back in the pick-up order (the release
    may never come). A press without a move changes nothing.
  - Keyboard: focus the handle, Space picks up, arrows move one place in the order (Left/Up back, Right/Down on), Space or
    Enter drops, Esc puts it back, Tab away drops. Key repeats of Space/Enter are ignored (holding Space picks up once). Focus is put back on the handle after each move. One polite line on a drop
    ("Resume card dropped, position 4 of 9", `.sr[role=status]` on Home); pick-up, steps and cancel say nothing.
  - The first DOM move sets `data-sorted` on the bento, which turns off the time-based load entrance there: a moved node would
    replay it. Reduced motion: no lift transition, no FLIP, no drop spring (instant swap); the held card still follows the
    pointer (that is the user's own hand). Destroyed mid-drag (router navigation): follow and flights cancelled, attributes
    removed, nothing saved. CLS: the moves are input-driven shifts (`hadRecentInput`), CLS stays 0.
  - Order: `homeOrder` in hostd prefs (below, API); `reconcileOrder(saved, current)` keeps saved ids in order, appends new
    cards, drops gone ones. To keep a saved order from moving cards after first paint, the bento is `visibility: hidden`
    (`data-hold`, keeps its size) until the order and the widget chunks are in, at most 1.5 s; `enter()` (shell/reveal.ts)
    skips `[data-hold]` and runs again when it shows. If the Home chunk never runs (Astro retries the import once), a
    CSS-only fallback shows the server-rendered grid after 3 s (a 0 s `visibility` animation delayed 3 s, `!important` so
    the reduced-motion `animation: none` does not cancel it), as the head script does for data-enter-pending. Repeat
    visits use the store (no wait). A drop PUTs the whole order (a failure is a toast); only the latest PUT's reply may
    set the store (sequence counter), so a slow stale reply cannot bring an older order back. Reset: Settings > General > Home layout > "Reset layout" (DELETE, then Home is in the default order).
- Motion pass 2, F3c2 (#14 session cover grows into the detail header; check: `node web/scripts/f3c2-check.mjs [morph back
  pop rapid during fail reduce nav cross stream axe]`, port 4492, mocked /api and covers, seeked screenshots to `$OUT`; unit
  tests `motion.test.ts` (morph)). No anime.js, no new chunk.
  - The detail view already existed (in-page, `?session=<started>`, pushState); it now has a header: 112 px cover (fixed box,
    placeholder when there is no cover or it failed to load: a `SvelteSet` of failed URLs, used by the list too), name
    (`#session-title`), gate, and the when / duration / quality line. Nothing new is fetched or invented.
  - `morph(name, pick, update)` in motion.ts: a same-document view transition of type `morph` where ONLY the cover is named
    (`view-transition-name: session-cover`, inline, set on the old cover before and the new one after the update, removed
    when it ends, is skipped or fails; an emptied `style` attribute is removed too). base.css `:active-view-transition-type(morph)`
    keeps the root out of the capture (`view-transition-name: none`, `::view-transition { pointer-events: none }`), as for the
    Library chips: the rest of the page swaps live (the usual `.swap-in`) and a click 80 ms in reaches the back button.
    Group on `--spring-snappy`, the two snapshots cross-fade in `--dur-tab` so the sharp cover shows early. Chosen over a
    FLIP: the swap-in fade's opacity on the parent would fade a FLIPped cover with it; the snapshot sits above it. The
    group animates width/height (the browser's, one small snapshot): accepted, like the Library cards.
  - A second swap skips the running one and takes its name off synchronously (never two elements with one name); its update
    still runs and converges on the latest target (`want`). Skipped (plain swap) without support, under reduced motion
    (also switched on mid-flight: base.css drops the pseudo animations), on /stream, during the router's own transition.
    History's destroy calls `skipMorph()`.
  - Focus: open focuses the heading (`tabindex=-1`, after an instant scroll to the top); back focuses that session's link
    (scrolled into view, instant, before the new snapshot is taken, so the cover lands where the card now is).
  - Browser back/forward: before, the list entry (made by the router, with its state) made the router refetch and swap the
    whole page on Back, and our entries had null state, so leaving a session for another page and coming back left that
    page's content under the session URL. Now our entries copy the router's state (same index) and History listens to
    `astro:before-preparation`: a traverse to its own path gets a loader that never settles (the router's documented hook;
    the next router navigation aborts it), and History's own popstate listener morphs. Other pages stay the router's (`cross`).
- Not done: Library grid FLIP (`createLayout`): it works with the keyed list, but walks the whole subtree under its root and
  cost 50-61 ms per change on the 40-card "Show all" grid (over the 50 ms long-task budget while typing). Patch and numbers:
  `.superpowers/sdd/anime-pass-flip-experiment.patch`, `anime-check.mjs flip`.
- Motion rules: (1) nothing from anime.js is imported, fetched or run on /stream or by anything it loads (Shell, Sidebar,
  ghost bar, stats card, toasts, dialogs): the Shell imports only `motion-base.ts`, which has no library; `motion.ts` throws in
  dev and never resolves in prod there. (2) Pin animejs exactly; never 5.x beta. (3) anime.js ignores reduced motion: every
  helper checks it live and writes the end state; a switch mid-flight completes running tweens. (4) The Shell remounts on
  every navigation: whatever a component starts is cancelled or reverted in its cleanup (a leaked loop ticks forever).
  (5) Lazy only: dynamic `import()` on first need. (6) Compositor properties only for movement: `translate`, `scale`,
  `opacity`; never anime's `x`/`y` in waapi (they go through a custom property and fail compositing). (7) No anime `onScroll`
  (it holds a 60 Hz rAF loop alive) and no `loop: true`. (8) anime and Svelte never write the same thing on one element (the
  ring's `--p` is no longer a `style:` binding; `count` writes Svelte's own text node and ends on Svelte's value).
  (9) Nothing left behind: no `will-change`, no inline `transition`, no inline `--accent` on `<html>`. (10) Every lazy motion
  path falls back to its end state when its chunk fails to load (a number shows the new value, a chart line shows in full).
  (11) Exits are faster than entrances (`--dur-exit`, `--ease-exit`) and are CSS transitions the component library can see
  (`getAnimations()`), never a JS timer before unmounting. (12) A view transition never runs per keystroke.
- Smooth scroll: `html { scroll-behavior: smooth }` (off while the Astro router is navigating, so scroll restore does not
  glide), `scroll-padding-top: 64px` for the sticky Settings strip, `overscroll-behavior-x: contain` on the shelf and the tab
  strip. No JS smooth-scroll library and no wheel hijacking (the shelf's vertical-wheel-to-sideways stays as it was).
- Do not write the scroll reveal as an `animation:` shorthand: the minifier would fold `view()` into it and Chrome drops that.
- Check: `node web/scripts/motion-check-2.mjs` (load entrance, library data arrival with a delayed /api/games, no re-fire, reduced
  motion, stream, seeked screenshots to `$OUT`) and `node web/scripts/motion-check.mjs` (page fade, tabs, scroll reveal), both
  against `astro preview` (ports 4422 / 4421, mocked /api). Home shows a pre-existing layout shift of about 0.02-0.06 when the
  module widgets mount, with or without motion. anime.js pass: `node web/scripts/anime-check.mjs [graph stream count revert
  reduce glide chart tour spring]` (port 4423; /stream import graph + network, tweens, revert on navigation via rAF counts,
  reduced motion, glide seeked screenshots + Chrome trace, chart draw-in, long tasks). Unit tests: `web/src/ui/motion.test.ts`.

## Platform features
Chrome floor: 152 (Toby's laptop moves to 156). Everything below is in 152; each degrades to the old behaviour without it.
- Dialog enter/exit: `@starting-style` (117) + Bits UI 2.20.2 presence. Bits sets `data-starting-style` / `data-ending-style`
  and keeps the node mounted until `getAnimations()` on it has finished (one rAF after the state change), so plain CSS
  transitions are enough: no `forceMount`, no `child` snippet, no anime.js. Bits dialogs are portalled divs, not top
  layer, so `transition-behavior: allow-discrete` is not needed there. QuitDialog keeps its last text while it leaves.
  Without `@starting-style` they appear at once; reduced motion: no transition, unmount at once (base.css).
  While the backdrop fades, clicks reach the page: Bits keeps `pointer-events: none` inline on <body> (modal) and `auto`
  on the overlay until unmount, so base.css overrides both under `[data-ending-style]` (`body:has(...)`, !important).
  Focus return and Esc are unchanged (platform-check, browser tests).
- Tooltips: `ui/Tip.svelte`, placed right after its trigger (`<button aria-label=…>…</button><Tip label=… placement=…/>`).
  A `popover="manual"` span (114) in the top layer, `anchor-name`/`position-anchor`/`position-area` (125) with
  `position-try-fallbacks: flip-block, flip-inline` (128), `role="tooltip"`, the trigger gets `aria-describedby` (not when the tip only repeats its aria-label, as on the
  accent swatches).
  Hover 300 ms or keyboard focus (`:focus-visible`, so a click does not pop it); leave, blur, a press or Esc hides it.
  Exit uses `allow-discrete` on `display`/`overlay` (top layer). Without anchor positioning
  (`CSS.supports('position-anchor: --a')`) it is placed once from the trigger's rect, no flip. Used on: Library card
  Quit and saved-quality chips, Hero chip, History gate (focusable, `role="note"`), Settings accent swatches. The
  saved-quality chips cannot take focus (the card chip sits inside the card button), so their tip is hover-only and
  supplementary: the card's accessible name already says "saved quality …" and the chip text is visible. Not on the ghost bar: its CSS-only
  `.tip`s stay (/stream, no new JS there); not on the sidebar (it never collapses, items have visible labels).
  The disabled "Wake-on-LAN" buttons keep `title=` (disabled buttons get no pointer events; the text is visible).
- Library filter chips: same-document View Transition (111; `types` 125, `view-transition-class` 125). `Library.svelte`
  `pickFilter`: on-screen cards in an open "Show all" grid get `view-transition-name: vt-<appid>` (at most 60, removed
  when it ends, also after a skip or a failed update; virtualised shelf rows are never named). Type `library` scopes the
  CSS, so Astro's router transitions are untouched: `--dur-tab` (180 ms), `::view-transition { pointer-events: none }`
  and `view-transition-name: none` on the root. The root is not captured on purpose: with it captured, Chrome (headless
  1248) hit-tested <html> for the whole transition even with `pointer-events: none`, swallowing every click; now only
  the named cards are snapshots, the rest of the page stays live (it gets the usual .body fade) and a card clicked 100 ms
  in reacts (platform-check, with a control that re-captures the root and loses the click). The named cards themselves
  are not clickable while they glide (180 ms). With no grid open nothing is captured, so it is just the fade.
  A second chip click calls `skipTransition()` on the running one and starts a new one. Skipped (plain swap + fade)
  with reduced motion, without support, or while `html[data-astro-transition]` is set.
  Search has none: with a transition only when the result set changed and at most once per 300 ms, typing "game 1"
  (6 keys, 80 ms apart, both grids open, 139 games, headless Chrome) made the slowest key event 168 ms vs 40 ms without
  (136 ms even with no card names: the snapshot itself), no long tasks either way. It failed the bar (no slower than
  without), so search keeps the WAAPI fade. Chip click with both grids open: no long task.
- Screen Wake Lock (84, secure context; localhost counts): `stream/wakelock.ts` `keepAwake()`. While the stream is
  `live` and Settings > Streaming "Keep the screen awake while streaming" (`keepAwake`, default on) is set, it asks for
  a `screen` lock when the tab is visible and again on `visibilitychange` (Chrome drops it when hidden); released on
  failed, Disconnect, leaving /stream and the setting going off. Refusals (NotAllowedError, low battery, no API) are
  one `console.debug`. No UI, no timers. /stream JS +630 bytes uncompressed over its 24 files (Stream chunk +617:
  38010 -> 38627; settings chunk +13), no new file; vs main +706 in all (QuitDialog +76).
- Deliberately not used: `interestfor` (interest invokers). Checked 2026-10-26 against
  https://chromestatus.com/api/v0/features/4530756656562176: the ship stage (stage_type 160) starts at desktop 142 and
  the rollout plan says "Will ship enabled for all users", although the summary label still reads "Origin trial".
  So it is in 152, and research/ecosystem-frontend-2026-10.md is wrong to call it origin-trial only. Not used anyway:
  the plan ruled it out for this pass, and Tip needs the 300 ms delay and the click-does-not-pop rule it has today;
  revisit to drop Tip's listeners. `popover="hint"` (not needed: tips are manual popovers). Scroll-triggered
  animations (`animation-trigger`): https://chromestatus.com/api/v0/features/5181996801982464 has a ship stage from
  desktop 146 (label "Proposed"), so also in 152; not used because the scroll reveal on `animation-timeline: view()`
  already does what we need.
  cross-document view transitions (Brisk needs one persistent document, see research/ecosystem-frontend-2026-10.md).
- Check: `node web/scripts/platform-check.mjs [dialog tip vt wake]` against `astro preview` (port 4470, mocked /api):
  dialog still mounted and fading 50 ms after Esc then gone, focus back, reduced motion instant; tip hover/focus/Esc,
  flip at the top edge, the no-anchor fallback, axe with a tip open; the chip transition (spy on
  `startViewTransition`, pseudo-element animations, names removed, none under reduced motion, none while typing, a
  card click during it plus its control, a second chip click, a throwing update) and the typing numbers (information
  only); the backdrop letting a click through during a dialog exit; wake lock acquire/re-acquire/release with a stubbed `navigator.wakeLock` and a fake
  WebTransport, setting off, failed state, and /stream's JS file list. Screenshots to `$OUT`.

## Run
- Normal: hostd runs as a systemd user service and the laptop opens https://bawn.tail0.ts.net:8443
  (see Hosting below and docs/hosting-runbook.md).
- By hand (dev path, only while the service is not active; brisk-up and brisk-down refuse otherwise):
  `scripts/brisk-up.sh` (builds bridge + hostd in the capped scope, switches to the patched Sunshine, runs
  `target/release/brisk-hostd` in the foreground). It prints `page<TAB>http://localhost:8443/?s=<secret>`;
  the secret lives in `~/.config/brisk/secret`, so the link stays the same across runs.
- On the laptop: `ssh -N -L 8443:127.0.0.1:8443 bawn`, then open that URL in Chrome.
- Stop: Ctrl-C (hostd stops its bridge first), then `scripts/brisk-down.sh` (restores stock Sunshine).

## Hosting
```
 laptop Chrome ──https://bawn.tail0.ts.net:8443──▶ tailscaled on bawn (tailscale serve, TLS,
   │                                                     adds Tailscale-User-Login/-Name)
   │                                                         │ http://127.0.0.1:8443 (loopback)
   │                                                         ▼
   │                                    brisk-hostd.service (systemd --user, toby, linger)
   │                                     page + /api, Host allowlist, secret or tailnet login
   │                                         │ spawns at each stream start (own cgroup)
   │                                         ▼
   └──WebTransport https://<tailscale IP>:4433──▶ brisk-bridge ──▶ patched Sunshine (drop-in,
                (cert hash pinned, 13-day cert)                     permanent; plain RTP w/o bridge)
```
- The root address https://bawn.tail0.ts.net is Toby's `orch` (127.0.0.1:8481). Brisk only ever
  touches the :8443 mapping (`tailscale serve --bg --https=8443 http://127.0.0.1:8443` and
  `tailscale serve --https=8443 off`). hostd itself still binds 127.0.0.1:8443 only; tailscale serve is
  the only way in from the tailnet, so nothing outside the tailnet can reach it.
- Unit: deploy/brisk-hostd.service, installed by `scripts/brisk-service.sh install` into
  ~/.config/systemd/user (WantedBy=default.target; with linger it starts at boot without a login).
  Type=notify + NotifyAccess=main: hostd sends `READY=1` with `STATUS=serving 127.0.0.1:8443, stream idle`
  only once its own HTTP probe of 127.0.0.1:8443 gets an answer (TimeoutStartSec=30 fails a start that
  never gets there), `STOPPING=1` on SIGTERM before it stops the bridge, and with WatchdogSec=60 a
  `WATCHDOG=1` (plus a fresh STATUS with the stream state) every 15 s (a quarter, so three missed pings
  are tolerated), but only while a freshly spawned
  tokio task runs and the library and stream state locks can be taken within 1 s: a wedged runtime or a
  stuck lock stops the pings and systemd restarts hostd. Without NOTIFY_SOCKET (manual runs, brisk-up)
  none of this runs (crates/brisk-hostd/src/notify.rs, `sd-notify` crate).
  Restart=on-failure (also after a watchdog timeout) every 3 s (gives up after 10 starts in 2 min), TimeoutStopSec=20 (the bridge stop
  can take 12 s), KillMode=mixed (SIGTERM to hostd only, so it stops the bridge first; SIGKILL to anything
  left after 20 s), MemoryMax=1G, CPUWeight=50, Nice=5, Wants/After the Sunshine
  unit. Hardening is deliberately thin, each omission is commented in the unit: NoNewPrivileges would be
  inherited by a Steam that `steam steam://` cold-starts; ProtectSystem/ProtectHome/PrivateTmp/
  PrivateUsers/ProtectProc need a user+mount namespace in a user unit, which Steam, games and quit
  signals to processes outside it would inherit or cross; address-family limits would have to allow IPv4 and
  AF_UNIX (sway, Wayland, D-Bus, tailscaled) anyway. `BRISK_SPAWN_SCOPE=1` (set by the unit) puts each
  `steam steam://…` in its own `systemd-run --user --scope`, so a cold-started Steam and its games are
  not under the 1G cap or killed by a restart.
- Self-managed at each stream start (no shell script needed): the bridge address is `tailscale ip -4`
  :4433 unless `BRISK_LISTEN` is set (0.0.0.0 refused; tailscale down = a clear 500 "tailscale gave no
  IPv4 address"), and `~/.config/brisk/tls/bridge.pem` + `bridge.key.pem` (ECDSA P-256, 13 days, 0600)
  are made with openssl when missing, older than 10 days, dated in the future, or mismatched (key newer
  than cert; a new pair gets one mtime). Both happen before an old bridge is stopped,
  so a failure leaves a running stream alone. A new pair is written to `.bridge*.new` (0600 before
  openssl writes) and renamed over the old one; a failed openssl leaves the old pair.
- Scripts: `scripts/brisk-service.sh install | update | status | logs [-f] | link | uninstall |
  serve-on | serve-off | sunshine-permanent | doctor` (never sudo; a root step is printed as the
  `sudoq run ...` line). `update` = capped release build of hostd + bridge, `npm ci` only when the lock
  changed, and only when web sources are newer than web/dist a build into a new `web/dist.<stamp>`
  (`npm run build -- --outDir`), swapped in by renaming a `web/dist` symlink over the old one (`ln -sfn`
  + `mv -T`, atomic; a first plain dist is moved to `web/dist.plain-<time>-<pid>`). A failed or empty
  build is deleted and web/dist stays. Pruning never touches the build web/dist points at and keeps the
  most recent other build with an index.html by mtime (not by name, so a clock step cannot pick the
  live one). The swap happens only together with the restart, and the restart only when hostd's API
  answers `idle`: a live stream or no answer keeps the old page and binary running, drops the new
  build and fails (FORCE=1 overrides). `install`'s restart of a changed unit follows the same rule. hostd
  canonicalizes `dist` per request and only serves files that canonicalize inside it (a symlink out of
  the build is a 404); a missing path with an extension is a 404, never index.html (see Static files
  below). `update` does not
  re-sync the unit file: after a change to deploy/brisk-hostd.service run `install` again (it restarts
  the unit when the file changed). `install` = copy the unit (the previous one is kept as
  `brisk-hostd.service.bak`), daemon-reload, enable --now, and a restart if the unit changed while it ran
  (not over a live stream: then a changed unit is not even written and the manager is not reloaded, so
  the running hostd never gets the new unit's settings, e.g. a watchdog it would not ping; install exits
  non-zero, run it again when idle). A unit file newer than the running process (same content) counts as
  "installed but not restarted yet" and is restarted when idle. Whenever a changed unit was (re)started, `install` waits up to 45 s for
  `is-active` and an HTTP answer on 127.0.0.1:8443 (403 is fine); otherwise it copies the .bak back,
  daemon-reloads, restarts it, checks it the same way and exits non-zero with "new unit failed; previous
  unit restored" (or "... did not come up either"). No .bak, as on a first install: the unit is disabled
  (no restart loop at boot) and install exits non-zero. `sunshine-permanent` = sunshine-brisk.sh install + enable (100 s
  spaced restarts, refuses unless Sunshine is FREE). `doctor` checks linger, the unit (enabled, active,
  Type=notify, SubState running with a status text, watchdog 60 s), the listener
  (127.0.0.1:8443 required; tailscaled's own `…%tailscale0:8443` sockets in TUN mode are fine; 0.0.0.0, [::],
  * or any other address FAIL), the serve mapping (`<name>:8443` -> `http://127.0.0.1:8443` exactly), 403
  without and 200 with the secret over https, the certificate age and the Sunshine drop-in/binary/state.
  Tests: scripts/test-brisk-service.sh (all stubs).
- Under systemd (`INVOCATION_ID` set) hostd's startup line is `page<TAB>http://localhost:8443/ (link:
  scripts/brisk-service.sh link)`, without the secret, so the journal never holds it. The bridge's
  `page` line (its wt URL carries the session token, which grants stream and input) and any other bridge
  line with `wt=` or the token are re-printed as `bridge<TAB>page <redacted>` (hostd still parses them for
  GET/POST /api/stream). `logs` also masks any `?s=`/`&s=` and `?wt=`/`&wt=` value. brisk-up and manual runs still print the full link. brisk-up/brisk-down refuse
  while the unit is active or enabled.
- Steam data (owned games, per-game info, achievements, news, friends; see "Steam data" below) is fetched in-process with `ureq` over rustls with the pure-Rust
  `rustls-graviola` provider (no curl, no C or ring), certificates checked against the system roots
  (/etc/ssl/certs, read by `rustls-platform-verifier`, so it works offline-installed on Arch and follows
  `ca-certificates` updates). The key is read from its file per request and goes only into the query
  string (`key=`, which is how Steam's Web API takes it); error text is reduced to a failure kind ("TLS
  error", "HTTP 403", "i/o error (ConnectionRefused)"), because ureq's own messages can contain the URL.
  Connect 5 s, total 15 s, no redirects, no proxy, 8 MiB body cap, https only (plain http only to
  127.0.0.1/localhost, for the tests' mock). `cargo test -p brisk-hostd -- --ignored live_tls` checks the
  stack against Steam's public keyless endpoint and that a self-signed certificate is refused.
- Restart side effects, rollback and the root steps: [hosting-runbook.md](hosting-runbook.md) (Everyday,
  Rollback, What needs root).
- Troubleshooting: `scripts/brisk-service.sh doctor` first. Page shows "This host doesn't know this browser":
  open the link from `scripts/brisk-service.sh link` once (the page keeps the secret in localStorage) or
  allow the login. Unit restarting: `logs` (a manual brisk-up holding 8443 = "bind ... address in use").
  Streams fail with "tailscale gave no IPv4": tailscale is down on bawn. 403 on every request through
  https but fine on localhost: the Host header is not allowed (hostd learns the ts.net name from
  `tailscale status --json` at startup and again, at most every 30 s, when an unknown *.ts.net name
  arrives; or set `BRISK_ALLOWED_HOSTS`).

### Steam data
Routes that need the Web API key answer from a cache and degrade to `available: false` (or an empty list) without it.
All need the usual auth. The games, info, achievements and news routes also take `?refresh=1`, which skips the cache. Caches are `{fetched, value}` files under `data_dir/steam/`.

| Route | Cache file | TTL |
|---|---|---|
| `GET /api/games` | `data_dir/owned.json` | 6 h (`GetOwnedGames`); a stale file is used when Steam fails |
| `GET /api/games/{appid}/info` | `info-<id>.json`, `info-<id>-ok.json` | success 7 days, failure 10 min |
| `GET /api/games/{appid}/achievements` | `ach-<id>.json`, `ach-<id>-ok.json` | success 1 h, failure 10 min |
| `GET /api/games/{appid}/news` | `news-<id>.json`, `news-<id>-ok.json` | success 6 h, failure 10 min |
| `GET /api/games/{appid}/local` | none (reads `userdata/<account>/` on the host) | screenshot listing 5 s in memory |
| `GET /api/games/{appid}/screenshots/{name}` | none | `Cache-Control: private, max-age=3600` |
| `GET /api/friends` | none, in memory only | 120 s, failure 60 s (a transient failure keeps an older good list up to 10 min) |
| `GET /api/notes`, `PUT/DELETE /api/notes/tags/{id}`, `PUT /api/notes/games/{appid}` | `data_dir/notes.json` | none |

- Refresh: the Library header has a "Refresh library" icon button (next to the sort control) that calls `/api/games?refresh=1` through
  `refreshGames({ force: true })`; it shows a spinner with `aria-busy` and `aria-disabled` while running and toasts "Could not refresh the
  library" on failure. The game panel has a "Refresh" button on top of the right pane that re-fetches info, achievements and news with
  `refresh=1`; it is `aria-disabled` for 10 seconds after a click and while a refresh or the first load is running (a hidden note explains the wait), and toasts "Could not refresh Steam data" when a request fails. hostd answers 200 with the stale cached value when Steam itself fails, so the toast only covers network and HTTP errors. The one-minute focus refresh stays cached.
- Two-level cache: the `-ok` file only ever holds successes, so a stale success beats the default and a failure
  is not retried for 10 minutes. `info` is the store `appdetails` page (controller support, co-op, release, Metacritic,
  up to 6 screenshot thumbnails, each with its full-size URL in `screenshotsFull`, https only, the thumbnail again when
  the full one is not https; a cache entry from before that field has none and the lightbox shows the thumbnail); `store_get` uses `BRISK_STEAM_STORE_BASE`. `updated` on a game means a patch-notes
  item newer than the last play, not in the future and under 30 days old, read from the news cache alone.
- Warm task: `GET /api/games` starts `steam_info::warm` in the background and returns at once; only one runs at a time
  (a flag, cleared on drop even after a panic). First, achievements and news for installed games with play time (at
  most 60), 300 ms pause after a game that went upstream; then store info for every owned game (at most 200),
  500 ms pause after one that went upstream. A game whose cache entries are fresh costs no call and no pause.
- Friends are never written to disk: the list (names, avatars, what they play) lives in `AppState` for 120 s. Online or
  in a game only, playing first, at most 30; only the first 1000 friend ids are looked at; an avatar must be https on a
  Steam avatar host. A private list, no key or Steam being down gives `available: false` (the card says "Friends are not available"),
  unless a good list is already cached: then a transient failure (timeout, 5xx, TLS) keeps serving that list for at most 10 minutes
  and retries after 60 s. A private list (401/403) or a config error (no key, bad key, no account id) clears it at once.
- Screenshots: `/local` lists regular image files (png, jpg, jpeg) from `userdata/<account>/760/remote/<appid>/screenshots`,
  newest first, at most 60 (of the first 5000 directory entries, in the arbitrary order the OS returns them, so in a folder with more files the newest can be missed; the listing is kept in memory for 5 s per game, so a page of tiles reads the folder once), none over 25 MiB, no symlinks. The account id comes from `loginusers.vdf`, never the client.
  `/screenshots/{name}` serves a name only when it equals an entry of that listing (never joined from the request
  otherwise), opened with `O_NOFOLLOW | O_NONBLOCK`, regular files only, read capped at 25 MiB. An `<img src>` cannot send
  the auth headers, so the page fetches each image with them and shows a blob URL (`URL.createObjectURL`), revoked
  when the panel closes or the game changes. The lightbox reuses that blob URL and fetches only the shown shot and its two
  neighbours when their tiles have not scrolled into view; a failed fetch shows "Could not load this screenshot" and is
  tried again on the next open or step. The cloud-save summary is counts only (files, bytes, newest mtime; at
  most 10 000 entries, depth 8); file names and contents never leave the host.
- Update state (`update` on installed games: `needed`, `running` or none) comes from `StateFlags` in
  `appmanifest_*.acf`. Seen on this host: only 4 (fully installed), on all 10 manifests. The other bits are from
  memory of Valve's `EAppState` and unverified against a live update: 2 update required, 512 paused (counts as
  needed), and 256, 1024, 1048576, 2097152, 4194304 as running. Check with a real update before trusting them. A paused
  update (512) counts as needed and wins over the running bits, so 1542 (2, 4, 512 and 1024) reads as needed. The
  card shows an orange chip, the panel a note; Play stays enabled.

### Game panel (GameDetail)
- Wide screens: a two-pane dialog, `min(1080px, 100vw - 32px)` wide and `min(88vh, 900px)` tall. Left (`GameSide.svelte`,
  its own scroll only when it does not fit): art, title, Play/Install/Quit, the update note, quick facts (controller,
  genres, release, Metacritic), achievement progress, your note and tags, automatic tags. Right (`.gd-main`, scrolls):
  description, store screenshots, your screenshots and saves, the first 6 achievements and "View all", news, stream
  history. Under 760 px it is one scrolling column, as before.
- Nested dialogs over it (z-index 42/43, overlay then content, like the tag editor): `Lightbox.svelte` (a thumbnail is a
  button; previous/next buttons and Left/Right keys wrap, Escape or Close, focus back on the thumbnail) and
  `AchievementsDialog.svelte` (every achievement, locked ones with a faded icon and grey name; a search on name and
  description that ignores case and accents through `fold()`; "No matches" when empty). The tag editor is centred in the
  viewport with its height capped, Save and Cancel sticky at the bottom.
- Library cards (`GameCard`): `.name` and `.sub` have `contain: inline-size`, so a long name can no longer widen its
  card (it did: the flex slot took the text's min-content width and the 2:3 cover grew with it). Shelf order: hero,
  Played this fortnight, Installed, Almost done, Backlog, Not installed.
- A card has no `aria-label`: its name is the title and the line below it, as shown, then the rest (tags, achievements) as hidden text. The
  cover is `aria-hidden`.
- Card badges: only a running game (`Running`, a ring, "Running now", first in Played this fortnight and Installed) and one that is not
  installed (its size) have one. Installed is the normal case and says nothing.
- Covers: art on its way is a plain `--panel2` box and the picture fades in; a cover that has loaded once in this page shows at once
  (`Cover.svelte` `seen`). The hero keeps 96 px for the logo from the start. The loading page has the shape of the real one.
- Coming back (`place.ts`): on `astro:before-swap` the Library saves its filter, system, search, sort, tag, scroll place, each shelf's place and
  the card that had focus, in memory. The next visit starts there without the entrance, unless `?tag=` asks for another tag.
  Clicking Library while in the Library starts over. The visit also reads the list again when it is over 2 s old.
- No artwork, or artwork that does not load: a title card (`Cover.svelte`), the game's name on a dark card with its system above it. The
  same for Steam and emulator games. A cover under 80 px wide shows the first letter instead.
- The Installed shelf in the default order: the running game, then last played, then games never played. A search and the other
  sorts keep their own order.
- System chips (Steam, Wii, DS, PS3...): made from the games in the list (`systemsIn` in `library.ts`), so a new system gets a chip with no
  page change. Its name is its id in capitals unless `SYSTEM_NAMES` has a better one. One at a time, on top of the other filters;
  not shown when every game is on the same system.
- Wide screens (Bento): a page with `data-wide` in it may be up to 2560 px wide, with side margins that grow to 80 px. Covers keep
  their size, so a shelf shows about 15 at 2560 instead of 8. The hero art stays 1400 px wide at the right.
- Arrow keys (`libraryKeys` in `shell/pageNav.ts`): they move by screen position between the search, chips, hero buttons and cards. Down
  from a search goes to its first result, Enter in the search opens it, and a game's panel opens with Play focused.
- Left and right shoulder on a controller go from shelf to shelf (the hero is the first stop), to the first card in view.
- Brisk not answering at all: `hubDown` (`state/machines.ts`) makes the Library say so instead of showing the loading page, and the
  games fill in once it answers.
- Pickers: `ui/Dropdown.svelte` (Bits Select, rounded menu, accent ring on the highlighted item) for the Library sort and
  the Settings replay buffer and pad pickers. The ghost bar's selects on /stream stay native (no new JS there).
- Card pop-in: `motion.ts` `cardsIn` (anime.js, opacity + 10 px rise + .96 scale, 30 ms apart, `--dur-enter`) on the
  shelf slots on screen when the games first arrive and on a filter chip, tag chip or sort change (Library's `pop`
  stamp; a shelf runs it at mount only when the stamp is under 300 ms old, so one the search brings back stays still).
  Never on shelf scrolling, typing or a data refresh; nothing under reduced motion; cards the filter view transition
  names are skipped. This replaces the CSS `.enter` entrance the first 8 cards of a shelf had.
- Icons: `web/public/favicon-32.png`, `favicon.png` (64), `favicon-192.png` and `apple-touch-icon.png` (180, opaque
  #0e1015) are drawn from `assets/favicon.svg` (`rsvg-convert -w N -h N assets/favicon.svg -o ...`; the touch icon adds
  the background and padding). The sidebar wordmark is `web/public/brand.png` (192x92, shown at 96x46), cut from
  `assets/logo.png` through an SVG wrapper. The sidebar has no narrow mode: on a phone it still takes 218 px.

### Notes and tags
`data_dir/notes.json`: `{"tags": {<id>: {name, color, symbol, note, pinned}}, "games": {<appid>: {note, tags: [ids]}}}`.
Limits and validation are in the API list below (64 tags, 2000 games, 16 per game, 24-char names, 500/4000-char
notes). Only per-tag and per-game writes exist, so two browsers never overwrite each other's games; there is no
whole-document PUT. The page keeps a store (`state/notes.ts`) and one saver for the panel: a change shows at once, is
sent 800 ms later (PUTs one at a time, in order, every changed game kept), and takes hostd's answer only if no newer
change exists. A failed PUT keeps its change and retries on the next save or on window focus, even after the panel
closed; a 400/409/413 is shown as refused and not retried. Saving waits until the first load finished.

Settings, General, has a backup: "Download notes and tags" saves `brisk-notes-YYYY-MM-DD.json` (local date;
`{"format": "brisk-notes", "version": 1, "exported": <ISO date>, "tags": ..., "games": ...}`, the two maps exactly as
`GET /api/notes` returns them), and "Restore from file" reads one back (at most 2 MiB). `state/notesBackup.ts` checks the
file with hostd's limits (ids, appids up to 4294967295, lengths in Unicode characters, 64 tags, 2000 games, 16 tags per
game; a missing `note` or `tags` counts as empty, unknown fields are ignored, unknown tag ids in games dropped) and the
first problem is shown as the error; an invalid file, or one that would pass 64 tags or 2000 games together with what is
on the host, sends nothing. A valid one asks first (counts, and how many games replace one that is already here), then
sends the tags and then the games with the normal per-item PUTs, one at a time. A Stop button ends it between PUTs; a
failure or a stop reports how many were imported, and focus moves to that message. Each tag and game in the file
replaces the one here, note and tags included. Tags and games that are not in the file are kept. An older backup
therefore overwrites newer notes.
- Smart tags are read-only, computed on the page from the game list, never stored, and filter like your own tags
  (`/library?tag=<id>`; an unknown id is ignored):

| Id | Name | Rule |
|---|---|---|
| `auto-backlog` | Backlog | under 30 min played |
| `auto-controller` | Controller | store info says full controller support |
| `auto-coop` | Co-op | store info says co-op or Remote Play Together |
| `auto-almost` | Almost done | at least 80% but not all achievements |
| `auto-updated` | Updated | a patch-notes item since the last play, under 30 days old |

- Tag ids starting with `auto-` are reserved for these smart tags: `PUT /api/notes/tags/auto-...` answers 400.
- Home shows a card for each tag with `pinned` set (card id `tag-<tag id>`, ordered by name) and links to `/library?tag=<id>`.
- Stream history in the panel (from `GET /api/sessions`, last 100): total, count, last time and the usual preset. A
  session is bad when its quality gate failed or more than 2% of sent frames were dropped. Of the newest 5 closed
  sessions for the game, if 3 or more on the newest session's preset were bad, the panel offers one step down
  (Crisp to Balanced, Balanced to Fast), never up, never below Fast. It is a button only: it sets the per-game preset
  when clicked, and hostd never changes it by itself.

### Static files (web/dist)
`crates/brisk-hostd/src/site.rs`: tower-http 0.7.1 `ServeDir` behind a small backend and wrapper.
Static pages need no secret or login (only the Host check); /api/* is unchanged.

| Request | Answer |
|---|---|
| `/`, `/library`, `/library/`, `/library/index.html` | the page; a directory serves its index.html, no trailing-slash redirect |
| unknown path without an extension (`/stream/deep`, `/Library`, a directory without index.html) | root `index.html` (client-side routes) |
| missing path with an extension (`/_astro/gone.js`, `/INDEX.HTML`, `/favicon.ico`) | 404, never index.html |
| `..`, `.`, `%2e%2e`, encoded `/` `\` NUL (`%2f` `%5c` `%00`), a literal `\` or NUL, bad UTF-8 | 404 (before 2026-10-26 the encoded forms got index.html) |
| a path whose real file is outside the current build (symlink out, `/up/...`), a dangling symlink with an extension | 404 |
| a FIFO, socket or device with an extension, a directory named like a file (`x/index.html/`), a symlink loop, a name over 255 bytes | 404 (a FIFO without an extension is an unknown page: the index) |
| method other than GET/HEAD | 404 (as before) |
| `Range: bytes=a-b` | 206 + `Content-Range`; unsatisfiable 416; multi-range refused (416); `If-Range` is ignored by tower-http (a range is served even if the validator changed) |
| `If-None-Match` matching the ETag (weak comparison, lists and `*` handled), or `If-Modified-Since` >= Last-Modified | 304 (the ETag is strong, no `W/`: size + mtime in ns) |
| HEAD | headers and Content-Length, no body |
| `Accept-Encoding: br` / `gzip` and a `<file>.br` / `.gz` sibling exists | the sibling, `Content-Encoding`, original Content-Type, `Vary: accept-encoding` (nothing compresses at build time yet) |
| a `.br`/`.gz` sibling that is refused (escapes, FIFO) | 404 for the plain file too, for clients that accept that encoding: tower-http falls back to the plain file only on NotFound. Fail-closed on purpose |

Headers on every static answer: `Cache-Control: public, max-age=31536000, immutable` for a 2xx/304 of a
file with an extension under `_astro/` (Astro's hashed names; an extensionless miss there gets the index
with `no-cache`), `no-cache` (always revalidate, cheap with the 304) for everything else,
404s included; `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`,
`Cross-Origin-Resource-Policy: same-origin`. Content-Type from mime_guess, with `text/html; charset=utf-8`
and `text/javascript` for `.mjs` (woff2, svg, json, wasm are right as guessed). API answers (and every
403 from the guard) gain only `nosniff`. Measured 2026-10-26 on the real build in-process: `/` 200 with
ETag + Last-Modified, then 304 with the ETag; a JS chunk `Range: bytes=0-99` 206 `bytes 0-99/479`;
`HEAD /library` 200 with Content-Length 14753.

Containment: `web/dist` is canonicalized once per request (so a request never mixes two builds and the
`update` symlink swap needs no restart; tests/hosting.rs swaps it between requests), and the backend
canonicalizes every file it opens or stats, precompressed siblings included, refusing anything not inside
that root. It then opens the canonical path by name with `O_NONBLOCK | O_NOFOLLOW` (a FIFO cannot block a
thread, a final component turned into a symlink is ELOOP) and reads only if fstat says regular file;
stat answers report only regular files and directories. Honest limit: canonicalize-then-open is two steps,
so a writer with toby's uid swapping a directory component inside the build between them could redirect
the open. Builds are not written after the swap and such a writer can read everything anyway: accepted.
Cheap improvement when wanted: rustix with its `fs` feature, `openat2(root_fd, rel, RESOLVE_BENEATH |
RESOLVE_NO_MAGICLINKS)` + fstat `is_file` and our own File wrapper (already there: `DiskFile`), which
removes the race and the canonicalize. Tests: tests/static_files.rs.

**Embedded build (optional, cargo feature `embed`)**: compiles the web build into the binary with
`include_dir` 0.7.4 and serves it through the same `ServeDir` code (an in-memory tower-http `Backend`), so
the rules and headers above are identical; tests/static_files.rs runs every case against both backends.
- Single-binary release: `cd web && npm run build`, then
  `cargo build --release -p brisk-hostd --features embed` (copy just `target/release/brisk-hostd`).
  `BRISK_EMBED_DIR=<dir>` (absolute, or relative to the repo root) embeds another built dist. build.rs never
  runs npm; without an index.html it fails with "feature `embed`: ... has no index.html", and it refuses a
  tree with a dangling symlink, a symlink out of it, a symlinked directory, or a FIFO/socket/device (any
  non-directory must be a regular file, or include_dir would hang the compile). Last-Modified of every
  embedded file is `BRISK_EMBED_STAMP`, else `SOURCE_DATE_EPOCH` (reproducible builds; set it per commit,
  `git log -1 --format=%ct`, because the ETag is size + that time), else the time build.rs ran (it reruns
  whenever the tree changes).
- Runtime: `BRISK_STATIC=embed|disk`, default disk even when compiled in; embed when asked or when the
  dist dir is missing at startup (unless `BRISK_STATIC=disk`). hostd logs which on stderr ("static files
  from disk: ..." / "static files embedded in the binary (N entries)"); the missing-dist fallback adds a
  `WARNING: ... serving the build EMBEDDED in this binary until hostd restarts` line, because it sticks
  for the process lifetime (a later `update` swap is not seen). The systemd status text says which:
  `serving 127.0.0.1:8443, static=disk|embed, stream idle` (`brisk-service.sh doctor` prints it).
  Without the feature, `BRISK_STATIC=embed` warns and uses disk.
- Size: +1.34 MiB on a 1.6 MB build (release hostd 8.34 MB disk-only, 9.74 MB with the embed of the
  2026-10-26 build). The embedded build is memory-mapped with the binary, no copy per request.
- Not used by the service: deploy/brisk-hostd.service and `brisk-service.sh update` stay on disk mode,
  because update/rollback is the atomic `web/dist` swap. A changed page needs a new binary in embed mode.
- Tests: `BRISK_EMBED_DIR=crates/brisk-hostd/tests/fixtures/embed-dist cargo nextest run -p brisk-hostd --features embed`
  (any built dist works; the fixture keeps it runnable without npm).
- Why not rust-embed (what the research doc proposed): on 2026-10-26 its crates.io owner is a deleted
  GitHub account (`ghost_5546`), the repo moved off GitHub to a self-hosted forge, and 8.13.0
  (2026-10-07) has no matching release commit there (the newest says v8.12.0). include_dir is older
  (2024-06-17, MIT, owner and repo on GitHub still match) but small (proc-macro2 + quote, already in our
  graph) and has no runtime code we rely on beyond a static tree.

**CSP follow-up (not set yet, on purpose)**: a wrong policy blanks the page or the stream with nobody
awake to notice. Plan: (1) list what the build needs: Astro's inline `<script>`/hydration islands, inline
styles from Svelte/anime.js, WebGL shaders (no eval), workers (`worker-src 'self' blob:`?), wasm
(`'wasm-unsafe-eval'`), the WebTransport/HTTPS URL of the bridge on `<tailscale-ip>:4433`
(`connect-src 'self' https://<ip>:4433`, dynamic per stream) and fetch to /api. (2) Ship it as
`Content-Security-Policy-Report-Only` from site.rs `finish()` with hashes of the inline scripts (computed
at startup from the html files, or `'unsafe-inline'` for scripts first), check the browser console on every
page, the stream page in a real session and the UI smoke test. (3) Enforce once a week of use shows no
reports; then add `frame-ancestors 'none'` and drop X-Frame-Options.

### Auth model and its limits
- Host header (DNS rebinding): exactly `localhost:8443`, `127.0.0.1:8443`, `BRISK_ALLOWED_HOSTS`
  (comma list) and this machine's `Self.DNSName` from `tailscale status --json`, as `<name>:8443` only
  (no port-less, trailing-dot or IPv6 forms). Anything else is 403 before any route runs, the secret does not help.
- Every /api request needs one of: the `x-brisk-secret` header (128 random bits, `~/.config/brisk/secret`,
  0600, made once; `BRISK_SECRET` overrides for tests; `BRISK_SECRET_FILE` moves it), or a tailnet login:
  the peer is loopback, `Tailscale-User-Login` is in `BRISK_ALLOWED_USERS` (comma list) or
  `~/.config/brisk/allowed-users` (one per line, `#` comments; ignored, with a warning, unless it is a
  regular file (not a symlink) owned by hostd's uid and not group/world-writable; read at startup, so restart after editing), and the request carries `x-brisk-csrf` (the page
  always sends it). The allowlist is empty by default: feature off, secret required as before.
- Why `x-brisk-csrf`: tailscale serve attaches the laptop's identity to every request from the laptop,
  including one a hostile web page makes cross-site (a `text/plain` POST needs no preflight). A custom
  header forces a CORS preflight, which hostd never answers with CORS headers, so only same-origin pages
  can send it.
- The limit, honestly: tailscaled is not the only thing that can connect from loopback. Any local process
  on bawn can open 127.0.0.1:8443 and send `Tailscale-User-Login: <allowed login>` itself. That is the
  same trust level as being able to read `~/.config/brisk/secret` as toby (any process running as toby
  can do both), but it is weaker than the secret against other local users: on a multi-user box any
  user could spoof the header. bawn has one user, so it is acceptable there; do not enable the
  allowlist on a shared machine. [U] that tailscale serve strips client-sent `Tailscale-User-*` headers
  before adding its own and keeps the Host header (not checked on bawn yet; the doctor's 403 check and
  the runbook's spoof test cover it).
- Page: works with no secret (the tailnet login path); a captured `?s=` is kept in sessionStorage and
  localStorage (try/catch), so a bookmark of the bare URL keeps working. Any 403 sets the `denied` store
  (web/src/state/api.ts) and the Shell replaces the page with "Open this page from the link that
  includes ?s=… or ask hostd to allow your login"; the next successful call clears it.

### Machine hub
A hostd with a `machines.json` is a hub. Deployment, auth, gotchas and troubleshooting:
[hosting-runbook.md](hosting-runbook.md#machine-hub). Contract: [plans/machine-hub.md](plans/machine-hub.md).

## API (hostd, 127.0.0.1:8443 only; Host header checked; every /api request, GET included, needs the `x-brisk-secret` header or an allowed tailnet login (see Hosting), because GET /api/stream carries the bridge URL and session token; static pages and assets do not)
- GET /api/games, GET /api/host, GET /api/sessions (last 100, no series), GET /api/sessions/<started>,
  PUT /api/sessions/<started>/series (see Session history)
- GET/POST/DELETE /api/stream (state / start / stop the bridge)
- GET /api/stream/play, PUT /api/stream/desktop, POST /api/stream/view (see Play without Big Picture)
- GET /api/prefs, PUT/DELETE /api/prefs/<appid> (see Per-game quality); GET also returns `homeOrder` (Home card ids,
  `[]` when unset); PUT /api/prefs/layout `{homeOrder: string[]}` (400 unless an array of strings; ids not 1..32 of
  `a-z 0-9 -`, repeats and anything past 32 ids are dropped; answers the stored order), DELETE /api/prefs/layout = Reset
  layout (204). In prefs.json as `"layout": {"v": 1, "homeOrder": [...]}`, absent when unset; another `v` loads as unset.
- GET /api/games/<appid>/info|achievements|news|local, GET /api/games/<appid>/screenshots/<name>, GET /api/friends (see Steam data)
- GET /api/notes `{tags: {<id>: {name, color, symbol, note, pinned}}, games: {<appid>: {note, tags}}}`; PUT/DELETE
  /api/notes/tags/<id> (16 KiB body), PUT /api/notes/games/<appid> (64 KiB body). notes.rs: `<data_dir>/notes.json`,
  0600 temp file + rename, a corrupt file loads empty (kept until the next save). Tag id 1..16 of `a-z 0-9 -`, name
  1..24 chars after trim, color gray|red|orange|yellow|green|teal|blue|purple|pink, symbol 1..16 of `a-z -`, notes
  500 (tag) / 4000 (game) chars, trailing whitespace not counted (the text is stored as sent); 16 tags per game,
  unknown and repeated ids dropped; a blank note with no tags removes the game (on load too). 400 for a bad body, 409 past 64 tags or 2000 games, 500 (nothing kept)
  if the file cannot be written. DELETE of a tag takes it off every game and is 204 even when unknown. No
  whole-document PUT, so two browsers editing different games never overwrite each other. Notes are never logged.
- POST /api/launch, POST /api/install, POST /api/sunshine/restart
- POST /api/quit `{appid, force?}` (see Quit game)
- GET /api/emulators/melonds/screens: how melonDS arranges its two screens (see Pop out a DS screen)
- GET/POST /api/clipboard, PUT /api/files/<name> (see Clipboard and file drop)
- anything else: the static page from `web/dist`

Guard: the Host header must be on the allowlist (`localhost:8443`, `127.0.0.1:8443`, the tailnet name; DNS rebinding).
There is no Origin check; that is safe because the secret (or the `x-brisk-csrf` header, for a tailnet login) is
required and hostd sends no CORS headers, so other origins cannot read or send them.
Stop stream (ghost bar and menu) stops the host stream (DELETE /api/stream); leaving the Stream page only detaches the viewer and
the bridge keeps running. The game itself keeps running on bawn: GET /api/games marks it `running` (its Steam reaper,
`SteamLaunch AppId=<id>`, is in /proc), the page says Resume, and POST /api/stream with its appid skips
`steam://rungameid`. Either way, once the tap connects hostd polls up to 60 s for a sway window in the reaper's process
tree and runs `swaymsg '[con_id=N] focus, fullscreen enable'`; no window or no sway is only logged.

## Steam art
- Code: `crates/brisk-hostd/src/steam_art/`. `cover`, `hero` and `logo` in `/api/games` are plain https addresses that the
  page loads straight from Steam. There is no CSP or image proxy, and the hub passes the list through as it is.
- Older games keep art at `cdn.cloudflare.steamstatic.com/steam/apps/<id>/<name>`. Newer ones keep it under
  `shared.steamstatic.com/store_item_assets/steam/apps/<id>/<hash>/<name>`, and the hash changes when the art does.
- Two places give the hash. `IStoreBrowseService/GetItems/v1` (no key, 50 ids a request) gives cover and hero. It runs
  in the background after a games list and is kept in `data_dir/steam/art.json` for a week (10 minutes after a failure).
  It has no logo field. Steam's own `appcache/appinfo.vdf` has all three, and is read on each games list.
- Order per file: GetItems, then appinfo, then the fixed address. A newer game on a machine whose Steam client has no
  record of it gets no logo, and the game's name shows as text.
- Only `steam/apps/<that id>/` with an optional hex folder and a plain `.jpg` or `.png` name is accepted, on that one host.

## Play without Big Picture
Settings > Streaming > "Play without Big Picture". Off by default. It is kept on the machine that plays (hostd's
`<data_dir>/desktop.json`), counts from the next stream on, and a quality change keeps the mode the stream started in.
Off runs the same code as before the setting existed: `BRISK_APP`, `launch_and_focus`, no workspace changes.

- App: hostd streams `BRISK_DESKTOP_APP` ("Desktop"). The bridge finds its id by title in Sunshine's app list
  (`--app-name`), because the ids differ between machines. No such app: the bridge prints `noapp`, and the page says so.
- Steam's windows (X11 class exactly `steam` or `Steam`) are kept on a sway workspace of their own, `brisk-steam`. A
  Proton game's class is `steam_app_<appid>`, which a sway rule like `[class="steam"]` would match too, so hostd compares
  the whole class itself and moves windows by con id (desktop.rs). It adds no sway rules: those cannot be taken back
  without reloading sway's config. sway keeps one fullscreen window per workspace, so the game stays fullscreen while
  Steam is shown.
- If Steam is in Big Picture when the stream starts, hostd runs `steam://close/bigpicture`.
- Launch watch (play.rs), one look every second, every 2 s once the game runs. The game is alive while its reaper (Steam) or
  its process (emulators) is:

  | Phase | When |
  |---|---|
  | `starting` | launched, no window yet |
  | `updating` | Steam's manifest says an update of the game is running; the 120 s start over after it |
  | `running` | it has a window, or its process is 60 s old |
  | `timed-out` | 120 s without a process |
  | `failed` | Steam or the emulator did not take the launch, or the process went away for 15 s before any window |
  | `ended` | it ran and has been gone for 5 s (at once after Quit in Brisk) |

  `timed-out` and `failed` are not the end: a game that turns up later goes to `running`.
- Back to the Library: hostd ends the stream itself 2.5 s after `ended`, so it works with the laptop shut. The page asks
  `/api/stream/play` every second, sees `ended` first, closes its side and opens the Library.
- Show Steam / Back to game (ghost bar, and on the card of a late or failed launch) switches the workspace. With no Steam
  window, Show Steam runs `steam://open/games`. A stream started without a game opens on Steam.
- Turning it off: when nothing streams, at once; during a stream, when that stream ends. hostd moves Steam's windows back
  to the workspaces they came from, leaves `brisk-steam` if it is on screen, and runs `steam://open/bigpicture` if it had
  closed Big Picture and Steam is still open. What to put back is in `desktop.json`, so a restarted hostd still does it.
- API: GET /api/stream/play `{desktop, live, steamShown, steamNeeds, game: {id, name, phase, message} | null, error}`; PUT
  /api/stream/desktop `{on}` and POST /api/stream/view `{show: "steam" | "game"}` answer the same (view: 409 unless a
  stream without Big Picture is live). They sit under `/stream` so an older hub passes them on. An older hostd answers
  404: the setting is then greyed out and the Stream page stops asking.
- Not covered: a game started inside Steam's own window is not followed (only games started from Brisk are), and games
  that open their own launcher first (EA, Rockstar) get no special care.
- [U] On a real machine: that `steam://close/bigpicture` leaves a usable window, that Steam's windows show up on sway, and
  the Steam manifest flags during a real update.

## Steam needs you
Steam has no signal for "I am waiting for an answer", so hostd goes by window titles (`popups.rs`). It works only on a stream
without Big Picture, and stops when the setting is turned off, also during a stream.

- It uses the launch watch's look at sway's windows (every second, every 2 s once the game runs). A window that is gone
  within that time can be missed. It only reads: it moves no window and never changes the focus.
- Log: every new Steam window, and each new title of one, is a line in `<data_dir>/steam-windows.jsonl`:
  `{time, class, title, game_fullscreen, phase, needs}`. Windows that are open when a stream starts are logged for that
  stream too. The file is 0600 and at most 256 KiB; past that the older half goes. One window adds at most 10 titles, 200
  characters each.
- Titles can hold account, friend and game names. They stay in that file: the page gets only the kind (`steamNeeds`), and
  the journal too. No route serves the file.
- Alert: a title on the list, open for 3 s (Steam shows its sign-in window for a moment at every start). Sign-in and Steam
  Guard count at any time (`"when": "always"`), the rest only while a game is on its way.
- **Every title on the list is a guess** until the log from a real machine says otherwise. The built-in list is
  `crates/brisk-hostd/src/steam-alerts.json`. To change it without a new build, put a file in the same format at
  `<data_dir>/steam-alerts.json`: it replaces the whole list from the next stream on, `[]` turns the alerts off, and a file
  that cannot be read is a warning in the journal and the built-in list. `title` is whole words in a row, case does not
  matter. `needs` is `sign-in`, `steam-guard`, `cloud-conflict`, `agreement`, `launch-options` or `other`.
- The titles are English. Steam in another language needs its own list.
- Page: a card "Steam needs you" over the stream with Show Steam and Hide, and a row in the menu. During a game the card
  goes by itself after 15 s and the row stays. A question that is not on the list still ends in "has not started yet" after
  two minutes, with the same button.
- Tests: `popups.rs`, `tests/desktop.rs` (no title in the answer, no focus change during a game), `launch.test.ts`,
  `Stream.browser.test.ts`, `StreamMenu.browser.test.ts`.

## Menu on the stream
Ctrl+Alt+B, or Menu in the ghost bar (`modules/stream/StreamMenu.svelte`, logic in `menu.ts`). The page draws it, so the
game keeps the screen on the machine that plays. It works the same with and without Big Picture and needs no new API.

- What it has: Quit (and Force quit after a quit that did not work) for each running game, a search over the installed
  games (six rows: running first, then last played), mute and volume, mic, screenshot, Show Steam / Show the game (only
  without Big Picture), and "Stop stream", which opens the Library afterwards. Volume is what this page plays, not the volume of the machine.
- The chord is caught like the other hotkeys (`reserveHotkeys`), so the B never reaches the game. Opening the menu gives
  the mouse back and lets go of every held key. Closing it takes the mouse again if the stream had it. After Esc, and
  without Keyboard Lock, the next click does that: Chrome does not count Esc as a gesture.
- Opened with Ctrl+Alt+B or the bar, the menu is for keyboard and mouse and a controller still plays the game. Opened with
  a controller (Back + Start for the on-screen keys, then Menu) the controller moves in the menu instead (`lib/padnav.ts`):
  d-pad or left stick, A presses, B goes back, left and right on the volume. It starts on "Back to stream". The game sees
  every pad at rest until the button that closed the menu is up again. Back + Start closes the menu too.
- The same works in the Quit question the menu asks, and on the cards of the Stream page (nothing is streaming, could not start, lost the
  connection). Their first button has the focus when a controller is connected.
- Another game: "Quit X and start Y?" with Cancel focused. Then X is quit through `/api/quit`, one game after the other and
  the streamed one last. Only once they are gone does the page close its connection (`StreamSession.switchTo`) and start Y
  with its saved quality. The old game's `ended` does not open the Library meanwhile.
- If X does not close, Y is not started, the stream of X stays, and a toast offers Force quit. If Y does not start, a toast
  says why and the page shows what the host has now.
- Quit on the streamed game without Big Picture ends in the Library, like closing it in the game.
- Tests: `menu.test.ts`, `StreamMenu.browser.test.ts`, "the menu on the stream" in `Stream.browser.test.ts`, `switchTo` in
  `session.test.ts`.
- [U] With a real stream: the mouse going back to the game after the menu closes in fullscreen, and how long the switch
  from one game to the other takes.

## While there is no picture
- A pill in the middle says what is going on until the first picture is drawn (`StreamSession.picture`), not only until the
  connection is up: Connecting, Reconnecting, Switching to a quality, Stopping. When hostd takes longer than 0.3 s to
  answer, the pill shows then too.
- A new connection gets a new canvas. The last picture of the old one stays on top of it, dimmed, until the new one has a
  picture. So a drop or a quality change is never a black screen.
- The keyboard focus and Pointer Lock go to the new canvas while the old one is still in the page. After a short drop the
  player can go on without a click. Held keys are released at the drop, as before.
- The check for the first picture is one boolean per frame. Nothing here is drawn or animated once there is a picture.
- Tests: `feel.browser.test.ts`, `padnav.test.ts`, "picture is true" in `session.test.ts`.
- [U] With a real stream: how long Sunshine takes to the first picture, and Pointer Lock going over in a real Chrome window.

## Controller on the pages
- `lib/padnav.ts` is the one place that reads a pad to move the focus: what is pressed, what counts as a press, the next control by its
  place on screen, and `padNav` for one card (the stream's menu, its cards, the quit question). `shell/pageNav.ts` uses it for the
  pages. The Shell starts that on every page except `/stream`, where the pad is the game's.
- D-pad or left stick moves (a held direction repeats), A presses, B is Escape. With nothing to close, B goes from the page to the navigation
  and back to the same control. In one History session B goes back to the list. Down from the last row reaches the dock too (left, in a style with a sidebar).
- A dropdown or the machine menu gets the arrow keys, Enter and Escape while it is open.
- The pads are read every 33 ms, only while one is connected and the page has the keyboard. Without one there is no timer.
  What is already held when a page opens does nothing until it is let go.
- Y opens or closes "Show all" on the shelf that has the focus, and the focus stays on the same game. The button shows a Y while a
  controller is on that shelf. It is not a d-pad stop: it sits between two shelves, so every move up would have had to pass it.
- In an open shelf, "Show more" under the grid is an ordinary stop, and A goes on to the first game it adds.
- Not reached: the drag handles, a shelf's two arrows and a card's Quit, which sit between the cards.
- Settings: the Controller and Emulators tabs read the pad themselves (`data-own-pad`), so the page leaves it alone there and a
  controller skips those two tabs. From the navigation it opens Settings on General.
- Not done: loading a game's store details when a card gets the focus. It would be a request per card passed on the way.
- Tests: `padnav.test.ts`, `pageNav.browser.test.ts`, "on a wide screen" in `Library.browser.test.ts`.
- [U] With a real controller: how the repeat and the stick's threshold feel.

## Update notice
An open tab says "Brisk was updated", with Reload and Dismiss, once its server has another build of the page. It never
reloads by itself.
- The build id is a hash of the page's sources (`web/astro.config.mjs`; tests and notes left out), compiled into the
  page and written to `dist/build.json`. It is the page's own id, not hostd's: hostd, the hub and the page are deployed
  apart. A change to hostd only, or a rebuild of the same sources, shows nothing.
- hostd (from disk) and the hub (page inside the binary) both serve `/build.json` with the other static files, `no-cache`.
  The page asks with `cache: 'no-store'`: when a page opens, when the tab comes back and every 60 s while visible
  (`state/update.ts`, `shell/UpdateNotice.svelte`). A 404 (a server from before this), an error or a dev build shows
  nothing.
- The tab's own id is kept on `window`: after an update, a client navigation loads the new build's modules into the old
  tab, and the tab still needs a reload.
- On `/stream` it waits until no stream runs there (nothing streaming, or the connection given up).
- Dismiss (or Escape, or B) hides that build's notice in that tab. Another build shows it again.
- Controller: down past the last control of a page, or from the navigation (up from a dock at the bottom, down past the
  end of a side or top bar). Up goes back.

## Quit game
- UI: a Quit button on the Library hero and on cards of running games, per game under "Running apps" on Machines,
  and "Quit <name>" in Ctrl+K (running games only). All open one confirm (shell/QuitDialog.svelte, Bits Dialog:
  "Quit <name>? Unsaved progress may be lost.", Cancel / Quit; focus returns to the button). While hostd works
  (up to ~25 s) the buttons say "Quitting…" and are aria-disabled. Then the games store refreshes and a toast says
  "Closed <name>" or "Still running: <name> (try Force quit)" with a Force quit button (30 s), which asks again and
  retries with `force: true`; while a game is in that state Ctrl+K also offers "Force quit <name>". A 409
  "already quitting" (another tab or button got there first) is an info toast "Already closing <name>…" plus a
  refresh, not an error. User copy never says "kill". Logic and tests: web/src/state/quit.ts.
- hostd (running.rs `Quitter`): 400 unless the appid is a known game, 409 if it is not running or a quit of it
  is already under way (one per game; other games are not held up). Steps: `swaymsg '[con_id=N] kill'` on every
  sway window whose pid is a descendant of the game's reaper (sway's polite close, like the X button); poll 10 s
  for the reaper to exit; else SIGTERM to the reaper's descendants (not the reaper, never steam, the
  webhelper/Big Picture or another game's tree; the list is rescanned just before each signal); poll 10 s.
  `force` skips the window close: SIGTERM, 3 s, SIGKILL to the same set, 3 s. A reaper with nothing left
  under it gets the signals itself (never its parent, Steam) with 3 s waits. Answer
  `{state: "closed" | "still-running"}`; past 25 s it answers still-running and the quit carries on. The quit runs
  in its own task, so a client hanging up does not stop it halfway. Nothing touches the bridge or Sunshine, so
  the Desktop / Big Picture stream keeps going.
- Signals go through pidfds (`rustix`, no `kill` process, no kill(2) by number): for each scanned pid hostd
  calls `pidfd_open`, then re-reads `/proc/<pid>/stat` starttime and cmdline and compares them with the scan;
  only a match is signalled, with `pidfd_send_signal` on that fd, so a pid recycled between scan and signal
  is skipped (the ppid is not compared: helpers are reparented when run.sh exits mid-quit). ESRCH = already
  gone (fine); EPERM and skipped pids are a stderr warning with counts; any other error (ENOSYS on a kernel
  before 5.3) stops that round with an error and no fallback.
- sway's close on an XWayland window sends WM_DELETE_WINDOW; for an X11 window without that protocol wlroots
  disconnects the X client instead (`xcb_kill_client`), which ends that client only, still one of the game's.
- hostd must run as toby, never root: as euid 0 it logs a warning at startup and POST /api/quit answers 503.
- Tests use a fake Runner (`swaymsg`) and a fake `Signaller` over a fake /proc shaped on bawn's real tree;
  nothing real is signalled (`cargo test -p brisk-hostd --test quit`; tokio time is paused, so no real waits).
  They cover a recycled pid (not signalled), ESRCH, EPERM and no pidfd support. running.rs has real-process
  tests: a `sleep 60` in its own process group SIGTERMed through the real pidfd Signaller, and refused
  when its starttime does not match the scan.
- [U] Not tried on bawn: whether Proton/XWayland games exit on sway's close (Pepper Grinder is native XWayland; a
  Proton game may show a "really quit?" prompt and fall through to SIGTERM), that Steam's overlay
  (gameoverlayui, a child of steam) and the Running badge clear by themselves once the reaper exits, that sway
  focuses Big Picture again after the last game window closes, and the confirm's focus trap/Esc in Chrome.

## Per-game quality
- Each game remembers its own quality (preset, codec, and width/height/fps/bitrate for `custom`), with no extra
  clicks. Changing quality during a stream of a game (ghost bar chips, Advanced Apply, Ctrl+K presets) saves it for
  that appid after 1 s of quiet (last change wins; leaving the page flushes a pending one). The Desktop / Big
  Picture stream (no appid) and a failed switch save nothing. The ghost bar's Quality menu then shows "Saved for
  <game>" and "Forget for this game" (only while saved).
- Starting a game (Library click, Resume card) sends its saved quality, else Settings' default preset on h264; the
  Stream page's own Start (the Desktop) uses the default. One pure function decides: `prefsFor` in
  web/src/state/prefs.ts, used through `startGame`. Library cards and the hero show a chip of the saved quality
  ("Crisp", "HEVC · 40 Mbps", "Custom · 8 Mbps") only when saved. The store refreshes on focus (at most once a minute).
- hostd (prefs.rs): `<data_dir>/prefs.json`, `{"<appid>": {preset, codec, width?, height?, fps?, bitrateKbps?, updated}}`,
  written to a 0600 temp file in the same directory, fsynced and renamed; a missing or corrupt file (or a bad entry) loads
  as empty. `PUT /api/prefs/<appid>` validates like StreamReq (preset fast|balanced|crisp|custom, codec h264|hevc, 320..3840 px,
  24..144 fps, 1000..150000 kbps; custom numbers are kept only for `custom`), 400 otherwise and for the Desktop app id;
  `DELETE` is idempotent (204). Capped at 500 entries, oldest `updated` dropped. All need the secret.
- Not done: Ctrl+K "Launch <game>" only starts the game on the host (`/api/launch`, no stream), so it has no quality to
  apply; the saved quality is used when the game is then opened from Library or Resume. A saved HEVC on a browser
  without HEVC decode starts in H.264 for that start (toast "This browser cannot decode HEVC, starting in H.264");
  the saved entry stays.
- Saving: Forget waits for a save still in flight, then DELETEs, and that save's answer is dropped, so Forget
  cannot be undone by a late PUT. A pending change is flushed on `pagehide` too (the PUT uses fetch `keepalive`).
- [U] Not tried on hardware: saved quality across a real Library -> stream -> quality change -> Disconnect -> Library round trip.

## No picture for long
- The pill offers "Stop stream" after 3 s without a picture. After 10 s a card takes its place: Try again or Stop stream, or
  the Library when the host never answered. The controller belongs to the page while the card is up (`padsToPage`).
- Sound that Chrome holds back starts with any click or key, not only the button. A controller press does not count there.

## When Brisk does not answer, and small screens
- Library, History, Machines and Home's host card read `hubDown` (state/machines.ts) and say "not answering" instead of
  loading for ever. They fill in by themselves when it answers.
- Dot colours: green ready, amber busy, red not reachable or Sunshine down, grey off or not known yet.
- A machine card has one filled button: Start when it is off, Use when it is up.
- Home is one column under 700 px, each card as tall as its content (the spans are inline styles, so `!important`).
- History cards show the duration ("2 h 14 min", "under a minute") and `qualityShort`; the codec is in the opened session.

## Session history
- `/history` (sidebar "History", chart icon, `--c-hist` orange): one card per stream (last 100), with game, date and
  time, length, quality ("Crisp · HEVC · 40 Mbps"; older records only have the preset), a delay sparkline and the
  bridge's PASS/FAIL gate (the sparkline comes with the list: `spark`, 24 mean-binned delays per row, so the list
  makes one request). A card opens `/history?session=<started>` in place (pushState; Back returns): delay, frame
  rate and bitrate over the session as LayerChart area charts with a hover tooltip (m:ss, one decimal; each chart
  has a visually hidden min/average/max and peak-time summary, the plot is aria-hidden), and the bridge report as a table
  (p50 / p99 latencies, docs/m0-baseline.md). Home's "Recent sessions" title and rows link here. Empty, unreachable
  and old-record (no series, no report) states say so.
- Recording: the Stream page passes each 500 ms stats sample with frames (delay estimate, fps > 0, Mbit/s; the same
  numbers as the stats card) to `SeriesUploader` (web/src/modules/stream/series.ts), which averages them to one point
  per 5 s and PUTs them every 30 s and on Disconnect, leaving /stream and `pagehide` (fetch keepalive). Samples stay
  pending until a PUT of them succeeds (at most 4000 samples, ~33 min, oldest dropped), so a failed PUT is simply
  re-sent; the current, partial bucket is sent again until complete (hostd keeps the later point for a t). A 404 or
  413 ends uploads for that session quietly. Uploads are never awaited.
- Time base: t is hostd's seconds since `started`, not the laptop's wall clock. GET/POST /api/stream carry
  `elapsedS` (hostd's monotonic Instant since the session's record was made; null when idle); the page adds its own
  `performance.now()` since that answer, and the uploader then counts on from its first sample. A reload of /stream
  mid-session continues from hostd's elapsed and skips the rest of the 5 s bucket it lands in, so earlier points are
  never rewritten. Only while the page shows the stream: a bridge running with no page records no series.
- hostd: the bridge's end-of-session report (stdout, see stream.rs) is parsed line by line into the record's `stats`
  `{durationS, frames, sent, dropped, resets, idrRequests, bridgeP50/P99, hostP50/P99, audioLost, audioErrors,
  inputReceived/Sent/Dropped, gate}`; parsing starts at the report's first line (`tap_frames`), and a missing or
  garbled line leaves its field null (never clearing a value already parsed). A quality change restarts the
  bridge inside one session: counts add up, p50 is frame-weighted, p99 the worst, any FAIL fails. Records also keep
  `codec` and `bitrateKbps` (the last ones of the session); old lines without them still read. The live session's id
  is `started` in GET/POST /api/stream.
- Series: `<data_dir>/sessions/<started>.series.json`, 0600, written to a temp file and renamed.
  `PUT /api/sessions/<started>/series {points: [[t, delayMs, fps, mbps], ...]}` merges by t; 400 for a point that is
  not 4 finite numbers in range (t 0..1 week, delay 0..60000, fps 0..1000, 0..10000 Mbit/s; JSON has no NaN), 413
  for more than 17280 points in the request or once merged (5 s each: 24 h; then nothing more is stored) or a body
  over 1 MiB, 404 for a session hostd has no record of. PUTs are serialized. Only the series of the newest 200
  sessions are kept; leftover `.*.tmp` files of a crashed write are swept then.
  `GET /api/sessions/<started>` = `{session, series}`. All need the secret.
- Charts: `layerchart` 2.6.1 (MIT, Svelte 5 native; its d3 deps are ISC/BSD-3/MIT), the `layerchart/svg` entry,
  no Tailwind: it styles itself from CSS variables (`--color-primary`, `--color-surface-100/200/300`,
  `--color-surface-content`), mapped to our tokens in modules/history/Charts.svelte, plus `layerchart/core.css`
  (only its cascade-layer order). No chart motion is configured, so nothing animates in. Charts.svelte is a dynamic
  import inside the detail view: Home, Library and Stream fetch none of it (headless-checked), the History list
  neither; opening a session fetches ~390 KiB of JS uncompressed (~120 KiB gzip; LayerChart + d3).
- [U] Not tried with a real stream: the series upload during a live session on the laptop, the pagehide flush
  when the tab is closed mid-stream, and the report parse against a real bridge exit (the parser is tested on a real
  report from a brisk-up log; the fake bridge in tests prints it).

## Clipboard and file drop
- Clipboard sync (on by default; ghost bar clipboard panel or Settings, key `clipboardSync`) carries text and PNG
  images both ways while the stream is live and the page is focused. Laptop -> bawn: on window focus, tab visible,
  pointer lock and stream start the page reads `navigator.clipboard` and POSTs it if its SHA-256 differs from the
  last synced one. bawn -> laptop: the page polls `GET /api/clipboard?since=<seq>` every second (204 = unchanged,
  JSON for text, the PNG body for an image; `x-brisk-seq` on every answer; no `since` = only the seq, so a fresh
  page never pulls bawn's old clipboard) and writes it with `navigator.clipboard`.
- hostd uses wl-clipboard (`/usr/bin/wl-paste`, `wl-copy`, installed by Toby; wl-clipboard-rs fails
  scripts/check-pure-rust.sh: `cc` and `wayland-sys` via wayland-backend) in the sway session (WAYLAND_DISPLAY from
  the steam process like stream.rs, else the first `wayland-*` socket in the runtime dir). A watcher thread runs
  `wl-paste --watch echo` (dies with hostd, restarted if it exits) and on each event reads `--list-types` then the
  PNG or text, each under `timeout 5`. A seq bumps when the content hash changes. A POST records the hash before
  `wl-copy --foreground --type <mime>` takes the selection, so the watcher does not report it back; the page also
  keeps the last hash (and reads an image back after writing it, as Chrome re-encodes PNGs), so nothing ping-pongs.
  The previous wl-copy is given 1 s to exit by itself, then killed and reaped.
- Limits: 16 MiB per clipboard both ways (bigger is skipped with one toast); other types (files, HTML only) are
  ignored. If Chrome refuses clipboard access the page shows one toast and the panel says how to allow it; while the
  page is unfocused nothing is read and a pending write waits for focus.
- Privacy: with sync on, every copy on the laptop is sent to bawn while the stream has focus, so a password copied
  from a password manager lands on bawn's clipboard (and stays there until something else is copied, even after
  hostd exits). Turn sync off for that. Clipboard contents are never logged.
- Files go laptop -> bawn only: drop files on the Stream page (a "Drop to send" overlay; needs a free pointer, not
  while it is locked) or "Send files…" in the panel. One upload at a time, XHR with progress, a toast with the saved
  path. `PUT /api/files/<name>` streams the body into a hidden temp file in `~/Downloads/brisk` (created on first
  use) and hard-links it to a free name: basename only, no control characters, no leading dots, at most 200 bytes,
  `name (1).ext` if taken. Max 8 GiB (413); with a Content-Length it refuses when less than that plus 256 MiB is
  free (507), and re-checks free space every 64 MiB written; the same name twice at once is a 409; a cut-off
  upload leaves no temp file (and hostd removes `.*.part` leftovers at startup). Files are 0600, the directory 0700
  when hostd creates it. Bidi and zero-width characters are stripped from names.
- [U] Chrome's clipboard permission prompt and `navigator.clipboard.read()` on the pointer-locked canvas, and a
  real image copy both ways, were not tried on hardware; the hostd side was checked live against bawn's sway
  (`cargo test -p brisk-hostd -- --ignored live_`: sets text, reads it with wl-paste, clears it).

## Screenshot and replay clip
- All in the browser, nothing on the host: files download to the laptop (`a[download]`) as
  `brisk-<game or desktop>-<YYYYMMDD-HHMMSS>.png|.mp4` (local time; the game name slugged). Nothing shows on
  screen while playing except the toast ("Saved <name> · copied", "Saved <name> · 30 s · 148.2 MB").
- Ghost bar: Screenshot, and "Save last N s" (N from Settings; disabled when Off). Hotkeys Ctrl+Alt+S
  (screenshot) and Ctrl+Alt+R (clip) are caught on `window` in the capture phase (`reserveHotkeys`,
  capture.ts), so input.ts (window, bubble phase) never sees them and they never reach the game; their keyup
  is swallowed too. Ctrl+Alt+B (the menu, see Menu on the stream) goes the same way. The Ctrl and Alt presses before
  them do reach the game. Chrome has no Ctrl+Alt+S/R/B shortcut on Linux, Windows or macOS. Shift, Meta or
  AltGr held = not ours (GNOME's Ctrl+Alt+Shift+R recorder is untouched; on Windows, where AltGr reports Ctrl+Alt, an AltGr+S character such as Polish ś
  still goes to the game).
- Screenshot: `canvas.toBlob('image/png')` of the video canvas, which is the stream's native size (video.ts
  sizes it to each frame) and holds the last drawn frame (frames are drawn on arrival). Downloaded as soon as
  the PNG is ready; also written to the laptop clipboard when Chrome allows it (ClipboardItem with the PNG
  promise, inside the key/click gesture). ClipSync adopts that image (`adopt`), so clipboard sync does not
  send it to bawn.
- Replay buffer (Settings: Off / 15 / 30 / 60 s, default Off until measured at Crisp, key `replaySeconds`;
  read at each connect): web/src/modules/stream/replay.ts. video.ts hands every access unit that goes to the
  decoder (Annex B, key flag, the frame header) and audio.ts every parsed Opus packet (ts_48k) to one optional
  callback each, by reference (no copy, no await; when Off no callback is passed). Video times are capture_ns,
  or bridge_ns when the tap left it 0. The ring keeps N s plus up to one key interval: the front GOP goes only
  once the next key frame is at or before now - N s, so the latest key frame is never evicted. Byte cap 160 MiB,
  counting each entry's whole buffer (what it keeps alive) + 64 B, oldest first; with one GOP left its newest
  delta goes and recording pauses until the next key frame. One ring per connection, cleared and killed on
  disconnect, reconnect, quality change and leaving /stream.
- Sunshine sends no periodic IDR, so while replay is on (never when Off) the page sends `0x02`
  (MSG_REFRESH_KEY, docs/m2-notes.md) every 10 s without a key frame: the bridge asks for an IDR, at most once
  a second, and drops nothing (unlike `0x01`, which drops deltas until the IDR). Cost: one IDR per 10 s.
- Clip (in the worker, clip-worker.ts): from the last key frame at or before now - N s (else the earliest)
  among those whose SPS/PPS(/VPS) equal the newest key frame's (a resolution change mid-buffer clips only the
  last config), so a clip is N to N+10 s. Audio: packets overlapping that video, placed by their own ts_48k (no
  drift, u32 wrap and reordering handled), mapped to the video clock by the least-queued packet and frame (min
  arrival - send of each); gaps (lost, or a silent host that stops sending) are filled with 1-byte Opus packets
  (the TOC only = a lost frame: the decoder conceals, then silence). Opus pre-skip 120 (libopus lookahead in
  RESTRICTED_LOWDELAY, 2.5 ms). Muxed with mediabunny 1.61.4 (MPL-2.0; mp4-muxer is deprecated in its favour):
  given Annex B and no description it builds the avcC (with the High-profile chroma/bit-depth fields) / hvcC
  from the key frame's in-band parameter sets and rewrites the NAL units length-prefixed; moov at the end,
  written to Blob parts, each packet dropped once written. The main thread only snapshots the ring (0.1 ms)
  and posts it in 2 MB batches (one copy each, transferred, a yield between batches); 30 s timeout.
- Checks: `npm test` (replay.test.ts: ring eviction and retention, key frame choice, config change, audio
  gaps, and a mux of the ffmpeg fixtures in fixtures/ (gen.sh: H.264 Baseline and High, HEVC, Opus) probed
  with ffprobe and decoded by ffmpeg). `node web/scripts/clip-check.mjs [x.mp4 ...]`: headless Chrome screenshot
  of the latest frame, a Crisp-size ring (155 MB) clipped while a 60 fps canvas loop runs (no long task over
  50 ms; Chrome RSS +400 MB at the peak: the copy in the worker, the MP4 parts, the Blob), the hotkeys against
  input.ts with real key events, and MP4s played in a `<video>`.
- [U] Not tried with a real stream: clip A/V sync on bawn, the refresh-IDR cost at Crisp, Chrome's download
  prompt and clipboard permission while pointer-locked/fullscreen, and HEVC clip playback (headless Chromium
  has no HEVC decoder: the HEVC MP4 loads with duration 3 s but 0x0 video; ffmpeg decodes it clean).

## Esc and on-screen keys
- Chrome takes Esc: a tap leaves Pointer Lock and fullscreen. On the Stream page a click that captures the stream now
  also goes fullscreen and calls `navigator.keyboard.lock(LOCK_KEYS)` (`modules/stream/keylock.ts`; the click is the
  gesture Chrome wants, caught in the capture phase before input.ts asks for Pointer Lock). The Fullscreen button does the same.
- Locked keys (`LOCK_KEYS`): Escape, Tab, MetaLeft/Right, AltLeft/Right, ContextMenu, F1 to F12, KeyA to KeyZ, Digit0 to 9,
  ArrowLeft/Right, Backspace, BrowserBack/Forward. So Ctrl+W, Ctrl+T, Ctrl+N, Ctrl+Tab, Ctrl+1..9, F5, F11, F12, Alt+Left and
  the Windows key reach the game. The lock only works in fullscreen. Ctrl+Alt+Del and other keys the OS keeps never reach
  the page; whether Alt+Tab does depends on the OS. Ctrl+Alt+S, Ctrl+Alt+R and Ctrl+Alt+B stay Brisk's (screenshot, clip, menu).
- With the lock on, input.ts sends a tap on Esc to the host as a down and up when the key comes back up (`escToHost`).
  Holding Esc 0.8 s frees the mouse (the ring) and sends nothing; Chrome leaves fullscreen after a longer hold.
  The first time a capture locks the keys a toast says "Hold Esc to release the mouse" (localStorage `brisk.escHint`).
- No Keyboard Lock (Firefox, Safari) or fullscreen refused: the capture still goes fullscreen where it can, a tap on Esc
  frees the mouse as before, and one toast per page load says to send Esc from the top bar.
- Ghost bar: an **Esc** button (down on press, up on release) and **On-screen keys**: Esc, Tab, Enter, Backspace, Space,
  arrows, PgUp/PgDn, Home/End, Del, F1 to F12, and "All keys" for a US QWERTY board (`modules/stream/osk.ts`,
  `KeysPanel.svelte`). Keys go by `KeyboardEvent.code` through `StreamSession.key` to the same input stream as physical keys.
  Shift, Ctrl, Alt and Win are sticky: a tap holds it until the next key is up. Pointer events, so touch works; a touch
  within 32 px of the top shows the bar. Enter or Space on a focused key is a tap.
- Controller: Back + Start held 0.6 s opens or closes the keys (and frees the mouse). Menu, in their last row, opens the menu. While they are open the page reads
  the pads (d-pad or left stick moves, A holds the key, B closes) and the host sees every pad at rest. The chord itself
  does reach the game while it is held.
- Tests: `keylock.test.ts`, `osk.test.ts`, `input.test.ts` (Esc tap, hold, no lock), `gamepad.test.ts` (held pads),
  `keylock.browser.test.ts` (real fullscreen, stubbed lock, no `navigator.keyboard`), `GhostBar.browser.test.ts`,
  `KeysPanel.browser.test.ts` (controller).

## Pop out a DS screen
The ghost bar has "Pop out a DS screen" while a melonDS game streams, and only then. One DS screen moves to a browser
window of its own, which can be placed, sized and turned in quarter turns; the main window shows the other one, as large
as fits. The small bar in the new window swaps the screens, turns, goes fullscreen, and puts the screen back. Closing that
window, or pressing the ghost bar's button again, puts it back too. Closing or leaving the stream page closes it.
Code: `DsPopout.svelte` (the window), `PopView.svelte` (what it shows), `ds.ts` (the geometry), `lib/second.ts` (what input
needs of it).

- **One stream, one decoder, one session**, all in the main window with the sound. Each decoded frame is drawn on the main
  canvas and its part on the other window's canvas. The new window is an empty document that the main page fills
  (`window.open('')`, same origin, no route of its own), so it needs nothing beyond plain web APIs.
- **Which part is which screen**: `ds.ts` `cut()` repeats melonDS's own layout maths (`ScreenLayout::Setup`) for its
  natural, vertical and horizontal layouts, rotation, gap, swap, integer scaling and aspect ratios. The settings come from
  `GET /api/emulators/melonds/screens` (`[Instance0.Window0]` in `melonDS.toml`). `fixtures/melonds-layouts.json` is output
  of melonDS's code, and the test compares every row. Hybrid and any screen sizing but Even are refused with a message:
  their sizes cannot be told from the settings.
- **melonDS's menu bar** stays on screen (sway makes the window fullscreen, not melonDS). Its height is read from the
  picture: the strip above the black on the right edge. It is looked at again when the frame size changes or a window gets
  the focus.
- **Limit**: melonDS writes its settings when it closes. After a change in its View menu the cut is off until the game has
  been closed and started again.
- **Stylus**: while a screen is popped out the mouse is not locked. A click or drag on the bottom screen, in whichever
  window shows it, turned or scaled, goes to the host as an absolute position (`0x17`, docs/m2-notes.md) and a left button.
  A drag that leaves the screen stays on its edge. Clicks on the top screen do nothing. Without a pop-out the mouse works
  as in any other game.
- **Focus**: keys, the stylus and pads work in either window. A held key stays held while the focus goes from one to the
  other. Everything is released once neither has had it for 100 ms (`FOCUS_GRACE_MS`).
- **Covered main window**: browsers slow a covered page's timers but not its network or decoder, so the pop-out keeps its
  frame rate. What needs a timer (heartbeats of held keys, pad polling, focus checks) also runs on the new window's.
- Screen, turn, size and place are kept in this browser (`brisk.dsPopout`). The browser may move a window it finds off
  screen.

`web/scripts/ds-popout-check.mjs` checks all this on the built page with a test picture that goes through a real encoder
and decoder. The parts about focus and a hidden main page need a window manager: run it with `HEADED=1` inside a sway of
its own. Chrome follows the focus only when the seat has a keyboard, which `wtype` provides.

```
printf 'xwayland disable\nfor_window [app_id=".*"] floating enable\nexec "wtype -s 100000 & cd %s && HEADED=1 node scripts/ds-popout-check.mjs > /tmp/ds.log 2>&1; swaymsg exit"\n' "$PWD" > /tmp/ds-sway.conf
XDG_RUNTIME_DIR=$(mktemp -d) WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c /tmp/ds-sway.conf
```

## Env vars
Every variable is in [env.md](env.md).

## Rust dev tooling
Moved to [dev.md](dev.md#rust-dev-tooling): toolchain pin, lints, the check list, cargo-deny, the purity allowlist
and the 14-day rule for new crates.

## Fuzzing and property tests
Moved to [dev.md](dev.md#fuzzing-and-property-tests).

## [U]
`[U]` in code comments marks an unverified assumption about bawn (for example the graphical
environment taken from a running steam process).

## Shaders
- Background smoke only (Home, accent colour, drifts on its own). No pointer interaction and no card shaders; cards only lift and brighten their border on hover. Off on /stream, when the shaders setting is off, and without WebGL2 (CSS gradient instead). Toby's steer, 2026-10-25.

## How to run the smoke test
Moved to [dev.md](dev.md#how-to-run-the-smoke-test).

## Dev tooling
Moved to [dev.md](dev.md#web-dev-tooling): npm scripts, pinning, Biome, TypeScript, accessibility and browser tests.

## Command menu entries
Ctrl+K lists routes, commands and games. It also knows the Library's tags and games: "Smart tag: <name> (n)" (only smart
tags that match a game) and "Tag: <name>" (every tag you made, with its symbol) go to `/library?tag=<id>`; "Surprise me"
picks a random Backlog game (same rule and `pickRandom` as the Library) and goes to `/library?open=<appid>`; typing a name
adds "Open <game>" (up to 8, the Library's folded search, listed before the "Launch <game>" entries, which still only
start the game on the host). Entry builders: `shell/menuEntries.ts`. Library reads both parameters on mount (the router remounts it on each visit). `?open=<appid>` opens that game's
panel once the list is known (an unknown appid is ignored) and is removed with `history.replaceState`, so a reload does
not reopen it.

## Automatic quality
- A fifth choice next to Fast, Balanced, Crisp and Advanced, and the default in a browser without saved settings.
  On a good connection it is Balanced: same size, frame rate and bitrate. A saved default or per-game choice stays.
- When frames start to queue on the connection the bridge lowers the bitrate at once, as far as the measured speed asks.
  It goes back up one step at a time, after at least 5 quiet seconds each. Steps are 3/4 of the one above, nine in all, down
  to a tenth. A step up that does not hold doubles the next wait (2 minutes at most). Only the bitrate moves; size and
  frame rate stay. The rules and every number: crates/brisk-bridge/src/rate.rs.
- It needs the Sunshine patch 0003. Without it the bitrate stays at Balanced's, and the stats card says so.
- The state travels in spare bits of each frame's flags byte (`rate_flags` in session.rs, `parseRate` in ghostbar.ts), so
  an older page ignores it. The stats card shows "Automatic · 8.4 of 20 Mbps, slow connection" under the graphs.
- A hostd from before this answers 400 to `auto`; the page then asks for Balanced (`startStream` in api.ts).
- The fixed presets and Advanced never change the bitrate. On a connection that is too slow for them the picture stutters.
- Every quality allows for the length of the connection: frames that are only on their way do not count as late, whatever
  the frame rate. See "Drop policy" in docs/m2-notes.md.
- Measure it (no root): `cargo test --release -p brisk-bridge --test limited_link measure -- --ignored --nocapture` for a
  link that gets slow (110 s), and `round_trips` in place of `measure` for long and changing round trips (26 s).

## Match my display
- Settings, Streaming, under Default quality: a checkbox, on by default (`matchDisplay` in `brisk.settings`). It is a
  switch, not a fourth chip, because size and bitrate are separate choices: Fast, Balanced and Crisp still pick how
  many bits, and the switch picks how many pixels. A chip would have had to carry a bitrate of its own.
- Size: `screen.width` and `screen.height` times `devicePixelRatio`, each side rounded to an even number. A screen
  over 3840 on its long side is shrunk to 3840 with its shape kept (5120x2880 streams at 3840x2160); no side goes
  under 320. Pure code and tests: web/src/state/display.ts.
- Order: a game's saved custom quality (ghost bar Advanced) wins; otherwise the preset (the game's saved one, else the
  default) goes to hostd with `width` and `height`; with the switch off it goes alone and hostd runs it at 1920x1080.
  `prefsFor` / `withDisplay` in prefs.ts decide it for Library, Resume and the Desktop start; ghost bar chips and
  Ctrl+K presets go through `withDisplay` too. A named preset is saved per game without a size, so a game follows
  whatever screen the laptop is on.
- Bitrate (hostd `scaled_kbps` in stream.rs, mirrored in display.ts for the Settings note only): the preset's 1080p
  bitrate times the pixel ratio to 1920x1080, rounded to whole Mbps, kept in 1 to 150 Mbps. Balanced at 2560x1440 is
  36 Mbps, Crisp 71, Fast 18; at 3840x2160 Crisp is capped at 150. A smaller screen gets less (Balanced at 1280x800
  is 10 Mbps). Frame rate stays at the preset's 60 fps: a browser has no clean way to read the refresh rate.
- hostd reports what the bridge runs at in `GET /api/stream` (`width`, `height`, `fps`, `bitrateKbps`). The ghost bar
  tip reads "Quality: Balanced · 2560×1440" and the menu line "2560×1440 · 60 fps · H.264 · 36 Mbps". An older hostd
  sends none of it: the tip shows the name and the line the old 1080p text.
- Host side (hostd `output.rs`): before it starts the bridge, hostd switches the sway output Sunshine captures (KMS)
  to the stream's size, so a 2560x1440 stream carries a real 2560x1440 picture instead of a scaled 1920x1080 one.
  The output is `BRISK_OUTPUT`, else the only active one. Only modes the output lists are used, at the rate closest
  to the stream's fps; `BRISK_OUTPUT_MODE=custom` also tries a custom mode, `off` never switches (docs/env.md). A size
  the output does not list is left to Sunshine's scaling, and the ghost bar line ends in "scaled from 1920×1080"
  (`hostSize` in `GET /api/stream`).
- Restore: the mode to go back to is written to `<data_dir>/output-restore.json` before the switch. It is put back
  when the stream stops, fails to start or the bridge dies, and at hostd's start (a hostd killed mid-stream). A
  quality change keeps the first saved mode. A restore sway refuses keeps the file for the next try; an output
  that is gone drops it.
- Why hostd and not a Sunshine prep-cmd: the prep-cmd lives in the host's Sunshine `apps.json`, outside this repo,
  and Sunshine runs its undo only when the app quits, so a Sunshine crash would leave the mode switched. hostd
  already drives sway with a fakeable runner, so the size to mode mapping and the restore path are tested
  (`output.rs` unit tests, `tests/api.rs`). Sunshine's own `SUNSHINE_CLIENT_*` prep-cmd would also catch Moonlight
  sessions; brisk does not need that.
- Games: the switch happens before the bridge starts, so a game started from the Library opens at the new size.
  A game already running when the size changes gets its window resized by sway, but its own render size is set
  in the game. The gamescope `-W 1920 -H 1080` in launch.rs and wrap.rs are test inputs; brisk never sets gamescope's size.

## HEVC
- Select: ghost bar, Quality, Advanced..., Codec: HEVC, Apply. It reconnects like any custom quality
  (`POST /api/stream` with `codec: "hevc"`, hostd starts the bridge with `--codec hevc`, the SDP asks
  Sunshine for `bitStreamFormat` 1). H.264 stays the default for fresh launches; a preset change (chips, Ctrl+K) keeps the live codec.
- HEVC is offered only when `VideoDecoder.isConfigSupported({codec: 'hvc1.1.6.L120.B0'})` says yes, else
  the option is disabled ("not supported on this browser").
- The page does not trust the request: it reads the codec from the first key frame (H.264 SPS -> `avc1.*`,
  HEVC VPS/SPS/PPS -> `hvc1.*` from the SPS profile_tier_level, ISO 14496-15 E.3). The stats card shows it.
- The bridge refuses a tap whose codec field differs from the one it asked for (error in the bridge log), and
  with `--codec hevc` stops at once if Sunshine's serverinfo `ServerCodecModeSupport` lacks the HEVC bit 0x100
  ("Sunshine reports no HEVC support on this GPU").
- [U] Chrome decodes Annex B HEVC with no `description` (the WebCodecs HEVC registration says Annex B when it
  is absent; Sunshine sends VPS/SPS/PPS in-band on every IDR). [U] Chrome's key-frame check accepts the IDR
  that VAAPI hevc makes on an IDR request (it should be NAL type 19/20; the flag is Sunshine's key-frame flag,
  nothing in Brisk parses slice types). [U] `hvc1` vs `hev1` makes no difference to Chrome for Annex B.
  [U] the level Sunshine's VAAPI SPS carries (1080p60 needs 4.1, `L123`) is within the laptop decoder's limit.
- Toby to measure: the HEVC vs H.264 rows in docs/m0-baseline.md (same bitrate), and whether the stats card
  says `hvc1.*` with hw decode and 0 decode errors over a few quality switches.

## Controller test (Settings)
- Settings has a "Controller" card below the other settings (web/src/modules/settings/ControllerTest.svelte; pure logic and
  tests in controllertest.ts / controllertest.test.ts). It shows the pad picker (index, id, mapping, button and axis counts),
  a rolling poll rate (rAF ticks per second), an SVG pad diagram (aria-hidden; pressed buttons light up in the accent,
  triggers are fill bars), per-stick circle with crosshair, display-only deadzone ring (0-25%, default 8%), x/y as -1..1 and %,
  and a 2 s trail; a range test (32 angle bins, max extent drawn as the gate polygon, Reset), a 3 s drift check (mean offset,
  peak-to-peak noise, OK <2% / Minor 2-6% / Drift >6%, suggested minimum deadzone = ceil(offset + noise); cancelled with
  "You moved it, try again" if a button, a trigger over 30% or a stick over 30% moves), a mapping table (index, label, the
  Moonlight flag from `BUTTON_FLAGS` in lib/gamepad.ts, `analog u8` for triggers, `i16` for sticks with the Y-inverted note;
  the live row is highlighted) and a Weak / Strong / Both rumble test (`dual-rumble`, 400 ms).
- Lifecycle: the rAF loop runs only while the card is in view (IntersectionObserver), the document has focus and is visible;
  unmount cancels it, removes every listener (one AbortController) and resets the actuators. It reads `navigator.getGamepads()`
  (and, when turned on, the 8BitDo's own reports: `docs/controller-notes.md`): no fetch, no hostd, nothing reaches the bridge, and it is not on the Stream route. Reduced motion needs nothing special
  (no animations; the live view is data). The polite status line (role=status, visually hidden, mirrored on screen) speaks only
  for connect/disconnect and the drift outcome.
- Chrome shows a pad only after its first button press, hence the hint when none is listed. Readings use the raw axes (y down
  is positive on screen); the table says what Brisk sends (y flipped). Headless-checked with a scripted fake
  `navigator.getGamepads`; [U] not tried with the real 8BitDo Ultimate 2 (rumble feel, real poll rate, real stick noise).
- The diagram (PadDiagram.svelte, geometry in pad.svg.ts, 1 unit = 1 mm, viewBox -80 -60 160 120) is the 8BitDo Ultimate 2
  Wireless to scale: body 147 x 103 mm (official spec), every position and size scaled from the official manual's front
  diagram (vector line art, body box set to 147 mm; outline within about 0.6 mm of it, controls within 0.3 mm). Our own
  geometry, no 8BitDo artwork or logo. Triggers, L4/R4 and the USB-C are a top-down projection above the top edge (from the
  manual's top view). Square/Star/Profile are drawn faint; so are L4/R4 and PL/PR until the extra buttons are read, since
  Chrome's standard mapping only reports the 17 standard buttons. Sources and open questions: research/8bitdo-ultimate-2-dimensions.md. pad.svg.test.ts
  checks the body aspect, one element per standard button 0..16, and unique ids.

## Stream idle smoke (2026-10-26)
The Stream page's "Nothing is streaming" state shows the same accent smoke (opacity .5 on black). It is mounted only while `page === 'idle'`, so the WebGL context is destroyed before any session starts; boot, live session, reconnect and unsupported stay plain black. `smokeAllowed(path, shaders, idle)` still blocks /stream unless `idle` is set; the shaders setting still turns it off.

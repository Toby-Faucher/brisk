/**
 * The saved look on <html> before anything is painted, and again after every page swap (Astro's swap drops the
 * attributes), so no wrong style or mode ever shows. Layout.astro inlines this function's own source in <head>:
 * it must not use anything outside its body.
 */
export function applySaved(o: { key: string; accents: string[]; uis: readonly string[]; darkQuery: string }) {
  const apply = () => {
    try {
      const s = JSON.parse(localStorage.getItem(o.key) || '{}');
      const d = document.documentElement.dataset;
      d.accent = o.accents.includes(s.accent) ? s.accent : 'mint';
      d.ui = o.uis.includes(s.ui) ? s.ui : 'brisk';
      d.mode = s.mode === 'dark' || (s.mode === 'system' && matchMedia(o.darkQuery).matches) ? 'dark' : 'light';
    } catch {} // storage out of reach: the defaults in the CSS
  };
  apply();
  document.addEventListener('astro:after-swap', apply);
}

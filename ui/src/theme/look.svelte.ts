// What Settings, Appearance asks of a page: its colours, sizes and icons. Each window of the app
// calls this once, so the popup and the quick search look the way the main window does.

import { icons } from '../engine/icons.svelte';
import { prefs } from '../engine/prefs.svelte';
import { themeFonts } from './fonts.svelte';
import { applyTheme } from './themes';
import { untrack } from 'svelte';

export function followLook() {
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  let systemDark = $state(media.matches);
  $effect(() => {
    const onChange = (e: MediaQueryListEvent) => (systemDark = e.matches);
    media.addEventListener('change', onChange);
    return () => media.removeEventListener('change', onChange);
  });

  $effect(() => {
    const look = prefs.v.look;
    const dark = look === 'SYSTEM' ? systemDark : look !== 'LIGHT';
    applyTheme(prefs.theme, dark, look === 'OBSIDIAN');
    void themeFonts.use(prefs.theme.font);
    untrack(() => prefs.themeApplied++);
  });

  $effect(() => {
    const root = document.documentElement;
    root.dataset.motion = prefs.v.rich_motion ? 'on' : 'off';
    root.dataset.help = prefs.v.help_buttons;
    root.dataset.density = prefs.v.density;
    root.style.setProperty('font-size', `${prefs.v.text_scale}%`);
    root.style.setProperty('--fs', `${(13 * prefs.v.text_scale) / 100}px`);
    root.style.setProperty('--fs-s', `${(12 * prefs.v.text_scale) / 100}px`);
    root.style.setProperty('--fs-xs', `${(11 * prefs.v.text_scale) / 100}px`);
    root.style.setProperty('--fs-l', `${(15 * prefs.v.text_scale) / 100}px`);
    root.style.setProperty('--fs-xl', `${(20 * prefs.v.text_scale) / 100}px`);
  });

  $effect(() => {
    void icons.setStyle(prefs.v.icon_style);
  });
}

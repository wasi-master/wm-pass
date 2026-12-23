// What help/index.ts cannot check by itself, since it takes the app's own pages to see it:
//
// - every setting the guide explains is a row the settings search knows;
// - every "?" on a settings page has a topic wherever that page is shown.
//
// scripts/build-help.mjs runs this before it writes anything. Alone: node scripts/help-checks.mjs

import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const SETTINGS = join(root, 'ui/src/settings');

/** Topics on a page that also runs elsewhere, behind a condition the page itself checks. */
const CONDITIONAL = {
  'setting.screen_protection': 'only where the app can keep itself out of a capture',
  'setting.widget_access': 'only on a Mac',
};

export async function problems() {
  const help = await import(pathToFileURL(join(root, 'help/index.ts')).href);
  const { PAGES, SEARCH_INDEX } = await import(pathToFileURL(join(SETTINGS, 'pages.ts')).href);
  const out = [];

  const rows = new Set(SEARCH_INDEX.map((row) => `${row.route}:${row.title}`));
  for (const topic of help.TOPICS) {
    if (topic.kind !== 'setting') continue;
    for (const shell of ['desktop', 'extension', 'web']) {
      if (!help.availableOn(topic, shell)) continue;
      const { page, title } = help.resolve(topic, shell);
      if (rows.has(`${page}:${title}`)) continue;
      out.push(`${topic.id}: SEARCH_INDEX in ui/src/settings/pages.ts has no row “${title}” on ${page}`);
      break;
    }
  }

  // Which page each component is, from the table the settings window draws them by.
  const table = readFileSync(join(SETTINGS, 'Settings.svelte'), 'utf8');
  const pageOf = new Map([...table.matchAll(/^\s+'?([a-z-]+)'?: (\w+Page),$/gm)].map((m) => [`${m[2]}.svelte`, m[1]]));
  for (const file of readdirSync(SETTINGS)) {
    const page = PAGES.find((p) => p.id === pageOf.get(file));
    if (!page) continue;
    const shells = page.desktop ? ['desktop'] : page.extension ? ['extension'] : ['desktop', 'extension', 'web'];
    const source = readFileSync(join(SETTINGS, file), 'utf8');
    const used = [...source.matchAll(/\s(help|pref)="([a-z0-9_.-]+)"/g)].map((m) => (m[1] === 'pref' ? `setting.${m[2]}` : m[2]));
    for (const id of new Set(used)) {
      const topic = help.topicById(id);
      if (!topic) {
        out.push(`${file}: “${id}” is not in the guide`);
        continue;
      }
      if (id in CONDITIONAL) continue;
      const missing = shells.filter((shell) => !help.availableOn(topic, shell));
      if (missing.length) out.push(`${file}: “${id}” is not in the guide on ${missing.join(' and ')}`);
    }
  }
  return out;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const found = await problems();
  for (const line of found) console.error(line);
  process.exit(found.length ? 1 : 0);
}

// What a search box offers before anything is typed, and how what is typed is ordered.

import type { IconName } from '../engine/icons.svelte';

/** Words the engine takes as a filter rather than text, as in wmpass-core's search.rs. */
const FLAGS = new Set(['weak', 'reused', 'breached', 'old', 'duplicate', 'pinned', 'favourite', 'favorite', 'hidden', 'trashed']);

/**
 * Whether a search has a word to rank by. One of only filters, such as `tag:work` or `weak`,
 * matches every item alike, so the list keeps its own order.
 */
export function ranks(query: string): boolean {
  const words = query.toLowerCase().match(/(?:"[^"]*"?|[^\s"])+/g) ?? [];
  return words.map((w) => w.replaceAll('"', '')).some((w) => w !== '' && !/[:<>]/.test(w) && !/^-./.test(w) && !FLAGS.has(w));
}

/** Whether a search is a name someone typed, rather than a filter or an address. */
export function isName(query: string): boolean {
  return !/[:<>]/.test(query);
}

/** The filters worth knowing about, under "Look for", the same as the phone's. */
export const QUERY_CHIPS: { label: string; query: string; icon: IconName }[] = [
  { label: 'Weak', query: 'weak', icon: 'gpp_maybe' },
  { label: 'Reused', query: 'reused', icon: 'swap_horiz' },
  { label: 'Has code', query: 'has:totp', icon: 'pin' },
  { label: 'Favorites', query: 'favourite', icon: 'star' },
  { label: 'Pinned', query: 'pinned', icon: 'keep' },
  { label: 'Changed recently', query: 'modified<30d', icon: 'schedule' },
  { label: 'Trash', query: 'trashed', icon: 'delete' },
];

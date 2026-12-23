// What was searched for lately, newest first. A search counts once it found something that was
// opened, so half-typed words do not pile up.
//
// The words can name sites and accounts, so they are kept inside the vault, sealed with
// everything else in it, and never in the plain settings. They go where the vault goes, under the
// same key as the phone's. A vault that keeps no settings of its own (an account held elsewhere, a
// nested vault, the desktop app's) keeps them only until it is left or locks.

import { pass } from '../engine/pass.svelte';

const KEY = 'search.recent';
const MAX = 8;
/** Longer than any search, so a pasted page is not kept. */
const LONGEST = 100;

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

class SearchHistory {
  items = $state.raw<string[]>([]);
  private handle = 0;
  /** One change at a time, so two quick ones both count. */
  private queue: Promise<unknown> = Promise.resolve();

  /** Reads what the vault holds, which another device may have added to. */
  load() {
    return this.run(() => undefined);
  }

  remember(query: string) {
    const text = query.trim();
    if (text.length < 2 || text.length > LONGEST) return Promise.resolve();
    return this.run((items) => [text, ...items.filter((q) => !same(q, text))].slice(0, MAX));
  }

  forget(query: string) {
    return this.run((items) => items.filter((q) => q !== query));
  }

  clear() {
    return this.run(() => []);
  }

  /** The vault is locked or left: nothing of it stays here. */
  reset() {
    this.items = [];
    this.handle = 0;
  }

  private run(change: (items: string[]) => string[] | undefined) {
    this.queue = this.queue.then(() => this.apply(change)).catch(() => undefined);
    return this.queue;
  }

  private async apply(change: (items: string[]) => string[] | undefined) {
    const handle = pass.handle;
    if (!handle) return this.reset();
    if (handle !== this.handle) this.items = [];
    this.handle = handle;
    const kept = pass.carriesSettings;
    let items = this.items;
    if (kept) {
      const held = (await pass.view<Record<string, unknown>>('prefs.synced'))[KEY];
      items = Array.isArray(held) ? held.filter((q): q is string => typeof q === 'string').slice(0, MAX) : [];
    }
    const next = change(items);
    // Locked or left while it was read.
    if (pass.handle !== handle) return;
    this.items = next ?? items;
    if (next && kept) await pass.syncSettings({ [KEY]: next });
  }
}

export const searchHistory = new SearchHistory();

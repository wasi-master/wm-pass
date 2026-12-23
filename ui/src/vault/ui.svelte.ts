// What the window is showing, and what a click on any of it does.

import { host } from '../engine/host';
import { consumeText, pass } from '../engine/pass.svelte';
import { ALL_TABS, prefs } from '../engine/prefs.svelte';
import { sentence, siteLine } from '../engine/text';
import type { Summary } from '../engine/types';
import { overlays } from '../parts/floating.svelte';
import { searchHistory } from './searchHistory.svelte';

export interface Editing {
  id: string | null;
  kind: string;
  presetPassword?: string;
  presetNote?: string;
  presetOtp?: string;
  presetTitle?: string;
}

class Ui {
  /** all, favourites, trash, shelf, codes, generator, health, settings, kind:x, folder:x or tag:x. */
  section = $state('all');
  /** The last section that was not Settings, for the way back. */
  private lastPlace = 'all';
  selected = $state<string | null>(null);
  /** More than one row chosen with the keyboard held. */
  multi = $state<string[]>([]);
  /** Choosing several without a keyboard: a plain click adds a row or takes it off. */
  selecting = $state(false);
  /** The sidebar, open over a narrow window. */
  drawer = $state(false);
  /** Items opened lately, newest first, only until the vault locks. */
  recents = $state.raw<string[]>([]);
  /** Counter-based codes on screen, by item. Each is used up already, so copying takes this one, not the next. */
  taken = $state<Record<string, string>>({});
  editing = $state<Editing | null>(null);
  query = $state('');
  searchResults = $state.raw<Summary[] | null>(null);
  width = $state(1000);
  showDetail = $state(false);
  searchFocus = $state(0);
  renamingFolder = $state<{ id: string; name: string } | null>(null);
  /** A tag being renamed, deleted or given a symbol on every item. */
  managingTag = $state<string | null>(null);
  /** Asked to stop by anything that would lose an edit. */
  editorDirty = false;

  get narrow() {
    return this.width < 720;
  }

  /** Whether the panel for several items is due, rather than one item's page. */
  get picking() {
    return this.selecting || this.multi.length > 1;
  }

  /** Starts choosing several, with one already chosen or none. */
  pick(ids: string[] = []) {
    this.selecting = true;
    this.multi = ids;
    this.editing = null;
    this.showDetail = false;
  }

  pickAll(ids: string[]) {
    this.multi = ids;
    this.editing = null;
    this.showDetail = false;
  }

  unpick() {
    this.multi = [];
    this.selecting = false;
  }

  /** The vault is closed: nothing of what was looked at stays. */
  forget() {
    this.unpick();
    this.drawer = false;
    this.recents = [];
    this.taken = {};
    searchHistory.reset();
  }

  go(section: string) {
    this.drawer = false;
    if (this.section === section) return;
    this.section = section;
    this.unpick();
    this.editing = null;
    this.showDetail = false;
    if (section.startsWith('settings')) return;
    this.lastPlace = section;
    // Settings are not sealed, so a tag, which can name anything, is not written down there.
    prefs.set('last_tab', section.startsWith('tag:') ? 'all' : section);
  }

  /** Back from Settings, to where that was. */
  leaveSettings() {
    this.go(this.lastPlace);
  }

  /** The first page of the sidebar. Never the shelf, which would ask for a password to begin with. */
  private get firstPlace() {
    return prefs.listOf('tabs').find((tab) => tab !== 'shelf' && ALL_TABS.includes(tab)) ?? 'all';
  }

  private isPlace(section: string) {
    if (section.startsWith('kind:')) return pass.entries.some((e) => `kind:${e.kind}` === section);
    if (section.startsWith('folder:')) return pass.folders.some((f) => `folder:${f.id}` === section);
    return section !== 'shelf' && ALL_TABS.includes(section);
  }

  private startedOn: string | null = null;

  /** Where the window opens, by Open on: the page in use last, or the first one. */
  start() {
    const last = prefs.v.start_tab === 'last' ? prefs.v.last_tab : '';
    const place = /^(kind|folder):/.test(last) || this.isPlace(last) ? last : this.firstPlace;
    this.startedOn = place;
    this.lastPlace = place;
    if (this.section === place) return;
    this.section = place;
    this.selected = null;
    this.editing = null;
    this.showDetail = false;
  }

  /** A type or folder that is gone gives way to the first page, once the lists can tell. */
  settleStart() {
    const place = this.startedOn;
    this.startedOn = null;
    if (place && this.section === place && !this.isPlace(place)) this.section = this.lastPlace = this.firstPlace;
  }

  open(id: string) {
    if (this.section !== 'all' && !this.isListSection(this.section)) this.section = 'all';
    // A search counts once it led to something.
    if (this.searchResults?.some((e) => e.id === id)) void searchHistory.remember(this.query);
    this.recents = [id, ...this.recents.filter((r) => r !== id)].slice(0, 8);
    this.selected = id;
    this.unpick();
    this.editing = null;
    this.showDetail = true;
  }

  isListSection(section: string) {
    return ['all', 'favourites', 'trash', 'shelf'].includes(section) || /^(kind|folder|tag):/.test(section);
  }

  add(kind: string, preset: Partial<Editing> = {}) {
    if (!this.isListSection(this.section)) this.section = 'all';
    this.selected = null;
    this.unpick();
    this.editing = { id: null, kind, ...preset };
    this.showDetail = true;
  }

  edit(id: string, kind: string) {
    this.selected = id;
    this.editing = { id, kind };
    this.showDetail = true;
  }

  async guard(run: () => void) {
    if (this.editing && this.editorDirty) {
      const yes = await overlays.ask({ title: 'Discard changes?', body: 'Your edits to this item will be lost.', action: 'Discard', danger: true });
      if (!yes) return;
      this.editorDirty = false;
    }
    run();
  }

  // ---- acting on an entry ----

  private get clearAfter() {
    return prefs.v.clipboard_seconds;
  }

  private copied(what: string) {
    const seconds = this.clearAfter;
    overlays.toast(seconds > 0 ? `${what} copied. Clears in ${seconds} seconds.` : `${what} copied.`, {
      action: 'Clear now',
      run: () => void host().clearClipboard(),
      ms: 3200,
    });
  }

  async copySecret(what: string, method: string, args: unknown) {
    try {
      await pass.copySecret(method, args, this.clearAfter);
      this.copied(what);
    } catch (failure: any) {
      overlays.toast(sentence(failure.message ?? 'That could not be copied.'));
    }
  }

  async copyPlain(what: string, value: string) {
    await host().copyText(value, false, 0);
    overlays.toast(`${what} copied.`);
  }

  copyPassword(id: string) {
    return this.copySecret('Password', 'entry.reveal', { id, field: 'password' });
  }

  /** The code on screen, or for a counter-based one that is not, the next: asking for it uses it up. */
  async copyCode(id: string) {
    const shown = this.taken[id];
    const entry = pass.entries.find((e) => e.id === id);
    if (!shown && entry && !entry.hotp) return this.copySecret('Code', 'otp.code', { id });
    try {
      if (shown) await host().copyText(shown, true, this.clearAfter);
      else await pass.copyNextCode(id, this.clearAfter);
      this.copied('Code');
    } catch (failure: any) {
      overlays.toast(sentence(failure.message ?? 'That could not be copied.'));
    }
  }

  /** Makes the next counter-based code and puts it on screen. */
  async nextCode(id: string) {
    try {
      const reply = await pass.change('otp.hotp_next', { id });
      this.taken = { ...this.taken, [id]: consumeText(reply.secret) };
      await pass.saveCounter('This code is good');
    } catch (failure: any) {
      overlays.toast(sentence(failure.message ?? 'That did not work.'));
    }
  }

  /** Takes an item's counter-based code off the screen. */
  dropCode(id: string) {
    const { [id]: _, ...rest } = this.taken;
    this.taken = rest;
  }

  async copyUsername(id: string) {
    const detail = await pass.detail(id);
    const field = detail.fields.find((f) => f.key === 'username' || f.key === 'user');
    if (field?.value) await this.copyPlain('Username', String(field.value));
    else overlays.toast('This item has no username.');
  }

  async openSite(id: string) {
    const detail = await pass.detail(id);
    for (const site of detail.sites) {
      const line = siteLine(site);
      if (line?.openable) {
        const url = line.openable.includes('://') ? line.openable : `https://${line.openable}`;
        await host().openUrl(url);
        return;
      }
    }
    overlays.toast('This item has no website.');
  }

  canDo(action: string, entry: Summary) {
    switch (action) {
      case 'password':
        return entry.has_password;
      case 'code':
        return entry.has_otp;
      case 'username':
        return entry.kind === 'login' || entry.kind === 'database';
      case 'open_site':
        return !!entry.site;
      case 'none':
        return false;
      default:
        return true;
    }
  }

  /**
   * What a copy button or a click on a row does for this item: the action chosen, or for a copy
   * the item cannot do, the next that it can. A code with no password copies the code, and a
   * login with neither its username.
   */
  effective(action: string, entry: Summary): string | null {
    if (this.canDo(action, entry)) return action;
    if (action !== 'password' && action !== 'code' && action !== 'username') return null;
    return ['password', 'code', 'username'].find((a) => this.canDo(a, entry)) ?? null;
  }

  perform(action: string, entry: Summary) {
    switch (action) {
      case 'password':
        return this.copyPassword(entry.id);
      case 'username':
        return this.copyUsername(entry.id);
      case 'code':
        return this.copyCode(entry.id);
      case 'open_site':
        return this.openSite(entry.id);
      case 'edit':
        return this.edit(entry.id, entry.kind);
      case 'open':
        return this.open(entry.id);
      case 'favourite':
        return pass.change('entry.common', { id: entry.id, favourite: !entry.favourite });
      case 'trash':
        return this.trash(entry.id, entry.title);
      default:
        return undefined;
    }
  }

  async trash(id: string, title: string) {
    await pass.change('entry.trash', { id });
    if (this.selected === id) this.selected = null;
    overlays.toast(`“${title}” moved to the trash.`, {
      action: 'Undo',
      run: () => void pass.change('entry.restore', { id }),
    });
  }

  async bulk(op: string, args: Record<string, unknown> = {}, ids: string[] = this.multi) {
    await pass.change('entries.bulk', { ids, op, ...args });
  }
}

export const ui = new Ui();

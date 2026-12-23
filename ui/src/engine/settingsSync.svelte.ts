// Settings that follow the vault. They travel inside it, so every way the vault syncs (the local
// network, a folder or server, a WM Pass server) carries them, and a copy of the file says nothing
// about them. Each value is written one key at a time and the later write wins, the same as an
// item's fields. Only the vault in this device's folder carries them: not an account held
// elsewhere, and not a vault opened from inside another.

import { pass } from './pass.svelte';
import { prefs, type PrefKey } from './prefs.svelte';

class SettingsSync {
  private running = false;
  private again = false;
  /**
   * Settings changed here that the vault has not taken yet, such as one changed while an account
   * or a nested vault is open. They go in before anything the vault holds is taken from it, or an
   * older value there would undo the change.
   */
  private waiting = new Set<PrefKey>();

  /** Hooks into the vault's reloads and the settings' writes. Call once, after both have loaded. */
  start() {
    prefs.onSet = (keys) => {
      for (const key of keys) if (prefs.syncs(key)) this.waiting.add(key);
      // Turning it back on takes what the vault holds.
      if (keys.includes('sync_settings') && !prefs.v.sync_settings) this.waiting.clear();
      if (keys.includes('sync_settings') && prefs.v.sync_settings) void this.pull();
      else void this.push();
    };
    pass.afterRefresh = () => void this.pull();
  }

  private get open() {
    return pass.carriesSettings;
  }

  /**
   * Takes what other devices left, then leaves anything this device has set that the vault has
   * never held, so the first device to sync brings its settings with it.
   */
  async pull() {
    if (!this.open || !prefs.v.sync_settings) return;
    if (this.running) {
      this.again = true;
      return;
    }
    this.running = true;
    try {
      do {
        this.again = false;
        await this.push();
        const held = await pass.view<Record<string, unknown>>('prefs.synced');
        prefs.applySynced(Object.fromEntries(Object.entries(held).filter(([key]) => !this.waiting.has(key as PrefKey))));
        for (const key of prefs.syncable) {
          if (prefs.syncs(key) && !(key in held) && prefs.v[key] !== prefs.defaultOf(key)) this.waiting.add(key);
        }
        await this.push();
      } while (this.again && this.open);
    } catch {
      // A vault that cannot take them now gets them on the next change.
    } finally {
      this.running = false;
    }
  }

  /** Leaves what waits in the vault, in one write. */
  private async push() {
    const keys = [...this.waiting].filter((key) => prefs.syncs(key));
    if (!this.open || !keys.length) return;
    const problem = await this.leave(keys);
    // One the vault will not take, such as themes too long to sync, must not hold back the rest.
    if (problem !== 'invalid') return;
    for (const key of keys) if ((await this.leave([key])) === 'invalid') this.waiting.delete(key);
  }

  /** Writes these settings into the vault. Answers what kind of refusal it met, or null. */
  private async leave(keys: PrefKey[]): Promise<string | null> {
    const values = Object.fromEntries(keys.map((key) => [key, prefs.v[key]]));
    try {
      await pass.syncSettings(values);
      // Changed again meanwhile, it still waits.
      for (const key of keys) if (prefs.v[key] === values[key]) this.waiting.delete(key);
      return null;
    } catch (failure: any) {
      // Locked meanwhile, for one. The next pull tries again.
      return failure?.code ?? 'failed';
    }
  }
}

export const settingsSync = new SettingsSync();

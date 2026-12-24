// The sealed copies of changes that could not be saved. A port of android/core/.../HeldCopies.kt.

import { host } from './host';

export const HELD = 'held';

/**
 * What came of changes that could not be saved, by the names of their vaults: the ones the change
 * is `back` in, those it is still `waiting` for until they are next opened, and those it could not
 * be put into.
 */
export interface PutBack {
  back: string[];
  waiting: string[];
  stuck: string[];
}

const within = <T>(run: Promise<T>, ms: number) => Promise.race([run, new Promise<void>((done) => setTimeout(done, ms))]);

/**
 * Each copy is a file in `held`, called by the name the core gives its vault, which looks random,
 * and a random ending, so that one waiting is not written over by the next. A copy that cannot be
 * written there either, as the disk is full, stays in memory and is tried again.
 */
export class HeldCopies {
  private inMemory = new Map<string, Uint8Array>();
  private retry: ReturnType<typeof setInterval> | null = null;

  constructor(private retryMs: () => number) {}

  private async names() {
    const files = await host().listFiles(HELD).catch(() => []);
    return [...new Set([...files.map((f) => f.name), ...this.inMemory.keys()])].sort();
  }

  async none() {
    return (await this.names()).length === 0;
  }

  /** The copies of the vault the core calls `name`. */
  async of(name: string) {
    return (await this.names()).filter((copy) => copy.startsWith(`${name}-`));
  }

  async read(copy: string) {
    return this.inMemory.get(copy) ?? host().readFile(`${HELD}/${copy}`);
  }

  /** Never fails, and does not wait long: a lock may be waiting for it. */
  async put(copy: string, sealed: Uint8Array) {
    this.inMemory.set(copy, sealed);
    this.retry ??= setInterval(() => {
      for (const waiting of this.inMemory.keys()) void this.write(waiting);
      this.stopWhenDone();
    }, this.retryMs());
    await within(this.write(copy), 3000);
    this.stopWhenDone();
  }

  async drop(copy: string) {
    this.inMemory.delete(copy);
    this.stopWhenDone();
    await host().removeFile(`${HELD}/${copy}`).catch(() => undefined);
  }

  async clear() {
    this.inMemory.clear();
    this.stopWhenDone();
    await host().removeFolder(HELD);
  }

  private stopWhenDone() {
    if (this.inMemory.size || !this.retry) return;
    clearInterval(this.retry);
    this.retry = null;
  }

  private async write(copy: string) {
    const sealed = this.inMemory.get(copy);
    if (!sealed) return;
    try {
      await host().writeFile(`${HELD}/${copy}`, sealed);
    } catch {
      return;
    }
    const now = this.inMemory.get(copy);
    if (now === sealed) this.inMemory.delete(copy);
    // Dropped while it was written: then the file goes too.
    else if (!now) await host().removeFile(`${HELD}/${copy}`).catch(() => undefined);
  }
}

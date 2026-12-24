// Vaults that live somewhere else: a KeePass file where it is, or a Bitwarden-compatible server.
// The list holds no secret. An offline copy of a server account is encrypted as that server's is.

import { host } from '../engine/host';
import { pass } from '../engine/pass.svelte';
import { sentence } from '../engine/text';
import { overlays } from '../parts/floating.svelte';
import { keepassAnswer } from './hardware';
import { online } from './net.svelte';

export interface AccountRef {
  id: string;
  kind: 'kdbx' | 'bitwarden';
  label: string;
  server: string;
  region: string;
  email: string;
  /** Where a KeePass file is. Empty when the app keeps the only copy itself. */
  uri: string;
  /** False until it has been signed in to once, so the door can offer to fix a setup that never worked. */
  opened?: boolean;
}

/** Where an account lives, in a few words. */
export function accountHost(ref: AccountRef): string {
  if (ref.kind === 'kdbx') return 'KeePass file';
  if (ref.server) return URL.canParse(ref.server) ? new URL(ref.server).host : ref.server;
  return ref.region === 'eu' ? 'bitwarden.eu' : 'bitwarden.com';
}

/** A server's address as it is kept. Accounts added by earlier versions can end in a slash. */
export function serverAddress(typed: string): string {
  return typed.trim().replace(/\/+$/, '');
}

/** Whether two setups reach the same account, whatever each is called. */
export function sameAccount(a: AccountRef, b: AccountRef): boolean {
  return serverAddress(a.server) === serverAddress(b.server) && a.region === b.region && a.email === b.email && a.uri === b.uri;
}

const SETTINGS = 'accounts';
const FOLDER = 'accounts';

function base64(bytes: Uint8Array) {
  let text = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) text += String.fromCharCode(...bytes.subarray(i, i + step));
  return btoa(text);
}

/**
 * Where this runs, so Bitwarden's sign-in emails name the right kind of device. The desktop app's
 * engine knows its system already; in a browser it is wasm and cannot tell.
 */
function platform() {
  if (host().kind === 'desktop') return '';
  // Most of these also say Chrome or Safari, so the more particular ones come first.
  const browsers: [string, RegExp][] = [
    ['edge', /Edg\//],
    ['opera', /OPR\//],
    ['vivaldi', /Vivaldi/],
    ['duckduckgo', /DuckDuckGo|Ddg\//],
    ['firefox', /Firefox\//],
    ['chrome', /Chrome\//],
    ['safari', /Safari\//],
  ];
  const browser = browsers.find(([, test]) => test.test(navigator.userAgent))?.[0] ?? 'other';
  return `${browser}-${host().kind === 'extension' ? 'extension' : 'browser'}`;
}

/** Words for a server that did not answer. A page can reach only servers that allow it, and the browser does not say when that is why. */
export function serverProblem(failure: any, tried = online()): string {
  const said = sentence(failure?.message ?? '') || 'The server could not be reached.';
  return failure?.code === 'network' && tried && host().kind === 'web' ? `${said} A server has to allow requests from this page before it can be used here.` : said;
}

class Accounts {
  list = $state.raw<AccountRef[]>([]);
  /** How the last trip to a server went: null for fine, or words to show. */
  syncProblem = $state<string | null>(null);
  private device = '';
  /** The account opened last, to have it chosen at the door when this device has no vault of its own. */
  private last = '';
  /** The account just added, for the door to have ready the next time it shows. */
  private signInNextId: string | null = null;

  signInNext(id: string) {
    this.signInNextId = id;
  }

  takeSignInNext(): AccountRef | null {
    const id = this.signInNextId;
    this.signInNextId = null;
    return this.list.find((a) => a.id === id) ?? null;
  }

  /** The account the door starts on when there is no vault here to unlock: the last one opened. */
  preferred(): AccountRef | null {
    return this.list.find((a) => a.id === this.last) ?? this.list[0] ?? null;
  }

  async load() {
    const raw = await host().loadSettings(SETTINGS);
    if (!raw) return;
    try {
      const parsed = JSON.parse(raw);
      this.list = parsed.list ?? [];
      this.device = parsed.device ?? '';
      this.last = parsed.last ?? '';
    } catch {
      // A damaged list costs the names, not the vaults.
    }
  }

  private async store() {
    await host().saveSettings(SETTINGS, JSON.stringify({ list: this.list, device: this.device, last: this.last }));
  }

  private deviceId() {
    if (!this.device) {
      this.device = crypto.randomUUID();
      void this.store();
    }
    return this.device;
  }

  async add(ref: AccountRef) {
    this.list = [...this.list.filter((a) => a.id !== ref.id), ref];
    await this.store();
  }

  /** Changes an account in the list. An offline copy from another address or email goes, as it would not open with these. */
  async update(ref: AccountRef) {
    const old = this.list.find((a) => a.id === ref.id);
    if (!old) return this.add(ref);
    if (!sameAccount(old, ref)) {
      await host().removeFile(`${FOLDER}/${ref.id}.cache`);
      await pass.dropHeldAccount(ref.id);
    }
    this.list = this.list.map((a) => (a.id === ref.id ? ref : a));
    await this.store();
  }

  /**
   * Whether a Bitwarden-compatible server answers at this address, before the account is kept.
   * Null when it does, or the words to show. It cannot tell whether the email has an account. The
   * person asked for it, so it runs with network features off too, and leaves them off.
   */
  async checkServer(server: string, region: string, email: string): Promise<string | null> {
    try {
      await pass.engine('bitwarden.check', { server, region, email }, { online: true });
      return null;
    } catch (failure: any) {
      return serverProblem(failure, true);
    }
  }

  async remove(id: string) {
    this.list = this.list.filter((a) => a.id !== id);
    await this.store();
    await host().removeFile(`${FOLDER}/${id}.cache`);
    await host().removeFile(`${FOLDER}/${id}.bak`);
    await host().removeFile(`${FOLDER}/${id}.kdbx`);
    await pass.dropHeldAccount(id);
  }

  /** On a wipe: no sign of them remains, offline copies included. */
  async forget() {
    this.list = [];
    this.device = '';
    this.last = '';
    await host().saveSettings(SETTINGS, '');
    await host().removeFolder(FOLDER);
  }

  newId() {
    return crypto.randomUUID().slice(0, 12);
  }

  /** Keeps a chosen file for a shell that cannot reach it again later. */
  async keepFile(id: string, bytes: Uint8Array) {
    await host().writeFile(`${FOLDER}/${id}.kdbx`, bytes);
  }

  private async readKdbx(ref: AccountRef) {
    const outside = host().outside;
    return ref.uri && outside ? outside.read(ref.uri) : host().readFile(`${FOLDER}/${ref.id}.kdbx`);
  }

  private async writeKdbx(ref: AccountRef, bytes: Uint8Array) {
    const outside = host().outside;
    if (ref.uri && outside) await outside.write(ref.uri, bytes);
    else await host().writeFile(`${FOLDER}/${ref.id}.kdbx`, bytes);
  }

  /** Opens a KeePass file in place. It stays where it is and is written back on each save. */
  private async openKdbx(ref: AccountRef, password: Uint8Array, keyFile: Uint8Array | null, slot: 0 | 1 | 2) {
    const data = await this.readKdbx(ref);
    // A YubiKey answers this file's challenge; the answer then goes in with the password.
    const answer = slot ? await keepassAnswer(data, slot) : null;
    const blobs = [data, ...(keyFile ? [keyFile] : []), ...(answer ? [answer] : [])];
    const reply = await pass
      .engine('kdbx.open', { name: ref.label, response: !!answer }, { secret: password, blobs })
      .finally(() => answer?.fill(0));
    await pass.adoptAccount(ref.id, reply, async (bytes) => {
      // The last good copy stays here, encrypted as the file itself is, in case the write is cut off.
      await host().writeFile(`${FOLDER}/${ref.id}.bak`, data);
      await this.writeKdbx(ref, bytes);
    });
    if (reply.json.kdbx_upgrade) {
      overlays.toast(
        'This file is in the older KDBX 3 format. The first change saved rewrites it as KDBX 4, which KeePass 2.35 or later, KeePassXC 2.3 or later, KeePassDX and Strongbox open. WM Pass keeps a copy of the file as it was.',
        { ms: 12000 },
      );
    }
  }

  /**
   * Signs in to a Bitwarden-compatible server, or opens the offline copy if there is one. `code` is
   * a two-step code, or with `deviceCode` the one Bitwarden emails to confirm a new device.
   * A copy that a lock left because it could not be saved is ahead of the offline one.
   */
  private async openBitwarden(ref: AccountRef, password: Uint8Array, code: string | null, deviceCode: boolean) {
    if (!host().network) throw Object.assign(new Error('This shell cannot reach a server.'), { code: 'network' });
    const cachePath = `${FOLDER}/${ref.id}.cache`;
    const hasCache = (await host().listFiles(FOLDER)).some((f) => f.name === `${ref.id}.cache`);
    const held = await pass.heldAccount(ref.id);
    const sealed = held ?? (hasCache && !code ? await host().readFile(cachePath) : null);
    const reply =
      sealed
        ? await pass.engine(
            'bitwarden.open_cached',
            { server: ref.server, region: ref.region, cache: base64(sealed) },
            { secret: password, online: online() },
          )
        : await pass.engine(
            'bitwarden.login',
            { server: ref.server, region: ref.region, email: ref.email, device: this.deviceId(), platform: platform(), ...(code ? { [deviceCode ? 'device_code' : 'code']: code } : {}) },
            { secret: password, online: online() },
          );
    await pass.adoptAccount(ref.id, reply, (bytes) => host().writeFile(cachePath, bytes), !!held);
    pass.afterAccountSave = () => this.syncNow();
    if (hasCache || held) void this.syncNow();
    else await pass.flush();
  }

  /** Takes local changes to the server and brings its changes back. Failing leaves them queued. */
  async syncNow() {
    try {
      await pass.net('remote.sync', online());
      await pass.reload();
      this.syncProblem = null;
    } catch (failure: any) {
      this.syncProblem = serverProblem(failure);
    }
  }

  async open(ref: AccountRef, password: Uint8Array, options: { keyFile?: Uint8Array | null; slot?: 0 | 1 | 2; code?: string | null; deviceCode?: boolean } = {}) {
    await (ref.kind === 'kdbx'
      ? this.openKdbx(ref, password, options.keyFile ?? null, options.slot ?? 0)
      : this.openBitwarden(ref, password, options.code ?? null, options.deviceCode ?? false));
    const unopened = this.list.some((a) => a.id === ref.id && a.opened === false);
    if (unopened) this.list = this.list.map((a) => (a.id === ref.id ? { ...a, opened: true } : a));
    if (unopened || this.last !== ref.id) {
      this.last = ref.id;
      await this.store();
    }
  }
}

export const accounts = new Accounts();

/** Nothing to unlock at all: no vault in this folder and no KeePass file or server account either. */
export function nothingToUnlock() {
  return pass.state.kind === 'none' && accounts.list.length === 0;
}
pass.onWipe.push(() => void accounts.forget());

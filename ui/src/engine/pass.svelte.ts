// The vaults on this device, for every screen. A port of android/core/.../Pass.kt, so a folder of
// vault files means the same thing on every platform.

import { HeldCopies, type PutBack } from './held';
import { host } from './host';
import { prefs } from './prefs.svelte';
import { bytesOf, consumeText, decodeReply, encodeRequest, EngineError, type Reply } from './frame';
import { isVaultFile, makeBundle, unzip } from './bundle';
import { sentence } from './text';
import type {
  CompareView,
  Detail,
  FolderView,
  HealthView,
  KindSpec,
  LockState,
  MatchRow,
  NeededFactor,
  OtpRow,
  PresetView,
  SlotView,
  StrengthView,
  Summary,
  UnlockResult,
  VaultInfo,
} from './types';

const VAULTS = 'vaults';
const LINKED = 'linked';
const BLOBS = 'blobs';
const DOOR = 'door';

function randomHex(bytes: number) {
  const raw = crypto.getRandomValues(new Uint8Array(bytes));
  return Array.from(raw, (b) => b.toString(16).padStart(2, '0')).join('');
}

interface HeldNames {
  held: string;
  linked: { file: string; name: string; shared: boolean; held: string }[];
}

interface DoorState {
  device: number;
  fails: number;
  retry_at: number;
  seen: Record<string, number>;
}

class PassStore {
  state = $state<LockState>({ kind: 'none' });
  entries = $state.raw<Summary[]>([]);
  folders = $state.raw<FolderView[]>([]);
  /** Rises on every change, for screens that hold a detail view. */
  revision = $state(0);
  /** An older copy came back: the vault's own file, or one from a sync location. Shown once, by App. */
  rollback = $state<'file' | 'sync' | null>(null);
  /** What became of changes that could not be saved before a lock. Shown once, by App. */
  putBack = $state<PutBack | null>(null);
  /** The account behind what is open, if it is not a vault in this folder. */
  account = $state<string | null>(null);
  /** The name of the nested or shared vault in use. */
  child = $state<string | null>(null);
  /** Whether what is open is the desktop app's vault, which the app saves. */
  desktop = $state(false);

  handle = 0;
  file: string | null = null;
  private door: DoorState = { device: 0, fails: 0, retry_at: 0, seen: {} };
  /** The door's file as last read or written, to notice another program writing it. */
  private doorText: string | null = null;
  private doorTurn: Promise<unknown> = Promise.resolve();
  private saveTimer: ReturnType<typeof setTimeout> | null = null;
  /** Sites off the list asked this run, by domain: the page they named, or null for none. */
  private changeAsked = new Map<string, string | null>();
  /** One write at a time to each place, kept apart so that one that hangs holds up no other. */
  private writing = new Map<string, Promise<unknown>>();
  private accountWriter: ((bytes: Uint8Array) => Promise<void>) | null = null;
  private childWriter: ((bytes: Uint8Array) => Promise<void>) | null = null;
  private childBefore: (() => Promise<void>) | null = null;
  private outer: { handle: number; file: string | null; state: LockState; known: string | null } | null = null;
  /** What a linked vault's file held when it was last read, to tell a later change by. */
  private linkedRead: { id: string; hash: string } | null = null;
  /** Called after an account has saved, to take its changes to a server if it has one. */
  afterAccountSave: (() => Promise<void>) | null = null;
  /** Called after the vault in this folder has saved, for a sync that follows it. */
  afterSave: (() => void) | null = null;
  /** Also called after the vault in this folder has saved, for more than one listener. */
  onSaved: (() => void)[] = [];
  /** Called after the lists reload, which follows every change and every merge. */
  afterRefresh: (() => void) | null = null;
  /** Run on a wipe, so what the app keeps beside the vault goes too. */
  onWipe: (() => void)[] = [];
  /** How long to wait after a change before writing. The extension's popup can vanish at any moment. */
  saveDelayMs = 350;
  /** How long after a save that failed the next one is tried. */
  retrySaveMs = 30_000;
  /** How long a lock waits for a change to be saved. */
  lockWaitMs = 5_000;
  private held = new HeldCopies(() => this.retrySaveMs);
  /** The held copies each open vault has in it, or gave: they go once that vault is saved. */
  private copiesOf = new Map<number, string[]>();
  /** The copies that could not be put back, and the ones whose wait has been told of. */
  private stuckCopies: string[] = [];
  private toldWaiting = new Set<string>();
  /** Counts the locks, for telling that one came in between. */
  private locks = 0;
  private locking: Promise<void> | null = null;
  /** The vault file as last read or written, by its hash, to notice another program writing it. */
  private known: string | null = null;
  private watch: ReturnType<typeof setInterval> | null = null;

  get device() {
    return this.door.device;
  }

  async init() {
    await this.checkWait();
    if (!this.door.device) await this.changeDoor((door) => (door.device ||= crypto.getRandomValues(new Uint32Array(1))[0] || 1));
    await this.refreshDoorState();
    const open = await host().attach?.();
    if (open) {
      this.adopt(open.handle, open.file, open.name, open.read_only);
      await this.refresh();
    }
  }

  /**
   * Takes in the door as another program left it. The terminal app shares its file, and so does
   * another tab in a browser. A wait still ahead holds, whichever of the two began it.
   */
  private async readDoor() {
    const raw = await host().loadSettings(DOOR).catch(() => null);
    if (!raw || raw === this.doorText) return;
    this.doorText = raw;
    try {
      const found: Partial<DoorState> = JSON.parse(raw);
      this.door = {
        ...this.door,
        ...found,
        device: found.device || this.door.device,
        retry_at: Math.max(found.retry_at ?? 0, this.door.retry_at),
      };
    } catch {
      // A damaged file costs the throttle's count, nothing else.
    }
  }

  /** Changes the door as its file stands now, so what another program wrote there is kept. */
  private changeDoor(edit: (door: DoorState) => void) {
    const run = this.doorTurn.then(async () => {
      await this.readDoor();
      edit(this.door);
      const text = JSON.stringify(this.door);
      await host().saveSettings(DOOR, text);
      this.doorText = text;
    });
    this.doorTurn = run.catch(() => undefined);
    return run;
  }

  private async vaultFiles() {
    const files = await host().listFiles(VAULTS);
    return files.filter((f) => !f.name.startsWith('.')).sort((a, b) => (a.name < b.name ? -1 : 1));
  }

  private async refreshDoorState() {
    this.state = (await this.vaultFiles()).length === 0 ? { kind: 'none' } : { kind: 'locked' };
  }

  // ---- calls ----

  async engine<T = any>(
    method: string,
    args?: unknown,
    options: { handle?: number; secret?: Uint8Array | null; blobs?: Uint8Array[]; online?: boolean } = {},
  ): Promise<Reply<T>> {
    const frame = encodeRequest(
      { method, handle: options.handle ?? 0, args: args ?? {}, now_ms: Date.now(), online: options.online ?? false },
      options.secret,
      options.blobs ?? [],
    );
    const reply = await host().call(frame);
    frame.fill(0);
    return decodeReply<T>(reply);
  }

  async view<T = any>(method: string, args?: unknown, options: { secret?: Uint8Array | null; blobs?: Uint8Array[] } = {}): Promise<T> {
    return (await this.engine<T>(method, args, { handle: this.handle, ...options })).json;
  }

  /** A call on the open vault that may use the network, if the person has allowed that. */
  async net<T = any>(method: string, online: boolean, args?: unknown, secret?: Uint8Array | null): Promise<Reply<T>> {
    return this.engine<T>(method, args, { handle: this.handle, secret, online });
  }

  /** Any call that changes the vault. Refreshes the lists and schedules a save. */
  async change<T = any>(method: string, args?: unknown, options: { secret?: Uint8Array | null; blobs?: Uint8Array[] } = {}): Promise<Reply<T>> {
    const reply = await this.engine<T>(method, args, { handle: this.handle, ...options });
    const gone = (reply.json as any)?.delete_blobs;
    if (Array.isArray(gone)) this.dropBlobs(gone);
    await this.refresh();
    this.scheduleSave();
    return reply;
  }

  private kdfMemoryCache = 0;

  /** Memory for the password hash, by what this machine can spare. */
  private async kdfMemoryKib() {
    if (!this.kdfMemoryCache) {
      const gib = await host().memoryGib();
      this.kdfMemoryCache = host().kind === 'desktop' ? (gib >= 6 ? 256 : gib >= 4 ? 128 : 64) * 1024 : 64 * 1024;
    }
    return this.kdfMemoryCache;
  }

  // ---- the door ----

  /** Makes the first vault, with chaff files beside it so the folder gives nothing away. */
  async create(name: string, password: Uint8Array) {
    const memory = await this.kdfMemoryKib();
    const reply = await this.engine('vault.create', { name, kdf: { m_kib: memory } }, { secret: password });
    this.adopt(reply.json.handle, `${VAULTS}/${randomHex(16)}`, name, false);
    await this.saveNow();
    // One decoy that never changes, so a hidden vault's unchanging file is nothing unusual. Its
    // partner is made by saveNow and keeps pace with this vault.
    const length = (await host().readFile(this.file!)).length;
    await this.writeChaff(`${VAULTS}/${randomHex(16)}`, length);
    await this.refresh();
  }

  /** Adds a vault with its own password. The door shows no sign of it. */
  async createHidden(name: string, password: Uint8Array) {
    const reply = await this.engine('vault.create', { name, same_kdf_as: this.handle }, { secret: password });
    const hiddenHandle = reply.json.handle;
    const saved = await this.engine('vault.save', {}, { handle: hiddenHandle });
    const path = `${VAULTS}/${randomHex(16)}`;
    await host().writeFile(path, saved.blobs[0]);
    await this.engine('vault.lock', {}, { handle: hiddenHandle });
    await host().coverFile(path);
  }

  private async writeChaff(path: string, fileLength: number) {
    const reply = await this.engine('vault.chaff', { file_len: fileLength, same_kdf_as: this.handle }, { handle: this.handle });
    await host().writeFile(path, reply.blobs[0]);
  }

  /** Keeps the folder from saying which file is the vault. */
  private async coverTracks(savedLength: number) {
    const { name } = (await this.engine('vault.chaff_name', {}, { handle: this.handle })).json;
    const files = await this.vaultFiles();
    const decoy = files.find((f) => f.name === name);
    if (decoy?.size !== savedLength) await this.writeChaff(`${VAULTS}/${name}`, savedLength);
    for (const f of await this.vaultFiles()) await host().coverFile(`${VAULTS}/${f.name}`);
  }

  private adopt(handle: number, file: string, name: string, readOnly: boolean) {
    this.handle = handle;
    this.file = file;
    this.known = null;
    this.state = { kind: 'unlocked', name, file, readOnly };
    host().stateChanged?.({ unlocked: true, name, handle, file, read_only: readOnly });
    this.watchFile();
  }

  // ---- other programs writing the same file ----

  private async hashOf(bytes: Uint8Array) {
    const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as BufferSource));
    return Array.from(digest, (b) => b.toString(16).padStart(2, '0')).join('');
  }

  /**
   * On a computer, the terminal app and `wmpass` open this same folder. Every file here keeps
   * one time on purpose, so a change shows only in what the file holds: it is read every few
   * seconds and merged in when it differs from what this app last read or wrote.
   */
  private watchFile() {
    this.stopWatching();
    if (host().kind !== 'desktop') return;
    this.watch = setInterval(() => {
      void this.inTurn(() => this.takeOutsideChanges()).catch(() => undefined);
    }, 3000);
  }

  private stopWatching() {
    if (this.watch) clearInterval(this.watch);
    this.watch = null;
  }

  /** Merges in the file if another program wrote it since. Returns whether anything came in. */
  private async takeOutsideChanges() {
    const file = this.file;
    // A shared vault's file is a copy of the one at its place, which `childBefore` merges in.
    if (!this.handle || !file || this.childBefore || this.accountWriter) return false;
    let bytes: Uint8Array;
    try {
      bytes = await host().readFile(file);
    } catch {
      return false;
    }
    const hash = await this.hashOf(bytes);
    if (this.known === null) {
      this.known = hash;
      return false;
    }
    if (hash === this.known || file !== this.file) return false;
    const name = file.split('/').pop()!;
    await this.engine('vault.merge', { seen_generation: this.door.seen[name] ?? 0 }, { handle: this.handle, blobs: [bytes] });
    this.known = hash;
    await this.refresh();
    return true;
  }

  /** When the door next takes a password or quick unlock, or 0, as last known. */
  retryAt() {
    return this.door.retry_at > Date.now() ? this.door.retry_at : 0;
  }

  /** The same, after a look at whether another program has begun a wait since. */
  async checkWait() {
    const run = this.doorTurn.then(() => this.readDoor());
    this.doorTurn = run;
    await run;
    return this.retryAt();
  }

  private async noteFailure() {
    await this.changeDoor((door) => {
      door.fails += 1;
      // Five free tries, then thirty seconds doubling up to fifteen minutes.
      const wait = door.fails <= 5 ? 0 : Math.min(30_000 * 2 ** Math.min(door.fails - 6, 5), 900_000);
      door.retry_at = Math.max(this.retryAt(), wait === 0 ? 0 : Date.now() + wait);
    });
    return this.door.retry_at;
  }

  private noteSuccess() {
    return this.changeDoor((door) => {
      door.fails = 0;
      // Zero, unless another program began a wait while this password was being tried.
      door.retry_at = this.retryAt();
    });
  }

  /** Refuses every way in for an hour. */
  private refuseForAnHour() {
    return this.changeDoor((door) => (door.retry_at = Date.now() + 3_600_000));
  }

  async unlock(password: Uint8Array, factors: { kind: string; bytes: Uint8Array }[] = []): Promise<UnlockResult> {
    const wait = await this.checkWait();
    if (wait) return { kind: 'waiting', retryAtMs: wait };
    const files = await this.vaultFiles();
    const blobs = [...factors.map((f) => f.bytes)];
    for (const f of files) blobs.push(await host().readFile(`${VAULTS}/${f.name}`));
    const reply = await this.engine('vault.open', { factors: factors.map((f) => f.kind) }, { secret: password, blobs });
    const obj = reply.json;
    switch (obj.outcome) {
      case 'opened': {
        const late = await this.cameTooLate(obj.handle);
        if (late) return late;
        await this.noteSuccess();
        const target = `${VAULTS}/${files[obj.index].name}`;
        this.adopt(obj.handle, target, obj.name, obj.read_only === true);
        this.known = await this.hashOf(blobs[factors.length + obj.index]);
        await this.afterOpen(files[obj.index].name, obj.generation);
        return { kind: 'opened' };
      }
      case 'duress':
        if (obj.action === 'wipe') {
          await this.wipe();
          // Indistinguishable from a mistyped password.
          return { kind: 'wrong', retryAtMs: 0 };
        }
        await this.refuseForAnHour();
        return { kind: 'hard_locked' };
      case 'needs_factor':
        return { kind: 'needs_factor', factors: obj.factors as NeededFactor[] };
      default:
        return { kind: 'wrong', retryAtMs: await this.noteFailure() };
    }
  }

  /**
   * Opens with a key the system's keyring or a passkey holds. The key never reaches this page.
   * Null when no vault here has one. A wait holds this back too, whatever began it: a door that
   * refused only passwords would show that a lockout password was typed.
   */
  async unlockQuick(): Promise<UnlockResult | null> {
    const wait = await this.checkWait();
    if (wait) return { kind: 'waiting', retryAtMs: wait };
    const quick = host().quick;
    if (!quick) return null;
    for (const f of await this.vaultFiles()) {
      if (!(await quick.enrolled(f.name))) continue;
      const path = `${VAULTS}/${f.name}`;
      const bytes = await host().readFile(path);
      const obj = decodeReply(await quick.open(f.name, bytes)).json;
      if (obj?.error) throw new EngineError(obj.error.code, obj.error.message);
      const late = await this.cameTooLate(obj.handle);
      if (late) return late;
      await this.noteSuccess();
      this.adopt(obj.handle, path, obj.name, obj.read_only === true);
      this.known = await this.hashOf(bytes);
      await this.afterOpen(f.name, obj.generation);
      return { kind: 'opened' };
    }
    return null;
  }

  /** Whether quick unlock could work for a file on this device. */
  async quickFiles() {
    const quick = host().quick;
    if (!quick || !(await quick.available())) return [];
    const out: string[] = [];
    for (const f of await this.vaultFiles()) if (await quick.enrolled(f.name)) out.push(f.name);
    return out;
  }

  /** A panic while the password was being tried goes before it: what has opened closes again. */
  private async cameTooLate(handle: number): Promise<UnlockResult | null> {
    const wait = this.retryAt();
    if (!wait) return null;
    await this.engine('vault.lock', {}, { handle }).catch(() => undefined);
    return { kind: 'waiting', retryAtMs: wait };
  }

  private async afterOpen(name: string, generation: number) {
    const seen = this.door.seen[name] ?? 0;
    if (generation < seen) this.rollback = 'file';
    // An older one is noted too, so its owner hears of it once and not at every unlock.
    if (generation !== seen) await this.changeDoor((door) => (door.seen[name] = generation));
    const swept = (await this.engine('vault.sweep', {}, { handle: this.handle })).json;
    this.dropBlobs(swept.delete_blobs ?? []);
    if (swept.removed) this.scheduleSave();
    await this.takeBack();
    await this.refresh();
  }

  /**
   * Forgets every key, whatever happens. A change not saved yet gets `lockWaitMs` to be. One that
   * still is not, as its place cannot be reached or the disk is full, stays behind sealed and goes
   * back in at the next unlock.
   */
  lock(): Promise<void> {
    this.locking ??= this.lockWithin(this.lockWaitMs).finally(() => (this.locking = null));
    return this.locking;
  }

  private async lockWithin(wait: number) {
    if (this.desktop) {
      this.leaveDesktop();
      return;
    }
    const before = this.locks;
    this.stopWatching();
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    // The vault in this folder is always written, which counts its saves. A place elsewhere is only
    // gone to with something for it.
    if (wait > 0 && (this.carriesSettings || (await this.unsaved(this.handle)))) {
      await Promise.race([this.queueSave().catch(() => undefined), new Promise((done) => setTimeout(done, wait))]);
    }
    if (this.locks === before) {
      const around = this.outer;
      await this.hold(this.handle, this.file, around?.handle ?? null, this.account);
      if (around) await this.hold(around.handle, around.file, null, null);
    }
    // Another lock did not wait, as in a panic, and the door may have been opened again since.
    if (this.locks !== before) return;
    this.locks += 1;
    try {
      await host().lockAll();
    } finally {
      this.letGo();
      this.state = { kind: 'locked' };
      await this.refreshDoorState().catch(() => undefined);
      host().stateChanged?.({ unlocked: false, name: '' });
    }
  }

  /** Lets go of everything about what was open. */
  private letGo() {
    this.handle = 0;
    this.file = null;
    this.known = null;
    this.outer = null;
    this.childWriter = null;
    this.childBefore = null;
    this.accountWriter = null;
    this.afterAccountSave = null;
    this.copiesOf.clear();
    this.stuckCopies = [];
    this.child = null;
    this.account = null;
    this.putBack = null;
    this.entries = [];
    this.folders = [];
  }

  /**
   * A panic: locked at once, and every password refused for an hour. While this shows the desktop
   * app's vault, that app does the same. A change not saved yet is kept as in `lock`, with no try
   * at saving it first. Says what did not work besides the lock: `desktop` for an app that has gone
   * away, or is too old to know how, and `wait` for an hour that could not be written down.
   */
  async panic(): Promise<'desktop' | 'wait' | null> {
    const told = !this.desktop || (await Promise.race([host().link!.panicDesktop().catch(() => false), new Promise<false>((done) => setTimeout(done, 5000, false))]));
    let kept = true;
    try {
      // The wait first, so the door that opens on locking already shows it.
      await this.refuseForAnHour().catch(() => (kept = false));
    } finally {
      await this.lockWithin(0);
    }
    return !told ? 'desktop' : kept ? null : 'wait';
  }

  async wipe() {
    this.stopWatching();
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    this.locks += 1;
    await host().lockAll();
    const files = await this.vaultFiles().catch(() => []);
    await host().removeFolder(VAULTS);
    await host().removeFolder(BLOBS);
    await host().removeFolder(LINKED);
    await this.held.clear();
    await this.changeDoor((door) => Object.assign(door, { fails: 0, retry_at: 0, seen: {} }));
    for (const run of this.onWipe) {
      try {
        run();
      } catch {
        // Everything else still has to go.
      }
    }
    await Promise.all(files.map((f) => this.forgetQuick(f.name)));
    this.letGo();
    this.toldWaiting.clear();
    this.state = { kind: 'none' };
    host().stateChanged?.({ unlocked: false, name: '' });
  }

  /**
   * Drops the key quick unlock keeps for a vault file that is gone. Asked for whether or not there
   * seems to be one, since a keyring that is not ready says no either way, and not waited for
   * long, since one that hangs must not hold up the rest.
   */
  private async forgetQuick(name: string) {
    const gone = host().quick?.forget(name, true);
    await Promise.race([gone?.catch(() => undefined), new Promise((done) => setTimeout(done, 3000))]);
  }

  // ---- saving ----

  private scheduleSave(after = this.saveDelayMs) {
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => void this.queueSave().catch(() => undefined), after);
  }

  /** Runs once whatever is being written to where the open vault is kept is done. */
  private inTurn<T>(work: () => Promise<T>): Promise<T> {
    const place = this.file ?? this.account ?? '';
    const run = (this.writing.get(place) ?? Promise.resolve()).then(work);
    this.writing.set(place, run.catch(() => undefined));
    return run;
  }

  /** Saves in its turn, and rejects if that fails. It is tried again later then. */
  private queueSave() {
    const active = this.handle;
    return this.inTurn(async () => {
      // Locked, or gone into another vault, while an earlier write here went on.
      if (!active || this.handle !== active) return;
      try {
        await this.saveNow();
      } catch (failure) {
        if (this.handle === active) {
          // The page may be closed, or the vault locked from outside it, before the next try works.
          await this.hold(active, this.file, this.outer?.handle ?? null, this.account);
          if (!this.saveTimer && !(this.state.kind === 'unlocked' && this.state.readOnly)) this.scheduleSave(this.retrySaveMs);
        }
        throw failure;
      }
    });
  }

  private async saveNow() {
    const active = this.handle;
    if (!active) return;
    // Before the save, which may have started ahead of one taken out while it runs.
    const gone = this.forgotten.filter((link) => link.handle === active);
    if (this.childWriter) {
      if (this.childBefore) {
        // Its place may take long to answer, or never do.
        await this.hold(active, this.file, this.outer?.handle ?? null, null);
        await this.childBefore().catch(() => undefined);
      } else await this.takeOutsideChanges().catch(() => false);
      if (this.handle !== active) return;
      const reply = await this.engine('vault.save', {}, { handle: active });
      await this.childWriter(reply.blobs[0]);
      if (this.handle !== active) return;
      this.known = await this.hashOf(reply.blobs[0]);
      await this.saved(active);
      await this.deleteDropped(reply.json.blobs);
      await this.deleteForgotten(gone);
      await this.refresh();
      return;
    }
    if (this.accountWriter) {
      const reply = await this.engine('remote.save', {}, { handle: active });
      await this.accountWriter(reply.blobs[0]);
      if (this.handle !== active) return;
      await this.saved(active);
      await this.afterAccountSave?.();
      return;
    }
    const file = this.file;
    if (!file) return;
    // Whatever another program wrote since goes in first, so this write keeps it.
    await this.takeOutsideChanges().catch(() => false);
    const reply = await this.engine('vault.save', {}, { handle: active });
    await host().writeFile(file, reply.blobs[0]);
    const name = file.split('/').pop()!;
    if (this.handle === active) {
      this.known = await this.hashOf(reply.blobs[0]);
      await this.saved(active);
      await this.deleteDropped(reply.json.blobs);
      await this.deleteForgotten(gone);
    }
    await this.changeDoor((door) => (door.seen[name] = reply.json.generation));
    if (this.handle !== active) return;
    await this.coverTracks(reply.blobs[0].length);
    this.afterSave?.();
    for (const run of this.onSaved) run();
  }

  // ---- changes a lock comes before ----

  /** Whether locking now would lose a change. */
  private async unsaved(active: number): Promise<boolean> {
    if (!active) return false;
    return (await this.engine('vault.info', {}, { handle: active }).catch(() => null))?.json.unsaved ?? false;
  }

  /**
   * Leaves a sealed copy of a vault with a change that is not saved, for `takeBack`. For a nested or
   * shared one, sealed for the vault `around` it, whose password is typed next. An `account` seals
   * its own. Never fails: it is on the way to a lock.
   */
  private async hold(active: number, file: string | null, around: number | null, account: string | null) {
    try {
      if (!(await this.unsaved(active))) return;
      // A vault being made that never reached the disk has no next unlock.
      if (!account && around === null && !(await this.vaultFiles()).some((f) => `${VAULTS}/${f.name}` === file)) return;
      const reply = account
        ? await this.engine('remote.save', {}, { handle: active })
        : await this.engine('vault.hold', around === null ? {} : { outer: around, file: file!.split('/').pop() }, { handle: active });
      const name = account ?? reply.json.held;
      const mine = this.copiesOf.get(active) ?? [];
      const copy = mine.find((c) => c.startsWith(`${name}-`)) ?? `${name}-${randomHex(4)}`;
      if (!mine.includes(copy)) this.copiesOf.set(active, [...mine, copy]);
      await this.held.put(copy, reply.blobs[0]);
    } catch {
      // Nothing more can be done for it, and the lock goes on.
    }
  }

  /** What was last given to be written is. If nothing has changed since, no copy of it is needed. */
  private async saved(active: number) {
    if ((await this.engine('vault.saved', {}, { handle: active })).json.unsaved) return;
    const mine = this.copiesOf.get(active) ?? [];
    this.copiesOf.delete(active);
    for (const copy of mine) await this.held.drop(copy);
  }

  private tell(kind: keyof PutBack, name: string) {
    const now = this.putBack ?? { back: [], waiting: [], stuck: [] };
    this.putBack = { ...now, waiting: now.waiting.filter((n) => n !== name), [kind]: [...now[kind].filter((n) => n !== name), name] };
  }

  /** Notes a copy whose change is in the vault again. It goes once that vault is saved. */
  private tookBack(active: number, copy: string, name: string) {
    this.copiesOf.set(active, [...(this.copiesOf.get(active) ?? []), copy]);
    this.tell('back', name);
    this.scheduleSave();
  }

  private gotStuck(copy: string, name: string) {
    this.stuckCopies.push(copy);
    this.tell('stuck', name);
  }

  /**
   * Puts what a lock kept back into the vault just opened, and into those nested in it. One whose
   * file is elsewhere gets its change when it is next opened. Never keeps the vault from opening.
   */
  private async takeBack() {
    try {
      if (await this.held.none()) return;
      const names = await this.view<HeldNames>('vault.held');
      await this.takeBackInto(this.handle, names.held, null);
      for (const link of names.linked) {
        const copies = await this.held.of(link.held);
        if (!copies.length) continue;
        const done =
          !link.shared &&
          (await this.takeBackNested(link.file, copies, link.name).then(
            () => true,
            () => false,
          ));
        if (done || copies.every((copy) => this.toldWaiting.has(copy))) continue;
        for (const copy of copies) this.toldWaiting.add(copy);
        this.tell('waiting', link.name);
      }
    } catch {
      // The copies are still there for the next unlock.
    }
  }

  /** Merges the copies called `copies` into the open vault, nested in the one open as `around` if that is given. */
  private async takeBackInto(active: number, copies: string, around: number | null) {
    const args = around === null ? {} : { outer: around, file: this.fileName };
    for (const copy of await this.held.of(copies)) {
      const now = this.state.kind === 'unlocked' ? this.state.name : '';
      try {
        const { changed, name } = (await this.engine('vault.take_back', args, { handle: active, blobs: [await this.held.read(copy)] })).json;
        if (changed) {
          this.tookBack(active, copy, name);
          this.called(name);
        } else if (!this.copiesOf.get(active)?.includes(copy)) {
          // The save it was made for worked after all.
          await this.held.drop(copy);
        }
      } catch {
        this.gotStuck(copy, now);
      }
    }
  }

  /** Puts `copies` into a nested vault's file on this device, without going into it. */
  private async takeBackNested(file: string, copies: string[], name: string) {
    const outer = this.handle;
    const opened = await this.engine('linked.open', { file }, { handle: outer, blobs: [await host().readFile(this.linkedPath(file))] });
    const handle = opened.json.handle;
    try {
      let changed = false;
      for (const copy of copies) {
        const reply = await this.engine('vault.take_back', { outer, file }, { handle, blobs: [await this.held.read(copy)] });
        changed ||= reply.json.changed;
      }
      if (changed) await this.writeLinked(file, (await this.engine('vault.save', {}, { handle })).blobs[0]);
      for (const copy of copies) await this.held.drop(copy);
      if (changed) this.tell('back', name);
    } finally {
      await this.engine('vault.lock', {}, { handle });
    }
  }

  /** The open vault's name is another one than before. */
  private called(name: string) {
    if (this.state.kind !== 'unlocked' || this.state.name === name) return;
    this.state.name = name;
    if (this.child !== null) this.child = name;
    host().stateChanged?.({ unlocked: true, name, handle: this.handle, file: this.child === null ? (this.file ?? undefined) : undefined, read_only: this.state.readOnly });
  }

  /** What copies held of a nested or shared vault are called, going by the one open as `around`. */
  private async heldNameOf(id: string, around: number) {
    const names = (await this.engine<HeldNames>('vault.held', {}, { handle: around })).json;
    return names.linked.find((link) => link.file === id)?.held ?? null;
  }

  /** Gives up on the copies that could not be put back. */
  async dropStuck() {
    const copies = this.stuckCopies;
    this.stuckCopies = [];
    this.putBack = null;
    for (const copy of copies) await this.held.drop(copy);
  }

  /** The copy held of an account that is not a file: it is opened from that one. */
  async heldAccount(accountId: string): Promise<Uint8Array | null> {
    const copy = (await this.held.of(accountId)).pop();
    return copy ? this.held.read(copy) : null;
  }

  /** Forgets what is held of an account that is no longer here. */
  async dropHeldAccount(accountId: string) {
    for (const copy of await this.held.of(accountId)) await this.held.drop(copy);
  }

  /** Whether what is open keeps settings of its own: a vault in this device's folder, not one held elsewhere or inside another. */
  get carriesSettings() {
    return this.handle !== 0 && !!this.file && this.account === null && this.child === null;
  }

  /** Leaves settings in the vault for the other devices, and saves soon if any changed. */
  async syncSettings(values: Record<string, unknown>) {
    const reply = await this.engine<{ changed: number }>('prefs.sync', { values }, { handle: this.handle });
    if (reply.json.changed > 0) this.flushSoon();
  }

  /** Saves soon, after a change that needs no lists reloaded. */
  flushSoon() {
    this.scheduleSave();
  }

  /** Writes pending changes now, before the window or process may go away. */
  async flush() {
    await this.flushOrThrow().catch(() => undefined);
  }

  /** The same, for what must not go on unless the vault was written: throws, in words, when it was not. */
  async flushOrThrow() {
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    try {
      await this.queueSave();
    } catch (failure: any) {
      // The desktop shell's failures come as bare text.
      throw new EngineError('not_saved', `The vault could not be saved. ${sentence(typeof failure === 'string' ? failure : (failure?.message ?? ''))}`.trim());
    }
  }

  private async refresh() {
    if (!this.handle) return;
    this.entries = await this.view<Summary[]>('entry.list', { sort: 'title' });
    this.folders = await this.view<FolderView[]>('folder.list');
    this.revision += 1;
    this.afterRefresh?.();
  }

  /** Reloads the lists, after something changed the vault from outside these calls. */
  reload() {
    return this.refresh();
  }

  // ---- reading ----

  /** Pinned items come first, then by `title`, `modified` or, for a search, how well each fits: `relevance`. */
  search(query: string, sort: 'title' | 'modified' | 'relevance' = 'title') {
    return this.view<Summary[]>('entry.list', { query, sort });
  }
  detail(id: string) {
    return this.view<Detail>('entry.get', { id });
  }
  trashed() {
    return this.search('trashed', 'modified');
  }
  codes(ids?: string[]) {
    return this.view<OtpRow[]>('otp.codes', ids ? { ids } : {});
  }
  health(breached: Record<string, number> = {}, ignored: Record<string, string[]> = {}, skipLocal = false) {
    return this.view<HealthView>('health.report', { breached, ignored, skip_local: skipLocal });
  }
  /**
   * Where a saved address lets you change the password, and only for a site that has such a page:
   * the core's list at once, and for any other website, when the network may be used, the site's
   * own answer to whether its `/.well-known/change-password` address leads anywhere. Null for no
   * page, an app or a local address.
   */
  async changePasswordUrl(site: string | null | undefined): Promise<string | null> {
    if (!site) return null;
    const { url, ask } = await this.view<{ url: string | null; ask: string | null }>('site.change_password', { site });
    if (url || !ask) return url;
    const kept = this.changeAsked.get(ask);
    if (kept !== undefined) return kept;
    if (!prefs.v.network_allowed) return null;
    try {
      const found = (await this.net<{ url: string | null }>('site.probe_change_password', true, { host: ask })).json.url ?? null;
      this.changeAsked.set(ask, found);
      return found;
    } catch {
      // No answer, such as no network: asked again next time.
      return null;
    }
  }
  presets() {
    return this.view<PresetView[]>('gen.presets');
  }
  kinds() {
    return this.view<KindSpec[]>('kinds');
  }
  info() {
    return this.view<VaultInfo>('vault.info');
  }
  slots() {
    return this.view<SlotView[]>('slot.list');
  }
  matchWeb(url: string) {
    return this.view<MatchRow[]>('match.web', { url });
  }
  strength(password: Uint8Array, context: string[] = []) {
    return this.view<StrengthView>('strength.assess', { context }, { secret: password });
  }
  compare(first: Uint8Array, second: Uint8Array) {
    return this.view<CompareView>('strength.compare', {}, { blobs: [first, second] });
  }

  /** A secret field as text, to show it on screen for a moment. */
  async reveal(method: string, args: unknown): Promise<string> {
    return consumeText((await this.engine(method, args, { handle: this.handle })).secret);
  }

  /**
   * A secret goes straight to the clipboard. On the desktop it never reaches this page at all.
   */
  async copySecret(method: string, args: unknown, clearAfterSeconds: number) {
    const frame = encodeRequest({ method, handle: this.handle, args, now_ms: Date.now() });
    const reply = await host().callToClipboard(frame, clearAfterSeconds);
    frame.fill(0);
    decodeReply(reply);
  }

  /** The counter-based code copied last, and when it was asked for. */
  private copying: { id: string; at: number; done: Promise<void> } | null = null;

  /**
   * Copies the next counter-based code, which uses it up. A double-click asks two or three times
   * for what is one code, so asking again within a second takes no other.
   */
  copyNextCode(id: string, clearAfterSeconds: number): Promise<void> {
    if (this.copying?.id === id && Date.now() - this.copying.at < 1000) return this.copying.done;
    const done = (async () => {
      await this.copySecret('otp.hotp_next', { id }, clearAfterSeconds);
      await this.refresh();
      await this.saveCounter('The code is copied');
    })();
    this.copying = { id, at: Date.now(), done };
    return done;
  }

  /**
   * Writes a counter that has just moved, at once, so the same code is not handed out again after a
   * restart. Throws when it could not, in words that begin with what did work.
   */
  async saveCounter(done: string) {
    try {
      await this.flushOrThrow();
    } catch (failure: any) {
      throw new EngineError('not_saved', `${done}, but it may come up again: ${failure.message[0].toLowerCase()}${failure.message.slice(1)}`);
    }
  }

  // ---- attachments ----

  private blobFolderOf(file: string) {
    return `${BLOBS}/${file.split('/').pop()}`;
  }

  /** A name for a vault file that is about to arrive, so its attachments can arrive first. */
  freshVaultName() {
    return randomHex(16);
  }

  /** Where the attachments of the vault file `name` live. */
  blobFolderFor(name: string) {
    return this.blobFolderOf(name);
  }

  blobFolder() {
    return this.file ? this.blobFolderOf(this.file) : null;
  }

  /** Files of attachments that are gone from the vault, to delete once it is saved without them. */
  private dropped: { folder: string; name: string }[] = [];

  private dropBlobs(names: string[]) {
    const folder = this.blobFolder();
    if (folder) this.dropped.push(...names.map((name) => ({ folder, name })));
  }

  /**
   * Deletes the files behind attachments the saved vault no longer lists. Items merged into one
   * share theirs with the ones that went to the trash, so a file any item still lists stays.
   */
  private async deleteDropped(held: string[]) {
    const folder = this.blobFolder();
    const due = this.dropped.filter((file) => file.folder === folder);
    this.dropped = this.dropped.filter((file) => file.folder !== folder);
    for (const { name } of due) if (!held.includes(name)) await host().removeFile(`${folder}/${name}`).catch(() => undefined);
  }

  /** Nested and shared vaults taken out of the vault open as `handle`, to delete once it is saved without them. */
  private forgotten: { handle: number; id: string; copies: string[] }[] = [];

  /** What cannot be deleted now is tried again after the next save. */
  private async deleteForgotten(gone: { id: string; copies: string[] }[]) {
    for (const { id, copies } of gone) {
      try {
        for (const copy of copies) await this.held.drop(copy);
        await host().removeFile(this.linkedPath(id));
        await host().removeFolder(this.blobFolderOf(id));
        this.forgotten = this.forgotten.filter((link) => link.id !== id);
      } catch {
        // In use by something else, perhaps.
      }
    }
  }

  private noAttachmentsHere() {
    if (this.desktop) throw new Error('Attachments stay in the desktop app. Add or open them there.');
  }

  async addAttachment(id: string, name: string, mime: string, plain: Uint8Array) {
    this.noAttachmentsHere();
    const reply = await this.change('attachment.add', { id, name, mime }, { blobs: [plain] });
    try {
      await host().writeFile(`${this.blobFolder()}/${reply.json.blob}`, reply.blobs[0]);
    } catch (failure) {
      // An item must not list a file that was never written, such as on a full disk.
      await this.change('attachment.remove', { id, blob: reply.json.blob });
      throw failure;
    }
  }

  async openAttachment(id: string, blob: string): Promise<Uint8Array> {
    this.noAttachmentsHere();
    const sealed = await host().readFile(`${this.blobFolder()}/${blob}`);
    return (await this.engine('attachment.open', { id, blob }, { handle: this.handle, blobs: [sealed] })).secret!;
  }

  // ---- files coming and going ----

  /** The saved file, for a backup or a sync. It is ciphertext. */
  async sealedFile() {
    await this.flush();
    return host().readFile(this.file!);
  }

  async verify(password: Uint8Array) {
    return (await this.slotOf(password)) !== null;
  }

  /** Which way in a password is, or null for a wrong one. */
  private async slotOf(password: Uint8Array): Promise<number | null> {
    return (await this.view<{ index: number | null }>('vault.verify', {}, { secret: password })).index ?? null;
  }

  /** Puts a new password in the place of the one typed, and of no other. False when that one is wrong. */
  async changePassword(current: Uint8Array, next: Uint8Array) {
    const index = await this.slotOf(current);
    if (index === null) return false;
    await this.change('vault.change_password', { index }, { secret: next });
    return true;
  }

  /** Names the vault opened at the door, on this device only: a sync does not carry it. */
  async rename(name: string) {
    await this.change('vault.rename', { name });
    if (this.state.kind !== 'unlocked') return;
    this.state.name = name.trim();
    host().stateChanged?.({ unlocked: true, name: this.state.name, handle: this.handle, file: this.file ?? undefined, read_only: this.state.readOnly });
  }

  async rekey(password: Uint8Array) {
    const before = (await this.view('vault.chaff_name')).name;
    const { linked } = await this.view<HeldNames>('vault.held');
    await this.change('vault.rekey', {}, { secret: password });
    // What waits for a nested or shared vault is sealed under the key that goes.
    for (const link of linked) {
      for (const copy of await this.held.of(link.held)) {
        const sealed = await this.held.read(copy);
        // One that does not open under the old key opens under none, and is no reason to keep it.
        const moved = await this.engine('vault.move_held', { file: link.file }, { handle: this.handle, blobs: [sealed] }).catch(() => null);
        if (!moved) continue;
        await this.held.put(`${moved.json.held}-${randomHex(4)}`, moved.blobs[0]);
        this.copiesOf.set(this.handle, [...(this.copiesOf.get(this.handle) ?? []), copy]);
      }
    }
    await this.flushOrThrow();
    await host().removeFile(`${VAULTS}/${before}`);
  }

  /** Takes a vault file from elsewhere as this device's vault. */
  async adoptFile(bytes: Uint8Array, name = randomHex(16)) {
    await host().writeFile(`${VAULTS}/${name}`, bytes);
    // A chaff file of its own, or a lone file would say which one is the vault.
    const chaff = await this.engine('vault.chaff', { file_len: bytes.length, kdf: { m_kib: await this.kdfMemoryKib() } });
    await host().writeFile(`${VAULTS}/${randomHex(16)}`, chaff.blobs[0]);
    for (const f of await this.vaultFiles()) await host().coverFile(`${VAULTS}/${f.name}`);
    if (!this.handle) this.state = { kind: 'locked' };
  }

  /**
   * Puts another copy of a vault in place of the one open, after a merge gave this one's items
   * to it. The old file and its decoy go, so one password cannot open the wrong vault, and with
   * them its attachments and its quick unlock. The door opens the new file with its own master
   * password.
   */
  async replaceWith(bytes: Uint8Array, name: string) {
    const old = this.file;
    const chaff = (await this.view('vault.chaff_name')).name;
    const names = await this.view<HeldNames>('vault.held');
    await this.lock();
    await this.adoptFile(bytes, name);
    for (const held of [names.held, ...names.linked.map((link) => link.held)]) {
      for (const copy of await this.held.of(held)) await this.held.drop(copy);
    }
    if (old && old !== `${VAULTS}/${name}`) {
      await host().removeFile(old);
      const oldName = old.split('/').pop()!;
      await host().removeFolder(this.blobFolderOf(old));
      await this.forgetQuick(oldName);
      await this.changeDoor((door) => delete door.seen[oldName]);
    }
    await host().removeFile(`${VAULTS}/${chaff}`);
    await this.refreshDoorState();
  }

  /** Every vault file and attachment on this device as one file, for a backup. */
  async bundle() {
    if (this.handle) await this.flush();
    return makeBundle();
  }

  /**
   * Puts a vault file or a backup in place at the door. The password decides what opens. A lone
   * vault file goes in beside what is here. A backup keeps the names its files had, so one of the
   * vault already here would take its place, with whatever changed since: that throws
   * `already_here` until `replace` says to.
   */
  async restore(bytes: Uint8Array, replace = false) {
    if (isVaultFile(bytes)) {
      await this.adoptFile(bytes);
      return;
    }
    const files = await unzip(bytes);
    if (!files.some((f) => f.name.startsWith('vaults/'))) throw new EngineError('invalid', 'That is not a WM Pass backup.');
    const here = new Set<string>();
    for (const folder of [VAULTS, 'linked']) for (const f of await host().listFiles(folder)) here.add(`${folder}/${f.name}`);
    const clashing: string[] = [];
    for (const f of files.filter((f) => here.has(f.name))) {
      const now = await host().readFile(f.name);
      if (now.length !== f.bytes.length || now.some((b, i) => b !== f.bytes[i])) clashing.push(f.name);
    }
    if (clashing.length && !replace) throw new EngineError('already_here', 'This backup holds another copy of the vault that is here now.');
    // The vaults last, so one cut off halfway is never there without its attachments.
    for (const last of [false, true]) {
      for (const f of files) if (f.name.startsWith(`${VAULTS}/`) === last) await host().writeFile(f.name, f.bytes);
    }
    // The older copy was asked for, so it is not a file someone put back behind the person's back.
    if (clashing.length) {
      await this.changeDoor((door) => {
        for (const name of clashing) delete door.seen[name.split('/').pop()!];
      });
    }
    for (const f of await this.vaultFiles()) await host().coverFile(`${VAULTS}/${f.name}`);
    if (!this.handle) this.state = { kind: 'locked' };
  }

  /**
   * Merges a vault file or a backup into the open vault, and says how many of its files were
   * copies of this vault. Nothing is lost: a value that loses moves to history.
   */
  async mergeIn(bytes: Uint8Array) {
    const files = isVaultFile(bytes) ? [{ name: 'vaults/x', bytes }] : await unzip(bytes);
    let merged = 0;
    for (const f of files.filter((f) => f.name.startsWith('vaults/'))) {
      try {
        await this.engine('vault.merge', {}, { handle: this.handle, blobs: [f.bytes] });
        merged++;
      } catch {
        // Under another key, so it holds some other vault.
      }
    }
    if (merged > 0) {
      const folder = this.blobFolder();
      if (folder) {
        const have = new Set((await host().listFiles(folder)).map((f) => f.name));
        for (const f of files.filter((f) => f.name.startsWith('blobs/'))) {
          const name = f.name.split('/').pop()!;
          if (!have.has(name)) await host().writeFile(`${folder}/${name}`, f.bytes);
        }
      }
      await this.refresh();
      await this.flush();
    }
    return merged;
  }

  /** Merges a copy in during a save, when the lists are about to be refreshed anyway. */
  async absorb(bytes: Uint8Array) {
    await this.engine('vault.merge', {}, { handle: this.handle, blobs: [bytes] });
  }

  async blobNames() {
    const folder = this.blobFolder();
    return folder ? (await host().listFiles(folder)).map((f) => f.name).filter((n) => !n.startsWith('.')) : [];
  }

  readBlob(name: string) {
    return host().readFile(`${this.blobFolder()}/${name}`);
  }

  writeBlob(name: string, bytes: Uint8Array) {
    if (name.includes('/') || name.startsWith('.')) throw new EngineError('invalid', 'bad name');
    return host().writeFile(`${this.blobFolder()}/${name}`, bytes);
  }

  /** The vault's name on disk, for keys that belong to one file. */
  get fileName() {
    return this.file?.split('/').pop() ?? null;
  }

  async readLinked(id: string) {
    const bytes = await host().readFile(this.linkedPath(id));
    this.linkedRead = { id, hash: await this.hashOf(bytes) };
    return bytes;
  }

  async writeLinked(id: string, bytes: Uint8Array) {
    await host().writeFile(this.linkedPath(id), bytes);
  }

  /**
   * Takes a nested or shared vault out of this one for good. Its file goes only once this vault is
   * saved without it, so a save that fails cannot leave a vault listed with nothing behind it. That
   * throws, and the file goes with the next save that works.
   */
  async forgetLinked(id: string) {
    const handle = this.handle;
    const name = await this.heldNameOf(id, handle);
    const copies = name ? await this.held.of(name) : [];
    await this.change('linked.forget', { file: id });
    this.forgotten.push({ handle, id, copies });
    await this.flushOrThrow();
  }

  /**
   * Merges one saved copy of the open vault, as a sync brings it in. `from` names that copy. Each
   * device counts its own saves, so a copy can be called older only next to what it was before,
   * never next to this device's file.
   */
  async mergeCopy(bytes: Uint8Array, from: string) {
    const key = `sync:${from}`;
    const seen = this.door.seen[key] ?? 0;
    const reply = await this.engine('vault.merge', { seen_generation: seen }, { handle: this.handle, blobs: [bytes] });
    if (reply.json.rollback) this.rollback = 'sync';
    if (reply.json.generation !== seen) await this.changeDoor((door) => (door.seen[key] = reply.json.generation));
    await this.refresh();
  }

  /** Opens with emergency shares and a vault file, sets a new password and keeps the file. */
  async recover(file: Uint8Array, shares: string[], password: Uint8Array) {
    const reply = await this.engine('emergency.recover', { shares }, { blobs: [file] });
    this.adopt(reply.json.handle, `${VAULTS}/${randomHex(16)}`, reply.json.name, false);
    await this.engine('emergency.set_password', {}, { handle: this.handle, secret: password });
    await this.saveNow();
    const length = (await host().readFile(this.file!)).length;
    await this.writeChaff(`${VAULTS}/${randomHex(16)}`, length);
    await this.refresh();
  }

  /**
   * Shows an account through the same screens as a vault. `writer` keeps what it saves. `fromHeld`
   * says it was opened from `heldAccount`; otherwise what is held of it is merged in here.
   */
  async adoptAccount(accountId: string, reply: Reply, writer: (bytes: Uint8Array) => Promise<void>, fromHeld = false) {
    this.handle = reply.json.handle;
    this.file = null;
    this.accountWriter = writer;
    this.account = accountId;
    await this.noteSuccess();
    this.state = { kind: 'unlocked', name: reply.json.name, file: accountId, readOnly: false };
    host().stateChanged?.({ unlocked: true, name: reply.json.name, handle: reply.json.handle });
    for (const copy of await this.held.of(accountId)) {
      try {
        const changed = fromHeld || (await this.engine('remote.take_back', {}, { handle: this.handle, blobs: [await this.held.read(copy)] })).json.changed;
        if (changed) this.tookBack(this.handle, copy, reply.json.name);
        else await this.held.drop(copy);
      } catch {
        this.gotStuck(copy, reply.json.name);
      }
    }
    await this.refresh();
  }

  noteWrongAccountPassword() {
    return this.noteFailure();
  }

  // ---- the desktop app's vault ----

  /**
   * Shows the vault open in the desktop app through these screens. Calls go to the app over its
   * link, and the app saves. Attachments stay there: their files sit beside its vault. False when
   * the app is locked or not connected.
   */
  async openDesktop() {
    const link = host().link;
    const vault = await link?.attachVault();
    if (!vault) return false;
    this.handle = vault.handle;
    this.file = null;
    this.desktop = true;
    this.state = { kind: 'unlocked', name: vault.name, file: 'desktop', readOnly: false };
    try {
      await this.refresh();
      this.desktopSeen = (await this.view<{ hash: string }>('vault.state_hash')).hash;
    } catch (failure) {
      this.leaveDesktop();
      throw failure;
    }
    // Changes made in the app show here, and a lock there brings the door: the next call answers locked.
    this.watch = setInterval(() => {
      void this.inTurn(() => this.desktopChanges()).catch(() => undefined);
    }, 3000);
    return true;
  }

  private desktopSeen = '';

  private async desktopChanges() {
    if (!this.desktop) return;
    const { hash } = await this.view<{ hash: string }>('vault.state_hash');
    if (hash === this.desktopSeen) return;
    this.desktopSeen = hash;
    await this.refresh();
  }

  /** Back to the door. The vault in the desktop app stays open there. */
  private leaveDesktop() {
    this.stopWatching();
    host().link?.detachVault();
    this.desktop = false;
    this.handle = 0;
    this.file = null;
    this.entries = [];
    this.folders = [];
    void this.refreshDoorState();
  }

  // ---- nested and shared vaults ----

  linkedPath(id: string) {
    return `${LINKED}/${id}`;
  }

  /** Shows a nested or shared vault through the same screens. The one behind it stays open. */
  async enterChild(id: string, reply: Reply, writer: (bytes: Uint8Array) => Promise<void>, before?: () => Promise<void>) {
    await this.flush();
    this.outer ??= { handle: this.handle, file: this.file, state: this.state, known: this.known };
    this.handle = reply.json.handle;
    this.file = this.linkedPath(id);
    this.known = this.linkedRead?.id === id ? this.linkedRead.hash : null;
    this.childWriter = writer;
    this.childBefore = before ?? null;
    this.child = reply.json.name;
    this.state = { kind: 'unlocked', name: reply.json.name, file: id, readOnly: false };
    host().stateChanged?.({ unlocked: true, name: reply.json.name, handle: reply.json.handle });
    const held = await this.heldNameOf(id, this.outer.handle).catch(() => null);
    if (held) await this.takeBackInto(this.handle, held, this.outer.handle);
    await this.refresh();
  }

  async leaveChild() {
    const back = this.outer;
    if (!back) return;
    const name = this.child!;
    const active = this.handle;
    await this.flush();
    if (this.handle !== active) return;
    if (await this.unsaved(active)) {
      await this.hold(active, this.file, back.handle, null);
      this.tell('waiting', name);
    }
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    await this.engine('vault.lock', {}, { handle: active });
    this.outer = null;
    this.childWriter = null;
    this.childBefore = null;
    this.handle = back.handle;
    this.file = back.file;
    this.known = back.known;
    this.child = null;
    this.state = back.state;
    host().stateChanged?.({ unlocked: true, name: back.state.kind === 'unlocked' ? back.state.name : '', handle: back.handle });
    await this.refresh();
  }
}

export const pass = new PassStore();
export { bytesOf, consumeText };

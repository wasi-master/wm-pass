<script lang="ts" module>
  import { bytesOf, consumeText, pass } from '../engine/pass.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import type { Detail, FieldView, KindSpec, RelatedView, StrengthView } from '../engine/types';
  import { GenState } from './gen.svelte';
  import { ui, type Editing } from './ui.svelte';

  /** Everything the form shows on its first frame. */
  export type EditorLoaded = { detail: Detail | null; body: string | null; spec: KindSpec | null; generated: string | null };

  /**
   * Fetches what the form needs before it is shown, so the page already there stays until the form
   * can be drawn filled in, rather than as an empty form for the round trip to the engine.
   */
  export async function loadEditor(editing: Editing): Promise<EditorLoaded> {
    if (editing.id) {
      const detail = await pass.detail(editing.id);
      // A note's body is what you came to edit, so it opens straight away.
      const body = detail.fields.some((f) => f.key === 'body' && f.has_value)
        ? await pass.reveal('entry.reveal', { id: editing.id, field: 'body' }).catch(() => null)
        : null;
      return { detail, body, spec: null, generated: null };
    }
    const spec = (await pass.kinds()).find((k) => k.kind === editing.kind) ?? null;
    let generated: string | null = null;
    if (!editing.presetPassword && prefs.v.editor_generate && spec?.fields.some((f) => f.input === 'password')) {
      const made = GenState.forLogin();
      await made.roll();
      generated = made.value;
    }
    return { detail: null, body: null, spec, generated };
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import HelpButton from '../help/HelpButton.svelte';
  import Btn from '../parts/Btn.svelte';
  import Dialog from '../parts/Dialog.svelte';
  import Field from '../parts/Field.svelte';
  import Fold from '../parts/Fold.svelte';
  import ScanDialog from '../parts/ScanDialog.svelte';
  import SavedWifiDialog from './SavedWifiDialog.svelte';
  import { host, type SavedNetwork } from '../engine/host';

  import Icon from '../parts/Icon.svelte';
  import IconBtn from '../parts/IconBtn.svelte';
  import Strength from '../parts/Strength.svelte';
  import Switch from '../parts/Switch.svelte';
  import Tile from '../parts/Tile.svelte';

  import { kindName, oklch } from '../engine/face';
  import { brands } from '../engine/brands.svelte';
  import { siteLine, sizeText, titleFromSite, whenText } from '../engine/text';
  import { overlays } from '../parts/floating.svelte';
  import GenControls from './GenControls.svelte';
  import GenValue from './GenValue.svelte';
  import Pickers, { type PickerKind } from './Pickers.svelte';
  import AliasPicker from '../settings/AliasPicker.svelte';

  // Each part keeps what the vault holds of it beside what the form says. A part that is written
  // takes its new value as saved at once, so saving again after an error writes only what is left.
  interface FieldValue {
    text: string;
    flag: boolean;
    millis: number | null;
  }
  interface EditField extends FieldValue {
    spec: FieldView;
    /** An existing secret stays in the vault until asked for. */
    loaded: boolean;
    saved: FieldValue;
    showing: boolean;
  }
  interface EditCustom {
    /** Its place among the item's fields, null until it is saved. */
    index: number | null;
    name: string;
    value: string;
    kind: string;
    /** The kind it goes back to when it stops being secret. */
    plainKind: string;
    saved: { name: string; value: string; kind: string };
    loaded: boolean;
    remove: boolean;
  }
  interface EditQuestion {
    index: number | null;
    question: string;
    answer: string;
    /** The question as saved. */
    saved: string;
    remove: boolean;
  }
  interface EditFile {
    name: string;
    bytes: Uint8Array;
  }
  interface EditSite {
    text: string;
    raw: Record<string, any> | null;
  }

  /** Each kind's everyday fields. The rest wait under "More details". */
  const MAIN_FIELDS: Record<string, string[]> = {
    card: ['holder', 'number', 'expiry', 'cvv'],
    identity: ['full_name', 'email', 'phone'],
    ssh: ['private_key', 'public_key'],
    api: ['provider', 'key'],
    database: ['engine', 'host', 'port', 'name', 'user', 'password'],
    licence: ['product', 'key'],
    recovery: ['form', 'phrase'],
    wifi: ['ssid', 'password'],
  };

  let { editing, initial = null }: { editing: Editing; initial?: EditorLoaded | null } = $props();

  const entryId = editing.id;
  /** The item in the vault: the one being edited, or a new one once a save has made it. */
  let itemId = $state(editing.id);
  let kind = $state(editing.kind);
  /** The kind the item in the vault has. */
  let savedKind = editing.kind;
  let detail = $state<Detail | null>(null);
  let fields = $state<EditField[]>([]);
  let title = $state(editing.presetTitle ?? '');
  let sites = $state<EditSite[]>([]);
  /** The Android apps a login fills in, kept as saved. */
  let apps = $state<Record<string, any>[]>([]);
  let customs = $state<EditCustom[]>([]);
  let questions = $state<EditQuestion[]>([]);
  let notes = $state('');
  let notesLoaded = $state(entryId === null);
  let notesOriginal = $state('');
  let otpSeed = $state(editing.presetOtp ?? '');
  let scanningOtp = $state(false);
  let otpNote = $state<string | null>(null);

  /** A scanned setup code: the first otpauth link wins; an authenticator's export goes to Import. */
  function otpScanned(texts: string[]) {
    scanningOtp = false;
    const link = texts.find((t) => t.startsWith('otpauth://'));
    if (link) {
      otpSeed = link;
      otpNote = null;
    } else if (texts.some((t) => t.startsWith('otpauth-migration://'))) {
      otpNote = 'That is an export of several codes. Bring them in with Settings, Import.';
    } else {
      otpNote = 'That QR code holds no one-time code setup.';
    }
  }
  let color = $state<string | null>(null);
  let icon = $state<string | null>(null);
  let folder = $state<string | null>(null);
  let favourite = $state(false);
  let tags = $state<string[]>([]);
  /** Files to attach once the item is saved. Their bytes are in memory only until then. */
  let files = $state.raw<EditFile[]>([]);
  let links = $state<string[]>([]);
  let remindDays = $state<number | null>(null);
  let ready = $state(false);
  let saving = $state(false);
  let error = $state<string | null>(null);
  /** The part of the form the error is about, null when it is about the whole item. */
  let errorAt = $state.raw<unknown>(null);
  let picker = $state<PickerKind | null>(null);
  let generating = $state<EditField | null>(null);
  let aliasFor = $state<EditField | null>(null);
  let gen = $state<GenState | null>(null);
  let titleInput = $state<HTMLInputElement | HTMLTextAreaElement>();
  let rating = $state<Record<string, StrengthView | null>>({});

  function makeField(spec: FieldView): EditField {
    const saved: FieldValue = {
      text: spec.secret || spec.input === 'date' || spec.input === 'toggle' || spec.value == null ? '' : String(spec.value),
      flag: spec.value === true,
      millis: typeof spec.value === 'number' && spec.input === 'date' ? spec.value : null,
    };
    return { spec, ...saved, saved, loaded: !spec.has_value, showing: false };
  }

  function newCustom(kind: string): EditCustom {
    return { index: null, name: '', value: '', kind, plainKind: 'text', saved: { name: '', value: '', kind }, loaded: true, remove: false };
  }

  // A form opened with `initial` is filled before its first frame; otherwise it loads itself.
  const start = untrack(() => initial);
  if (start) fill(start);
  else
    $effect(() => {
      void loadEditor(untrack(() => editing)).then(fill);
    });

  function fill(got: EditorLoaded) {
    const d = got.detail;
    if (entryId && d) {
      detail = d;
      title = d.title;
      fields = d.fields.map(makeField);
      for (const raw of d.sites) {
        const line = siteLine(raw);
        if (line?.app) apps.push(raw);
        else if (line) sites.push({ text: line.label, raw });
      }
      customs = d.custom_fields.map((c) => ({
        index: c.index,
        name: c.name,
        value: c.value ?? '',
        kind: c.kind,
        plainKind: c.kind === 'hidden' ? 'text' : c.kind,
        saved: { name: c.name, value: c.value ?? '', kind: c.kind },
        loaded: c.value !== null,
        remove: false,
      }));
      questions = d.questions.map((question, index) => ({ index, question, answer: '', saved: question, remove: false }));
      color = d.color;
      icon = d.icon;
      folder = d.folder;
      favourite = d.favourite;
      tags = [...d.tags];
      links = [...d.links];
      remindDays = d.reminders.change_every_days;
      const body = fields.find((f) => f.spec.key === 'body' && f.spec.has_value);
      if (body && got.body !== null) {
        body.text = got.body;
        body.saved.text = got.body;
        body.loaded = true;
      }
    } else if (!entryId) {
      fields = (got.spec?.fields ?? []).map((f) => {
        const field = makeField({ ...f, has_value: false, value: null });
        if (f.input === 'choice' && f.choices.length) field.text = f.choices[0];
        return field;
      });
      if (kind === 'login') sites.push({ text: '', raw: null });
      const password = fields.find((f) => f.spec.input === 'password');
      if (editing.presetPassword && password) password.text = editing.presetPassword;
      const body = fields.find((f) => f.spec.key === 'body');
      if (editing.presetNote && body) body.text = editing.presetNote;
      if (got.generated && password) password.text = got.generated;
    }
    ready = true;
    if (!entryId && !title) setTimeout(() => titleInput?.focus(), 30);
  }

  function changed(f: EditField) {
    if (f.spec.input === 'toggle') return f.flag !== f.saved.flag;
    if (f.spec.input === 'date') return f.millis !== f.saved.millis;
    if (f.spec.secret && !f.loaded) return false;
    return f.text !== f.saved.text;
  }

  /** What the form says of a custom field against what is saved: its value, or only its name and kind. */
  function customChange(c: EditCustom): 'value' | 'meta' | null {
    if (c.index === null) return c.name.trim() || c.value ? 'value' : null;
    if (c.value !== c.saved.value) return 'value';
    return c.name !== c.saved.name || c.kind !== c.saved.kind ? 'meta' : null;
  }

  function questionChange(q: EditQuestion): 'answer' | 'text' | null {
    if (q.index === null) return q.question.trim() || q.answer ? 'answer' : null;
    if (q.answer) return 'answer';
    return q.question !== q.saved ? 'text' : null;
  }

  const firstSite = $derived(sites[0]?.text ?? '');
  const siteTitle = $derived(titleFromSite(firstSite));
  const previewSite = $derived.by(() => {
    if (!firstSite.trim()) return detail?.site ?? null;
    try {
      return new URL(firstSite.includes('://') ? firstSite : `https://${firstSite}`).hostname;
    } catch {
      return null;
    }
  });

  const dirty = $derived(
    fields.some(changed) ||
      title !== (detail?.title ?? editing.presetTitle ?? '') ||
      sites.some((s) => (s.raw === null ? s.text.trim() !== '' : siteLine(s.raw)?.label !== s.text)) ||
      (detail ? detail.sites.filter((s) => siteLine(s) && !siteLine(s)?.app).length !== sites.length : false) ||
      (detail ? JSON.stringify(detail.sites.filter((s) => siteLine(s)?.app)) !== JSON.stringify(apps) : apps.length > 0) ||
      (detail !== null && kind !== detail.kind) ||
      otpSeed !== '' ||
      (notesLoaded && notes !== notesOriginal) ||
      customs.some((c) => c.remove || customChange(c) !== null) ||
      questions.some((q) => q.remove || questionChange(q) !== null) ||
      files.length > 0 ||
      links.join() !== (detail?.links ?? []).join() ||
      remindDays !== (detail?.reminders.change_every_days ?? null) ||
      color !== (detail?.color ?? null) ||
      icon !== (detail?.icon ?? null) ||
      folder !== (detail?.folder ?? null) ||
      favourite !== (detail?.favourite ?? false) ||
      tags.join() !== (detail?.tags ?? []).join(),
  );

  $effect(() => {
    ui.editorDirty = dirty;
    return () => {
      ui.editorDirty = false;
    };
  });

  // Files picked and never saved do not stay in memory once the form is gone.
  $effect(() => () => {
    for (const file of files) file.bytes.fill(0);
  });

  function jsonValue(f: EditField) {
    if (f.spec.input === 'toggle') return f.flag;
    if (f.spec.input === 'date') return f.millis;
    if (f.spec.input === 'number') {
      const n = Number(f.text.trim());
      return f.text.trim() === '' || Number.isNaN(n) ? null : n;
    }
    return f.text;
  }

  function close() {
    ui.editing = null;
    if (!entryId) ui.showDetail = false;
  }

  async function leave() {
    if (dirty) {
      // A save that stopped partway has already made the item.
      const body = !entryId && itemId ? 'The item keeps what was saved before the error. The rest will be lost.' : 'Your edits to this item will be lost.';
      const yes = await overlays.ask({ title: 'Discard changes?', body, action: 'Discard', danger: true });
      if (!yes) return;
    }
    close();
  }

  async function secretCall(method: string, args: unknown, text: string) {
    const bytes = bytesOf(text);
    try {
      await pass.change(method, args, { secret: bytes });
    } finally {
      bytes.fill(0);
    }
  }

  /** What stops a save before anything is written: a part that would otherwise be left out unsaid. */
  function unfinished(): [unknown, string] | null {
    for (const c of customs) {
      if (!c.remove && !c.name.trim() && (c.index === null ? c.value : c.saved.name.trim())) return [c, 'Give this field a name.'];
    }
    for (const q of questions) {
      if (q.remove) continue;
      if (!q.question.trim() && (q.index === null ? q.answer : q.saved.trim())) return [q, 'Type the question, or remove it.'];
      if (q.index === null && q.question.trim() && !q.answer) return [q, 'Type the answer, or remove the question.'];
    }
    return null;
  }

  /** New ones are added after the rest, so the saved ones go first, while their indexes are right. */
  function savedFirst<T extends { index: number | null }>(list: T[]): T[] {
    return [...list.filter((x) => x.index !== null), ...list.filter((x) => x.index === null)];
  }

  /** Removes one, and moves the ones after it down as the vault does. */
  function dropped<T extends { index: number | null }>(list: T[], gone: T): T[] {
    for (const x of list) if (x.index !== null && x.index > gone.index!) x.index -= 1;
    return list.filter((x) => x !== gone);
  }

  const lastFirst = (a: { index: number | null }, b: { index: number | null }) => b.index! - a.index!;

  export async function save() {
    if (saving) return;
    error = null;
    errorAt = null;
    const stop = unfinished();
    if (stop) {
      [errorAt, error] = stop;
      return;
    }
    saving = true;
    // The part of the form being written, so a failure can point at it.
    let step: unknown = null;
    try {
      const finalTitle = title.trim() || siteTitle || 'Untitled';
      const plain = fields.filter((f) => !f.spec.secret && changed(f)).map((field) => ({ field, now: { text: field.text, flag: field.flag, millis: field.millis } }));
      const fieldsJson = Object.fromEntries(plain.map(({ field }) => [field.spec.key, jsonValue(field)]));
      const newSites: Record<string, any>[] = [];
      for (const site of sites) {
        const typed = site.text.trim();
        if (!typed) continue;
        if (site.raw && siteLine(site.raw)?.label === typed) newSites.push(site.raw);
        else newSites.push({ Url: typed.includes('://') ? typed : `https://${typed}` });
      }
      newSites.push(...apps);
      let id = itemId;
      if (!id) {
        const reply = await pass.change<{ id: string }>('entry.create', { kind, title: finalTitle, color, folder, fields: fieldsJson, sites: newSites });
        id = itemId = reply.json.id;
        savedKind = kind;
      } else {
        // A code given a username and password becomes a login that keeps its code.
        if (savedKind === 'otp' && kind === 'login') {
          await pass.change('entry.convert', { id, kind: 'login' });
          savedKind = 'login';
        }
        if (plain.length) await pass.change('entry.set', { id, fields: fieldsJson });
      }
      for (const { field, now } of plain) field.saved = now;
      for (const f of fields.filter((f) => f.spec.secret && changed(f))) {
        step = f;
        const text = f.text;
        await secretCall('entry.set_secret', { id, field: f.spec.key }, text);
        f.saved.text = text;
      }
      if (notesLoaded && notes !== notesOriginal) {
        step = 'notes';
        const text = notes;
        await secretCall('entry.set_secret', { id, field: 'notes' }, text);
        notesOriginal = text;
      }
      if (otpSeed.trim()) {
        step = 'otp';
        await secretCall('entry.otp_set', { id, ...(kind === 'otp' ? { issuer: finalTitle } : {}) }, otpSeed);
      }
      // Changed before any is removed, while every index still points where it did.
      for (const c of savedFirst(customs.filter((c) => !c.remove))) {
        const change = customChange(c);
        if (!change) continue;
        step = c;
        const now = { name: c.name, value: c.value, kind: c.kind };
        if (change === 'value') {
          const index = c.index ?? customs.filter((o) => o.index !== null).length;
          await secretCall('entry.custom_set', { id, index: c.index, name: now.name.trim(), kind: now.kind }, now.value);
          c.index = index;
        } else {
          // Only its name or kind: the value stays in the vault untouched.
          await pass.change('entry.custom_meta', { id, index: c.index, kind: now.kind, ...(now.name === c.saved.name ? {} : { name: now.name.trim() }) });
        }
        c.saved = now;
      }
      if (kind === 'login') {
        for (const q of savedFirst(questions.filter((q) => !q.remove))) {
          const change = questionChange(q);
          if (!change) continue;
          step = q;
          const question = q.question;
          if (change === 'answer') {
            const index = q.index ?? questions.filter((o) => o.index !== null).length;
            await secretCall('entry.question_set', { id, index: q.index, question: question.trim() }, q.answer);
            q.index = index;
          } else {
            await pass.change('entry.question_meta', { id, index: q.index, question: question.trim() });
          }
          q.saved = question;
        }
      }
      step = null;
      for (const c of customs.filter((c) => c.remove).sort(lastFirst)) {
        await pass.change('entry.custom_remove', { id, index: c.index });
        customs = dropped(customs, c);
      }
      for (const q of questions.filter((q) => q.remove).sort(lastFirst)) {
        await pass.change('entry.question_remove', { id, index: q.index });
        questions = dropped(questions, q);
      }
      await pass.change('entry.common', {
        id,
        title: finalTitle,
        color,
        icon,
        folder,
        favourite,
        tags,
        ...(kind === 'login' ? { sites: newSites } : {}),
        ...(links.join() !== (detail?.links ?? []).join() ? { links } : {}),
        ...(remindDays !== (detail?.reminders.change_every_days ?? null)
          ? { reminders: { change_every_days: remindDays, expires_ms: detail?.reminders.expires_ms ?? null, warn_days: detail?.reminders.warn_days ?? 0 } }
          : {}),
      });
      for (const file of files) {
        step = file;
        await pass.addAttachment(id, file.name, '', file.bytes);
        file.bytes.fill(0);
        files = files.filter((f) => f !== file);
      }
      step = null;
      // Tagged by its site, such as Banking or Social; the kind already says it is a card or a code.
      // A guess only when asked for: a wrong tag costs the owner a hunt to undo it.
      if (!entryId && tags.length === 0 && prefs.v.auto_tag) {
        const site = await pass
          .view<{ site: string | null; site_source: string | null }>('categorise.suggest', { id })
          .then((r) => (r.site_source === 'guess' && !prefs.v.auto_tag_guess ? null : r.site))
          .catch(() => null);
        if (site) await pass.change('entry.common', { id, tags: [site] });
      }
      ui.editing = null;
      ui.open(id);
    } catch (failure: any) {
      error = failure.message;
      errorAt = step;
    } finally {
      saving = false;
    }
  }

  async function load_secret(f: EditField) {
    if (entryId) {
      const text = await pass.reveal('entry.reveal', { id: entryId, field: f.spec.key });
      f.text = text;
      f.saved.text = text;
    }
    f.loaded = true;
  }

  async function loadNotes() {
    if (detail?.has_notes) {
      const text = await pass.reveal('entry.reveal', { id: detail.id, field: 'notes' });
      notes = text;
      notesOriginal = text;
    }
    notesLoaded = true;
  }

  async function loadCustom(c: EditCustom) {
    if (entryId && c.index !== null) {
      const text = await pass.reveal('entry.reveal_custom', { id: entryId, index: c.index });
      c.value = text;
      c.saved.value = text;
    }
    c.loaded = true;
  }

  function toggleHidden(c: EditCustom) {
    c.kind = c.kind === 'hidden' ? c.plainKind : 'hidden';
  }

  async function attach() {
    const file = await host().pickFile('Attach a file');
    if (file) files = [...files, file];
  }

  function leaveOut(file: EditFile) {
    file.bytes.fill(0);
    files = files.filter((f) => f !== file);
  }

  async function newSshKey(f: EditField) {
    const reply = await pass.engine('ssh.new', { comment: title });
    f.text = consumeText(reply.secret);
    f.loaded = true;
    const pub = fields.find((x) => x.spec.key === 'public_key');
    const fp = fields.find((x) => x.spec.key === 'fingerprint');
    if (pub) pub.text = reply.json.public_key;
    if (fp) fp.text = reply.json.fingerprint;
  }

  /** A code that wants a username and password too becomes a login, keeping its code. */
  async function becomeLogin() {
    const spec = (await pass.kinds()).find((k) => k.kind === 'login');
    if (!spec) return;
    fields = spec.fields.map((f) => makeField({ ...f, has_value: false, value: null }));
    if (sites.length === 0) sites.push({ text: '', raw: null });
    kind = 'login';
  }

  // The name, websites and apps suggest each other: Facebook brings messenger.com and the
  // Facebook, Lite and Messenger apps. Worked out a moment after typing stops.
  let related = $state<RelatedView | null>(null);
  $effect(() => {
    if (!ready || kind !== 'login') return;
    void brands.ready;
    const name = title;
    const typed = sites.map((s) => s.text.trim()).filter(Boolean);
    const chosen = apps.map((a) => a.AndroidApp?.package as string).filter(Boolean);
    const timer = setTimeout(async () => {
      const brand = name.trim() ? brands.find(null, name) : null;
      const siteBrands = typed.flatMap((t) => {
        const found = brands.find(hostOf(t), '');
        return found ? [found.name] : [];
      });
      try {
        related = await pass.view<RelatedView>('related.find', {
          title: name,
          sites: typed,
          apps: chosen,
          brand: brand ? { name: brand.name, domains: brand.domains } : null,
          site_brands: siteBrands,
        });
      } catch {
        related = null;
      }
    }, 300);
    return () => clearTimeout(timer);
  });

  function hostOf(typed: string) {
    try {
      return new URL(typed.includes('://') ? typed : `https://${typed}`).hostname;
    } catch {
      return null;
    }
  }

  function addSite(site: string) {
    const blank = sites.find((s) => s.raw === null && !s.text.trim());
    if (blank) blank.text = site;
    else sites.push({ text: site, raw: null });
  }

  function addApp(pkg: string, name: string) {
    if (!apps.some((a) => a.AndroidApp?.package === pkg)) apps.push({ AndroidApp: { package: pkg, cert_sha256: null } });
    if (!title) title = name;
  }

  /** Common values for a field, narrowed by what has been typed; none once one is chosen. */
  function offered(f: EditField) {
    const options = f.spec.suggestions ?? [];
    const typed = f.text.trim().toLowerCase();
    if (!options.length || options.some((o) => o.toLowerCase() === typed)) return [];
    return options.filter((o) => !typed || o.toLowerCase().includes(typed));
  }

  // A Wi-Fi password follows the security both ways: typing one means a key is needed,
  // clearing it means none is. What was saved is left alone until the password changes.
  let wifiHad: boolean | null = null;
  $effect(() => {
    if (!ready || kind !== 'wifi') return;
    const password = fields.find((f) => f.spec.key === 'password');
    const security = fields.find((f) => f.spec.key === 'security');
    if (!password || !security) return;
    const typed = password.loaded ? password.text !== '' : true;
    if (wifiHad === null) {
      wifiHad = typed;
      return;
    }
    if (typed === wifiHad) return;
    wifiHad = typed;
    if (typed && security.text === 'open') security.text = 'wpa';
    if (!typed && ['wpa', 'sae', 'wep'].includes(security.text)) security.text = 'open';
  });

  let scanningWifi = $state(false);
  let wifiNote = $state<string | null>(null);

  /** Puts a `WIFI:` code into the form: the network, its security, its password. */
  async function fillWifi(text: string): Promise<boolean> {
    const bytes = bytesOf(text);
    try {
      const reply = await pass.engine<{ ssid: string; security: string; hidden: boolean }>('wifi.parse', {}, { secret: bytes });
      const password = consumeText(reply.secret);
      const set = (key: string, value: string) => {
        const f = fields.find((x) => x.spec.key === key);
        if (f) f.text = value;
      };
      set('ssid', reply.json.ssid);
      set('security', reply.json.security);
      const pw = fields.find((x) => x.spec.key === 'password');
      if (pw) {
        pw.text = password;
        pw.loaded = true;
      }
      wifiHad = password !== '';
      const hidden = fields.find((x) => x.spec.key === 'hidden_ssid');
      if (hidden) hidden.flag = reply.json.hidden;
      if (!title && reply.json.ssid) title = reply.json.ssid;
      return true;
    } catch {
      return false;
    } finally {
      bytes.fill(0);
    }
  }

  let pickingSaved = $state(false);
  const canReadSaved = !!host().savedWifi;

  /** Puts a network this computer has saved into the form. */
  function fillSaved(network: SavedNetwork, password: string) {
    const set = (key: string, value: string) => {
      const f = fields.find((x) => x.spec.key === key);
      if (f) f.text = value;
    };
    set('ssid', network.ssid);
    set('security', network.security);
    const pw = fields.find((x) => x.spec.key === 'password');
    if (pw) {
      pw.text = password;
      pw.loaded = true;
    }
    wifiHad = password !== '';
    const hidden = fields.find((x) => x.spec.key === 'hidden_ssid');
    if (hidden) hidden.flag = network.hidden;
    if (!title) title = network.ssid;
    wifiNote = null;
  }

  async function wifiScanned(texts: string[]) {
    scanningWifi = false;
    for (const text of texts) if (await fillWifi(text)) return void (wifiNote = null);
    wifiNote = 'That code is not a Wi-Fi network.';
  }

  /** A `WIFI:` code pasted where the network name goes fills in the whole network. */
  async function ssidTyped(f: EditField) {
    if (!/^wifi:/i.test(f.text.trim())) return;
    const text = f.text;
    f.text = '';
    if (!(await fillWifi(text))) {
      f.text = text;
      wifiNote = 'That code is not a Wi-Fi network.';
    } else wifiNote = null;
  }

  function openGenerator(f: EditField) {
    // The website decides, since some take only certain characters or lengths.
    gen = GenState.forLogin(firstSite);
    generating = f;
    void gen.roll();
  }

  function rate(f: EditField) {
    const text = f.text;
    const key = f.spec.key;
    setTimeout(async () => {
      if (f.text !== text) return;
      if (!text) {
        rating = { ...rating, [key]: null };
        return;
      }
      const bytes = bytesOf(text);
      const view = await pass.engine<StrengthView>('strength.assess', { context: title ? [title] : [] }, { secret: bytes });
      bytes.fill(0);
      rating = { ...rating, [key]: view.json };
    }, 120);
  }

  /** Brings an error into view, wherever in a long form its part is. */
  function intoView(node: HTMLElement) {
    node.scrollIntoView({ block: 'nearest' });
  }

  function hintOf(key: string) {
    const table: Record<string, string> = { username: 'Email or username', email: 'name@example.com', phone: '+1 555 0100', host: 'db.example.com', port: '5432', ssid: 'Network name' };
    return table[key] ?? 'Not set';
  }

  function isOpen(key: string, hasContent: boolean) {
    return hasContent || prefs.listOf('editor_open').includes(key);
  }

  function remember(key: string, hasContent: boolean, open: boolean) {
    if (prefs.v.editor_remember && !hasContent) prefs.toggleInList('editor_open', key, open);
  }

  const mainKeys = $derived(prefs.v.editor_fold_details ? MAIN_FIELDS[kind] : undefined);
  const mainRows = $derived(fields.filter((f) => !mainKeys || mainKeys.includes(f.spec.key)));
  const detailRows = $derived(fields.filter((f) => mainKeys && !mainKeys.includes(f.spec.key)));
  const dateText = (ms: number | null) => (ms ? new Date(ms).toISOString().slice(0, 10) : '');
  const hasContent = (f: EditField) => !f.loaded || f.text !== '' || f.flag || f.millis !== null;
  const liveCustoms = $derived(customs.filter((c) => !c.remove).length);
  const liveQuestions = $derived(questions.filter((q) => !q.remove).length);
  // As on the phone: a reminder to change a password is only for an item with one.
  const canRemind = $derived(remindDays !== null || fields.some((f) => f.spec.input === 'password'));
  const REMIND = [30, 90, 180, 365];
  const reminders = $derived(remindDays === null || REMIND.includes(remindDays) ? REMIND : [...REMIND, remindDays].sort((a, b) => a - b));
  const extras = $derived(
    [...files.map((f) => f.name), ...links.map((l) => pass.entries.find((e) => e.id === l)?.title ?? 'a linked item'), ...(remindDays === null ? [] : [`every ${remindDays} days`])].join(', '),
  );
  const extrasTitle = $derived(canRemind ? 'Files, links and reminder' : 'Files and links');
  const folderName = $derived(pass.folders.find((f) => f.id === folder)?.name ?? 'None');
</script>

{#snippet problem(part: unknown)}
  {#if error && errorAt === part}<p class="danger-text small" style="padding:2px 0 6px" use:intoView>{error}</p>{/if}
{/snippet}

{#snippet fieldEditor(f: EditField)}
  {@const spec = f.spec}
  {#if spec.input === 'toggle'}
    <div class="form-row"><span class="label">{spec.label}</span><span><Switch checked={f.flag} label={spec.label} onchange={(v) => (f.flag = v)} /></span></div>
  {:else if spec.input === 'choice'}
    <div class="form-row">
      <span class="label">{spec.label}</span>
      <span class="gap wrap">
        {#each spec.choices as choice}
          <button type="button" class="chip" aria-pressed={f.text === choice} onclick={() => (f.text = choice)}>{choice.length <= 4 ? choice.toUpperCase() : choice[0].toUpperCase() + choice.slice(1)}</button>
        {/each}
      </span>
    </div>
  {:else if spec.input === 'date'}
    <div class="form-row">
      <span class="label">{spec.label}</span>
      <div class="input" style="max-width:180px">
        <input
          type="date"
          aria-label={spec.label}
          value={dateText(f.millis)}
          onchange={(e) => (f.millis = e.currentTarget.value ? new Date(e.currentTarget.value).getTime() : null)}
        />
      </div>
    </div>
  {:else if spec.secret && !f.loaded}
    <div class="form-row">
      <span class="label">{spec.label}</span>
      <span><Btn label="Saved. Click to change" onclick={() => load_secret(f)} /></span>
    </div>
  {:else if spec.input === 'multiline'}
    <div class="form-row top">
      <span class="label">{spec.label}</span>
      <Field bind:value={f.text} multiline rows={spec.key === 'body' ? 10 : 4} mono={spec.secret} placeholder={spec.key === 'body' ? '' : hintOf(spec.key)} label={spec.label}>
        {#snippet trail()}
          {#if spec.key === 'private_key'}<IconBtn icon="casino" label="Generate a key" size={16} onclick={() => newSshKey(f)} />{/if}
        {/snippet}
      </Field>
    </div>
  {:else}
    <div class="form-row">
      <span class="label">{spec.label}</span>
      <div>
        <Field
          bind:value={f.text}
          type={spec.secret && !f.showing ? 'password' : 'text'}
          mono={spec.secret}
          placeholder={hintOf(spec.key)}
          label={spec.label}
          oninput={() => {
            if (spec.input === 'password') rate(f);
            if (kind === 'wifi' && spec.key === 'ssid') void ssidTyped(f);
          }}
        >
          {#snippet trail()}
            {#if spec.secret && f.text}<IconBtn icon={f.showing ? 'visibility_off' : 'visibility'} label={f.showing ? 'Hide' : 'Show'} size={16} onclick={() => (f.showing = !f.showing)} />{/if}
            {#if spec.input === 'password'}<IconBtn icon="casino" label="Generate" size={16} on onclick={() => openGenerator(f)} />{/if}
            {#if spec.key === 'username'}<IconBtn icon="alternate_email" label="Use an alias" size={16} on onclick={() => (aliasFor = f)} />{/if}
          {/snippet}
        </Field>
        {#if !spec.secret && offered(f).length}
          <div class="gap wrap" style="padding-top:6px">
            {#each offered(f) as option (option)}
              <button type="button" class="chip" onclick={() => (f.text = option)}>{option}</button>
            {/each}
          </div>
        {/if}
        {#if spec.input === 'password' && f.loaded && f.text && rating[spec.key]}
          {@const s = rating[spec.key]!}
          <div style="padding-top:5px">
            <Strength score={s.score} />
            <p class="small" class:danger-text={s.score < 2} class:dim={s.score >= 2} style="padding-top:3px">{s.warning || `Time to crack: ${s.crack_slow_hash}`}</p>
          </div>
        {/if}
      </div>
    </div>
  {/if}
  {@render problem(f)}
{/snippet}

<div class="detail-bar" data-tauri-drag-region>
  <IconBtn icon="close" label="Close" onclick={leave} />
  <span class="grow" style="font-weight:600" data-tauri-drag-region>{entryId ? 'Edit' : 'New'} {kindName(kind).toLowerCase()}</span>
  <HelpButton id="screen.editor" title="the editor" />
  <span data-help-anchor="editor.save" style="display:flex"><Btn label={saving ? 'Saving…' : 'Save'} variant="primary" disabled={!ready || saving || (!dirty && !!entryId)} onclick={save} /></span>
</div>

<div class="detail-body scroll">
  <div class="detail-inner">
    <div class="form-row" style="padding-bottom:8px" data-help-anchor="editor.name">
      <span style="justify-self:end"><Tile title={title || siteTitle} site={previewSite} {kind} label={color} {icon} size={36} /></span>
      <div>
        <Field bind:value={title} bind:ref={titleInput} placeholder={siteTitle || 'Name'} label="Name" />
        {#if !title && related?.name && related.name.toLowerCase() !== siteTitle.toLowerCase()}
          <div class="gap wrap" style="padding-top:6px"><button type="button" class="chip" onclick={() => (title = related!.name!)}>{related.name}</button></div>
        {/if}
      </div>
    </div>

    {#if ready}
      <div data-help-anchor="editor.fields">{#each mainRows as f (f.spec.key)}{@render fieldEditor(f)}{/each}</div>
      {#if kind === 'wifi'}
        <div class="form-row">
          <span class="label"></span>
          <span class="gap wrap">
            <Btn label="Fill in from a QR code" icon="qr_code_scanner" variant="quiet" onclick={() => (scanningWifi = true)} />
            {#if canReadSaved}<Btn label="Pick a network saved on this computer" icon="wifi" variant="quiet" onclick={() => (pickingSaved = true)} />{/if}
          </span>
        </div>
        {#if wifiNote}<p class="dim small">{wifiNote}</p>{/if}
      {/if}
      {#if kind === 'otp'}
        <div class="form-row">
          <span class="label"></span>
          <span class="stack" style="gap:2px;align-items:flex-start">
            <Btn label="Add a username and password" icon="person" variant="quiet" onclick={becomeLogin} />
            <span class="dim small">Keeps the code, and adds the login it belongs to</span>
          </span>
        </div>
      {/if}

      <div data-help-anchor="editor.folds">
      {#if detailRows.length > 0}
        {@const content = detailRows.some(hasContent)}
        <Fold title="More details" summary={detailRows.map((f) => f.spec.label).join(', ')} open={isOpen('details', content)} show={detailRows.some((f) => f === errorAt)} ontoggle={(o) => remember('details', content, o)}>
          {#each detailRows as f (f.spec.key)}{@render fieldEditor(f)}{/each}
        </Fold>
      {/if}

      {#if kind === 'login'}
        {@const content = firstSite !== '' || sites.length > 1 || apps.length > 0}
        {@const appNames = apps.map((a) => siteLine(a)?.label ?? '')}
        {@const offers = related ? [...related.sites, ...related.apps.map((a) => a.name)] : []}
        {@const summary = [firstSite, ...appNames].filter(Boolean).join(', ') || (offers.length ? `Suggests ${offers.slice(0, 3).join(', ')}` : null)}
        <Fold title="Websites and apps" {summary} open={isOpen('sites', content)} ontoggle={(o) => remember('sites', content, o)}>
          {#each sites as site, index}
            <div class="form-row">
              <span class="label">Website</span>
              <Field bind:value={site.text} placeholder="example.com" label="Website">
                {#snippet trail()}
                  {#if sites.length > 1 || site.text}<IconBtn icon="close" label="Remove website" size={14} onclick={() => sites.splice(index, 1)} />{/if}
                {/snippet}
              </Field>
            </div>
          {/each}
          {#each apps as app, index (app.AndroidApp?.package)}
            {@const line = siteLine(app)}
            <div class="form-row">
              <span class="label">App</span>
              <span class="gap" style="min-width:0">
                <span class="grow ell">{line?.label}{#if line && line.label !== line.app}<span class="dim small" style="display:block">{line.app}</span>{/if}</span>
                <IconBtn icon="close" label="Remove {line?.label ?? 'app'}" size={14} onclick={() => apps.splice(index, 1)} />
              </span>
            </div>
          {/each}
          <Btn label="Add a website" icon="add" variant="quiet" onclick={() => sites.push({ text: '', raw: null })} />
          {#if related && (related.sites.length || related.apps.length)}
            <div style="padding:8px 0 4px">
              <p class="dim small gap" style="gap:6px;padding-bottom:6px"><Icon name="auto_awesome" size={14} />Goes with this login</p>
              <div class="gap wrap">
                {#each related.sites as site (site)}
                  <button type="button" class="chip" onclick={() => addSite(site)}><Icon name="language" size={14} />{site}</button>
                {/each}
                {#each related.apps as app (app.package)}
                  <button type="button" class="chip" title={app.package} onclick={() => addApp(app.package, app.name)}><Icon name="smartphone" size={14} />{app.name}</button>
                {/each}
              </div>
            </div>
          {/if}
        </Fold>
      {/if}

      {#if kind === 'login' && detail?.passkeys.length}
        <Fold title="Passkeys" summary={String(detail.passkeys.length)} open={isOpen('passkeys', false)} ontoggle={(o) => remember('passkeys', false, o)}>
          {#each detail.passkeys as key (key.credential_id)}
            <div class="form-row">
              <span class="label">Passkey</span>
              <span class="ell">{key.rp_id}<span class="dim small" style="display:block">{[key.user_name, key.created_ms > 0 ? `made ${whenText(key.created_ms)}` : ''].filter(Boolean).join(', ')}</span></span>
            </div>
          {/each}
          <p class="dim small" style="padding-top:6px">A site adds a passkey when you create one there with WM Pass as your passkey provider. A passkey cannot be typed in, copied or changed, since its private half never leaves WM Pass.</p>
        </Fold>
      {/if}

      {#if kind === 'login' || kind === 'otp'}
        {@const content = kind === 'otp' || !!detail?.otp || otpSeed !== ''}
        <Fold title="One-time code" summary={detail?.otp ? 'Saved' : null} open={isOpen('otp', content)} show={errorAt === 'otp'} ontoggle={(o) => remember('otp', content, o)}>
          <div class="form-row">
            <span class="label">Setup key or otpauth link</span>
            <Field bind:value={otpSeed} mono placeholder={detail?.otp ? 'Saved. Type to replace' : 'JBSWY3DPEHPK3PXP'} label="Setup key or otpauth link" />
          </div>
          <div class="form-row">
            <span class="label"></span>
            <Btn label="Scan its QR code" icon="qr_code_scanner" variant="quiet" onclick={() => (scanningOtp = true)} />
          </div>
          {#if otpNote}<p class="dim small">{otpNote}</p>{/if}
          {@render problem('otp')}
        </Fold>
      {/if}

      {#if kind !== 'note'}
        {@const content = !!detail?.has_notes || notes !== ''}
        <Fold title="Notes" summary={detail?.has_notes ? 'Saved' : null} open={isOpen('notes', content)} show={errorAt === 'notes'} ontoggle={(o) => remember('notes', content, o)}>
          {#if notesLoaded || !detail?.has_notes}
            <Field bind:value={notes} multiline rows={4} placeholder="Notes" label="Notes" />
          {:else}
            <Btn label="Edit notes" icon="edit" variant="quiet" onclick={loadNotes} />
          {/if}
          {@render problem('notes')}
        </Fold>
      {/if}

      <Fold title="More fields" summary={liveCustoms ? String(liveCustoms) : null} open={isOpen('custom', liveCustoms > 0)} show={customs.some((c) => c === errorAt)} ontoggle={(o) => remember('custom', liveCustoms > 0, o)}>
        {#each customs as custom (custom)}
          {#if !custom.remove}
            {@const secret = custom.kind === 'hidden'}
            <div class="gap" style="padding:3px 0;align-items:flex-start">
              <div style="width:130px;flex:none"><Field bind:value={custom.name} placeholder="Name" /></div>
              <div class="grow">
                {#if !custom.loaded}
                  <Btn label="Saved. Click to change" onclick={() => loadCustom(custom)} />
                {:else}
                  <Field bind:value={custom.value} placeholder="Value" mono={secret} type={secret ? 'password' : 'text'} />
                {/if}
              </div>
              <IconBtn icon={secret ? 'lock' : 'lock_open'} label={secret ? 'Hidden field. Click to show it in the clear' : 'Plain field. Click to hide it'} size={16} onclick={() => toggleHidden(custom)} />
              <IconBtn icon="close" label="Remove field" size={16} onclick={() => { if (custom.index === null) customs = customs.filter((c) => c !== custom); else custom.remove = true; }} />
            </div>
            {@render problem(custom)}
          {/if}
        {/each}
        <div class="gap">
          <Btn label="Add a field" icon="add" variant="quiet" onclick={() => customs.push(newCustom('text'))} />
          <Btn label="Add a hidden field" icon="visibility_off" variant="quiet" onclick={() => customs.push(newCustom('hidden'))} />
        </div>
      </Fold>

      {#if kind === 'login'}
        {@const content = liveQuestions > 0}
        <Fold title="Security questions" summary={content ? String(liveQuestions) : null} open={isOpen('questions', content)} show={questions.some((q) => q === errorAt)} ontoggle={(o) => remember('questions', content, o)}>
          {#each questions as q (q)}
            {#if !q.remove}
              <div class="gap" style="padding:4px 0;align-items:flex-start">
                <div class="grow stack" style="gap:4px">
                  <Field bind:value={q.question} placeholder="Question" />
                  <Field bind:value={q.answer} mono placeholder={q.index !== null ? 'Saved. Type to replace the answer' : 'Answer'} />
                </div>
                <IconBtn icon="close" label="Remove question" size={16} onclick={() => { if (q.index === null) questions = questions.filter((o) => o !== q); else q.remove = true; }} />
              </div>
              {@render problem(q)}
            {/if}
          {/each}
          <Btn label="Add a question" icon="add" variant="quiet" onclick={() => questions.push({ index: null, question: '', answer: '', saved: '', remove: false })} />
        </Fold>
      {/if}

      <Fold title={extrasTitle} summary={extras || null} open={isOpen('extras', extras !== '')} show={files.some((f) => f === errorAt)} ontoggle={(o) => remember('extras', extras !== '', o)}>
        {#each files as file (file)}
          <div class="form-row">
            <span class="label">File</span>
            <span class="gap" style="min-width:0">
              <span class="grow ell">{file.name}<span class="dim small" style="display:block">{sizeText(file.bytes.length)}</span></span>
              <IconBtn icon="close" label="Leave out {file.name}" size={14} onclick={() => leaveOut(file)} />
            </span>
          </div>
          {@render problem(file)}
        {/each}
        {#each links as link (link)}
          {@const other = pass.entries.find((e) => e.id === link)}
          <div class="form-row">
            <span class="label">Linked</span>
            <span class="gap" style="min-width:0">
              <span class="grow ell">{other?.title ?? 'An item no longer here'}</span>
              <IconBtn icon="close" label="Unlink {other?.title ?? 'it'}" size={14} onclick={() => (links = links.filter((l) => l !== link))} />
            </span>
          </div>
        {/each}
        {#if canRemind}
          <div class="form-row">
            <span class="label">Remind me to change it</span>
            <span class="gap wrap">
              <button type="button" class="chip" aria-pressed={remindDays === null} onclick={() => (remindDays = null)}>Never</button>
              {#each reminders as days (days)}
                <button type="button" class="chip" aria-pressed={remindDays === days} onclick={() => (remindDays = days)}>Every {days} days</button>
              {/each}
            </span>
          </div>
        {/if}
        <div class="gap wrap">
          <!-- The desktop app's vault keeps its attachments there. -->
          {#if !pass.desktop}<Btn label="Attach a file" icon="attach_file" variant="quiet" onclick={attach} />{/if}
          <Btn label="Link another item" icon="link" variant="quiet" onclick={() => (picker = 'link')} />
        </div>
      </Fold>

      <Fold title="Organize" summary="Folder, tags, icon, color and favorite" open={isOpen('organise', false)} ontoggle={(o) => remember('organise', false, o)}>
        <div class="form-row"><span class="label">Folder</span><span><Btn label={folderName} icon="folder" onclick={() => (picker = 'folder')} /></span></div>
        <div class="form-row"><span class="label">Tags</span><span><Btn label={tags.length ? tags.join(', ') : 'None'} icon="sell" onclick={() => (picker = 'tags')} /></span></div>
        <div class="form-row"><span class="label">Icon</span><span><Btn label={icon ? 'Your choice' : 'Automatic'} icon="image" onclick={() => (picker = 'icon')} /></span></div>
        <div class="form-row">
          <span class="label">Color</span>
          <span>
            <Btn label={color ? 'Your choice' : 'From the site'} onclick={() => (picker = 'colour')}>
              {#if color && !Number.isNaN(Number(color))}<span style="width:12px;height:12px;border-radius:50%;background:{oklch(0.58, 0.11, Number(color))}"></span>{/if}
            </Btn>
          </span>
        </div>
        <div class="form-row"><span class="label">Favorite</span><span><Switch checked={favourite} label="Favorite" onchange={(v) => (favourite = v)} /></span></div>
      </Fold>
      </div>
    {/if}

    {#if error && errorAt === null}<p class="danger-text" style="padding-top:10px" use:intoView>{error}</p>{/if}
  </div>
</div>

{#if picker === 'folder'}
  <Pickers kind="folder" current={folder} onclose={() => (picker = null)} onpick={(v) => (folder = v)} />
{:else if picker === 'tags'}
  <Pickers kind="tags" current={tags} onclose={() => (picker = null)} onpick={(v) => (tags = v)} />
{:else if picker === 'link'}
  <Pickers kind="link" entry={detail ?? undefined} current={links} onclose={() => (picker = null)} onpick={(v) => (links = v)} />
{:else if picker === 'colour'}
  <Pickers kind="colour" current={color} look={{ title: title || siteTitle, site: previewSite, kind, color, icon }} onclose={() => (picker = null)} onpick={(v) => (color = v)} />
{:else if picker === 'icon'}
  <Pickers kind="icon" current={icon} look={{ title: title || siteTitle, site: previewSite, kind, color, icon }} onclose={() => (picker = null)} onpick={(v) => (icon = v)} />
{/if}

{#if generating && gen}
  <Dialog title="Generate password" wide onclose={() => (generating = null)}>
    <div class="stack" style="gap:12px">
      <div><GenValue state={gen} /></div>
      <GenControls state={gen} />
    </div>
    {#snippet foot()}
      <Btn label="Cancel" onclick={() => (generating = null)} />
      <Btn label="Use this" variant="primary" onclick={() => { const f = generating!; f.loaded = true; f.text = gen!.value; f.showing = true; rate(f); generating = null; }} />
    {/snippet}
  </Dialog>
{/if}

{#if aliasFor}
  <AliasPicker hint={title} onclose={() => (aliasFor = null)} onpick={(address) => { aliasFor!.text = address; aliasFor = null; }} />
{/if}

{#if scanningWifi}
  <ScanDialog title="Scan the network's code" hint="A phone shows it under Wi-Fi, Share. A screenshot of it works too." onfound={wifiScanned} onclose={() => (scanningWifi = false)} />
{/if}

{#if pickingSaved}
  <SavedWifiDialog onclose={() => (pickingSaved = false)} onpick={fillSaved} />
{/if}

{#if scanningOtp}
  <ScanDialog title="Scan the setup code" hint="The site shows it where you turn on two-factor sign-in. A screenshot of it works too." onfound={otpScanned} onclose={() => (scanningOtp = false)} />
{/if}

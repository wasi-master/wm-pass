<script module lang="ts">
  // Opened by itself once per page, so locking here leads to the door and stays there.
  let triedDesktop = false;
</script>

<script lang="ts">
  import { help } from '../help/help.svelte';
  import Btn from '../parts/Btn.svelte';
  import Dialog from '../parts/Dialog.svelte';
  import Field from '../parts/Field.svelte';
  import { overlays } from '../parts/floating.svelte';
  import PasswordField from '../parts/PasswordField.svelte';
  import Strength from '../parts/Strength.svelte';
  import Shield from './Shield.svelte';
  import JoinSheet from './JoinSheet.svelte';
  import DesktopLinkPage from '../settings/DesktopLinkPage.svelte';
  import { pass, bytesOf, consumeText } from '../engine/pass.svelte';
  import { host } from '../engine/host';
  import type { NeededFactor, StrengthView } from '../engine/types';
  import { sentence } from '../engine/text';
  import { accountHost, accounts, nothingToUnlock, serverProblem, type AccountRef } from '../settings/accounts.svelte';
  import AddAccount from '../settings/AddAccount.svelte';
  import CopiesDialog from '../settings/CopiesDialog.svelte';
  import PlaceDialog from '../settings/PlaceDialog.svelte';
  import { PLACE_KINDS } from '../settings/placeKinds';
  import { places, type Place } from '../settings/places.svelte';
  import { hardwareTap, hardwareAvailable, yubikeyAvailable } from '../settings/hardware';
  import SecurityKeySlot from '../parts/SecurityKeySlot.svelte';

  // The extension's popup only opens the app's vault where that needs no question: the popup closes
  // the moment another window takes over, and opening it is not asking for anything.
  let { mayAsk = true }: { mayAsk?: boolean } = $props();

  // A KeePass file or a server account is something to unlock too, with no vault of its own here.
  let creating = $state(nothingToUnlock());
  let password = $state('');
  let confirm = $state('');
  let message = $state<string | null>(null);
  let busy = $state(false);
  let refused = $state(false);
  let retryAt = $state(pass.retryAt());
  let now = $state(Date.now());
  let strength = $state<StrengthView | null>(null);
  let needed = $state<NeededFactor[] | null>(null);
  // An account just added comes chosen, with its password asked for straight away. With no vault
  // here to unlock, the account opened last does.
  let source = $state<AccountRef | null>(accounts.takeSignInNext() ?? (pass.state.kind === 'none' ? accounts.preferred() : null));
  let accountKeyFile = $state<Uint8Array | null>(null);
  // A YubiKey's challenge-response slot, for a KeePass database locked with one. Zero is none.
  let accountSlot = $state<0 | 1 | 2>(0);
  let code = $state('');
  let asksCode = $state(false);
  // Bitwarden's check on a device it has not seen before, rather than a two-step code.
  let emailedCode = $state(false);
  let returning = $state(false);
  let editing = $state<AccountRef | null>(null);
  let sheet = $state<'account' | 'shares' | 'join' | 'link' | 'place' | 'copies' | null>(null);
  /** The backup place a vault is being brought back from. */
  let fromPlace = $state<Place | null>(null);
  /** Said once a vault has come from another device, above the password field. */
  let arrivedFrom = $state<string | null>(null);
  let problem = $state<string | null>(null);
  let shares = $state('');
  let sharesFile = $state<Uint8Array | null>(null);
  let sharesPassword = $state('');

  const remaining = $derived(Math.max(0, retryAt - now));

  // Connected to the desktop app, its open vault is one choice away, or none on first sight.
  let desktopLinked = $state(false);
  $effect(() => {
    const link = host().link;
    if (!link) return;
    const check = async () => {
      const shown = await link.state().catch(() => null);
      desktopLinked = shown?.status === 'ready';
      if (!desktopLinked || triedDesktop) return;
      triedDesktop = true;
      if (mayAsk || (await link.option('vaultAllowed', false))) void openDesktop(true);
    };
    void check();
    return link.onChange(() => void check());
  });

  async function openDesktop(quietly = false) {
    busy = true;
    message = null;
    try {
      if (!(await pass.openDesktop()) && !quietly) message = 'The vault in the WM Pass app is locked. Unlock it there first.';
    } catch (failure: any) {
      if (!quietly) message = failure.message;
    }
    busy = false;
  }

  // Offered only where the user turned it on, for a vault they enrolled.
  let quick = $state(false);
  $effect(() => {
    if (!creating) void pass.quickFiles().then((files) => (quick = files.length > 0));
  });

  async function unlockQuick() {
    if (busy || remaining > 0) return;
    busy = true;
    message = null;
    try {
      const outcome = await pass.unlockQuick();
      if (!outcome) quick = false;
      else if (outcome.kind === 'waiting') {
        retryAt = outcome.retryAtMs;
        now = Date.now();
      }
    } catch (failure: any) {
      message = failure.message;
      quick = false;
    }
    busy = false;
  }

  /** Shows a wait another program began: the terminal app, or another tab, uses the same door. */
  async function lookForWait() {
    retryAt = await pass.checkWait();
    if (retryAt) now = Date.now();
    return retryAt > 0;
  }

  $effect(() => {
    void lookForWait();
    const timer = setInterval(() => void lookForWait(), 3000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (retryAt <= Date.now()) return;
    const timer = setInterval(() => (now = Date.now()), 250);
    return () => clearInterval(timer);
  });

  function waitText(ms: number) {
    const seconds = Math.max(1, Math.floor(ms / 1000));
    return seconds >= 60 ? `${Math.floor(seconds / 60)} min ${seconds % 60} s` : `${seconds} s`;
  }

  let strengthTimer: ReturnType<typeof setTimeout>;
  function rate() {
    clearTimeout(strengthTimer);
    strengthTimer = setTimeout(async () => {
      if (!password) {
        strength = null;
        return;
      }
      const bytes = bytesOf(password);
      strength = await pass.view<StrengthView>('strength.assess', { context: [] }, { secret: bytes });
      bytes.fill(0);
    }, 120);
  }

  const canCreate = $derived(password.length > 0 && password === confirm && (strength?.score ?? 0) >= 3 && !busy);

  async function create() {
    if (!canCreate) return;
    busy = true;
    message = null;
    const bytes = bytesOf(password);
    try {
      await pass.create('Personal', bytes);
      password = '';
      confirm = '';
    } catch (failure: any) {
      message = failure.message;
    } finally {
      bytes.fill(0);
      busy = false;
    }
  }

  async function suggest() {
    const reply = await pass.engine('gen.generate', { Passphrase: { words: 5, separator: '-', capitalize: false, include_digit: false } });
    password = consumeText(reply.secret);
    confirm = '';
    rate();
  }

  /** Between unlocking what is here and making a vault, with nothing typed for one left in the other. */
  function startCreating(on: boolean) {
    creating = on;
    returning = false;
    password = '';
    confirm = '';
    strength = null;
    message = null;
  }

  function refuse(text: string) {
    message = text;
    refused = true;
    setTimeout(() => (refused = false), 400);
  }

  /** The door as it stands for one account, or for this device's own vault. */
  function choose(ref: AccountRef | null) {
    source = ref;
    message = null;
    needed = null;
    asksCode = false;
    accountKeyFile = null;
    accountSlot = 0;
  }

  async function dropAccount(ref: AccountRef) {
    await accounts.remove(ref.id);
    choose(null);
    password = '';
    creating = nothingToUnlock();
  }

  // A KeePass database may be locked by its key file or security key alone, with no password.
  const keyFileOnly = $derived(source?.kind === 'kdbx' && (accountKeyFile !== null || accountSlot !== 0));

  async function submitAccount(ref: AccountRef) {
    if (busy || (!password && !keyFileOnly) || remaining > 0) return;
    busy = true;
    message = null;
    if (await lookForWait()) {
      busy = false;
      return;
    }
    const bytes = bytesOf(password);
    try {
      await accounts.open(ref, bytes, { keyFile: accountKeyFile, slot: accountSlot, code: code.trim() || null, deviceCode: emailedCode });
      password = '';
    } catch (failure: any) {
      if (failure.code === 'two_factor' || failure.code === 'new_device') {
        asksCode = true;
        emailedCode = failure.code === 'new_device';
        code = '';
        message = emailedCode
          ? 'Bitwarden has emailed you a code to confirm this device. Enter it with your password.'
          : 'This account also needs a code from your authenticator.';
      } else if (failure.code === 'bad_code') {
        // Not a guess at the password, and neither are the two below.
        message = 'That code was not accepted.';
      } else if (failure.code === 'network' || failure.code === 'bitwarden') {
        message = serverProblem(failure);
      } else if (typeof failure === 'string') {
        // The desktop shell's own words: the file could not be read, so no password was tried.
        message = sentence(failure);
      } else {
        // Say which account and which server were tried: an account made on bitwarden.eu is unknown
        // to bitwarden.com, which answers just as it does a wrong password.
        const other = ref.region === 'eu' ? 'bitwarden.com' : 'bitwarden.eu';
        const hosted = ref.kind === 'bitwarden' && !ref.server;
        refuse(
          hosted
            ? `${accountHost(ref)} did not accept the password for ${ref.email}. If the account is on ${other}, add it again with that choice.`
            : sentence(failure.message ?? 'Wrong password'),
        );
        retryAt = await pass.noteWrongAccountPassword();
        now = Date.now();
      }
    } finally {
      bytes.fill(0);
      busy = false;
    }
  }

  async function submit(factors: { kind: string; bytes: Uint8Array }[] = []) {
    if (source) return submitAccount(source);
    if (busy || !password || remaining > 0) return;
    busy = true;
    message = null;
    const bytes = bytesOf(password);
    try {
      const outcome = await pass.unlock(bytes, factors);
      switch (outcome.kind) {
        case 'opened':
          password = '';
          needed = null;
          break;
        case 'wrong':
          refuse('Wrong password.');
          retryAt = outcome.retryAtMs;
          now = Date.now();
          break;
        case 'waiting':
          retryAt = outcome.retryAtMs;
          now = Date.now();
          break;
        case 'needs_factor':
          needed = outcome.factors;
          void tapHardware();
          break;
        case 'hard_locked':
          password = '';
          refuse('Wrong password.');
          retryAt = pass.retryAt();
          now = Date.now();
          break;
      }
    } catch (failure: any) {
      message = failure.message ?? 'The vault could not be read.';
    } finally {
      bytes.fill(0);
      factors.forEach((f) => f.bytes.fill(0));
      busy = false;
    }
  }

  async function tapHardware() {
    const hardware = needed?.filter((f) => f.kind !== 'key_file') ?? [];
    if (hardware.length === 0 || !hardwareAvailable()) return;
    for (const factor of hardware) {
      try {
        const output = await hardwareTap(factor);
        await submit([{ kind: factor.kind, bytes: output }]);
        return;
      } catch (failure: any) {
        message = failure.message;
      }
    }
  }

  async function chooseKeyFile() {
    const file = await host().pickFile('Choose the key file');
    if (file) await submit([{ kind: 'key_file', bytes: file.bytes }]);
  }

  /** Puts a vault file or a backup in place, and says whether it did: over a vault that is here it asks first. */
  async function bringBack(bytes: Uint8Array) {
    try {
      await pass.restore(bytes);
    } catch (failure: any) {
      if (failure.code !== 'already_here') throw failure;
      const yes = await overlays.ask({
        title: 'Replace the vault on this device?',
        body: 'This backup holds another copy of the vault that is here now. Restoring it puts that copy in its place, and anything changed since the backup is lost. To keep both, unlock the vault and use Merge a file, under Settings, Backups.',
        action: 'Replace it',
        danger: true,
      });
      if (!yes) return false;
      await pass.restore(bytes, true);
    }
    return true;
  }

  async function restoreFile() {
    problem = null;
    const file = await host().pickFile('Choose a vault file or backup', ['wmvault', 'wmbackup']);
    if (!file) return;
    try {
      if (!(await bringBack(file.bytes))) return;
      creating = false;
      returning = false;
    } catch (failure: any) {
      problem = failure.message ?? 'That file could not be used.';
    }
  }

  /** What this build can restore from, named briefly: the first few kinds it offers. */
  function placeKindsText() {
    const offered = new Set(host().places?.kinds ?? []);
    const names = PLACE_KINDS.filter((k) => offered.has(k.id)).map((k) => k.name);
    return names.length > 4 ? `${names.slice(0, 4).join(', ')} and more` : names.join(', ');
  }

  function openPlace(place: Place) {
    returning = false;
    fromPlace = place;
    sheet = 'copies';
  }

  async function restorePlaceCopy(bytes: Uint8Array) {
    if (!(await bringBack(bytes))) return;
    sheet = null;
    fromPlace = null;
    creating = false;
  }

  async function recover() {
    if (!sharesFile) return;
    busy = true;
    const secret = bytesOf(sharesPassword);
    try {
      await pass.recover(
        sharesFile,
        shares.split('\n').map((s) => s.trim()).filter(Boolean),
        secret,
      );
      sheet = null;
    } catch (failure: any) {
      problem = failure.message;
    } finally {
      secret.fill(0);
      busy = false;
    }
  }
</script>

<div class="door">
  {#if creating}
    <form class="door-card" onsubmit={(e) => { e.preventDefault(); void create(); }}>
      <Shield size={52} />
      <h1>Create your vault</h1>
      <p class="dim">Your master password encrypts everything on this device. It cannot be reset, so keep a copy somewhere safe. <button type="button" class="link" onclick={() => help.open('concept.master_password')}>What makes a good one?</button></p>
      {#if pass.state.kind !== 'none'}<p class="dim">The vault already on this device stays. The password you type decides which one opens, so give this one its own.</p>{/if}
      <div style="height:6px"></div>
      <PasswordField bind:value={password} placeholder="Master password" autofocus disabled={busy} oninput={rate} />
      <Strength score={strength?.score ?? 0} active={password.length > 0} />
      <p class="dim small">
        {#if !password}Four or five random words work well.
        {:else if strength?.warning}{strength.warning}
        {:else if strength}Time to crack: {strength.crack_slow_hash}{/if}
      </p>
      <div><Btn label="Generate a passphrase" variant="quiet" onclick={suggest} disabled={busy} /></div>
      <PasswordField bind:value={confirm} placeholder="Confirm master password" disabled={busy} error={!!confirm && confirm !== password} onenter={create} />
      {#if confirm && confirm !== password}<p class="danger-text small">Passwords do not match.</p>{/if}
      {#if message}<p class="danger-text small">{message}</p>{/if}
      <Btn label={busy ? 'Creating vault…' : 'Create vault'} variant="primary" wide disabled={!canCreate} type="submit" />
      {#if desktopLinked}<Btn label="Use the vault open in WM Pass" icon="computer" wide onclick={() => openDesktop()} disabled={busy} />{/if}
      <Btn label="I already have a vault" variant="quiet" wide onclick={() => (returning = true)} />
      {#if !nothingToUnlock()}
        <Btn label="Back" variant="quiet" wide onclick={() => startCreating(false)} />
      {/if}
    </form>
  {:else}
    <form class="door-card" onsubmit={(e) => { e.preventDefault(); void submit(); }}>
      <div class:shake={refused}><Shield size={52} {refused} /></div>
      <h1>{source?.label ?? 'WM Pass'}</h1>
      <p class:dim={remaining === 0} class:danger-text={remaining > 0}>
        {#if remaining > 0}Too many attempts. Try again in {waitText(remaining)}.
        {:else if busy}Unlocking…
        {:else}Enter your password to unlock.{/if}
      </p>
      <div style="height:6px"></div>
      {#if accounts.list.length > 0}
        <div class="gap wrap">
          {#if pass.state.kind !== 'none'}
            <button type="button" class="chip" aria-pressed={source === null} onclick={() => choose(null)}>This device</button>
          {:else}
            <button type="button" class="chip" onclick={() => startCreating(true)}>New vault</button>
          {/if}
          {#each accounts.list as account}
            <button type="button" class="chip" aria-pressed={source?.id === account.id} onclick={() => choose(account)}>{account.label}</button>
          {/each}
        </div>
      {/if}
      {#if needed?.some((f) => f.kind === 'key_file')}
        <p class="dim">This vault also needs its key file.</p>
        <Btn label="Choose the key file" icon="key" wide onclick={chooseKeyFile} disabled={busy} />
      {/if}
      {#if needed?.some((f) => f.kind !== 'key_file')}
        <p class="dim">
          {hardwareAvailable() ? 'Plug in your security key and touch it.' : 'This vault needs a security key, which this app cannot reach here.'}
        </p>
        {#if hardwareAvailable()}<Btn label="Try the key again" icon="security_key" wide onclick={tapHardware} disabled={busy} />{/if}
      {/if}
      {#if asksCode}<Field bind:value={code} placeholder={emailedCode ? 'Code from the email' : 'Two-factor code'} mono />{/if}
      <PasswordField
        bind:value={password}
        placeholder={source ? (keyFileOnly ? 'Password, if it has one' : 'Password') : 'Master password'}
        autofocus
        disabled={remaining > 0 || busy}
        error={message !== null}
        onenter={() => submit()}
      />
      {#if message}<p class="danger-text small">{message}</p>{/if}
      {#if source && source.opened === false && message && !asksCode && !busy}
        {@const stuck = source}
        <!-- A setup that has never opened gets its fix where it failed: a wrong address or email shows up here. -->
        <div class="gap wrap" style="justify-content:center">
          <Btn label="Change the details" variant="quiet" onclick={() => (editing = stuck)} />
          <Btn label="Remove this account" variant="danger" onclick={() => dropAccount(stuck)} />
        </div>
      {/if}
      {#if arrivedFrom && !message}<p class="dim small">Your vault came from {arrivedFrom}. Unlock it with its master password. The two are paired, so they can sync on this network.</p>{/if}
      {#if quick}
        <Btn label={host().quick?.title ?? 'Quick unlock'} wide onclick={unlockQuick} disabled={remaining > 0 || busy} />
      {/if}
      <Btn label={busy ? 'Unlocking…' : 'Unlock'} variant="primary" wide type="submit" disabled={(!password && !keyFileOnly) || remaining > 0 || busy} />
      {#if desktopLinked}<Btn label="Use the vault open in WM Pass" icon="computer" wide onclick={() => openDesktop()} disabled={busy} />{/if}
      {#if source?.kind === 'kdbx'}
        <Btn
          label={accountKeyFile ? 'Key file added' : 'Add key file'}
          variant="quiet"
          wide
          onclick={async () => {
            const file = await host().pickFile('Choose the key file');
            if (file) accountKeyFile = file.bytes;
          }}
        />
        {#if yubikeyAvailable()}<SecurityKeySlot bind:slot={accountSlot} />{/if}
      {/if}
      <Btn label="Add another vault or account" variant="quiet" wide onclick={() => (returning = true)} />
      <p class="small" style="text-align:center"><button type="button" class="link" onclick={() => help.open('screen.door')}>Help with unlocking</button></p>
    </form>
  {/if}
</div>

{#if returning}
  <Dialog title={creating ? 'Existing vault' : 'Another vault or account'} onclose={() => (returning = false)}>
    <div class="stack">
      {#if host().link}
        <button type="button" class="set-row" onclick={() => { returning = false; sheet = 'link'; }}>
          <span class="text">Use the vault in the desktop app<span class="sub" style="display:block">WM Pass on this computer lends this browser its vault</span></span>
        </button>
      {/if}
      {#if host().lan}
        <button type="button" class="set-row" onclick={() => { returning = false; sheet = 'join'; }}>
          <span class="text">Get it from another device<span class="sub" style="display:block">Your phone or another computer sends it over this network</span></span>
        </button>
      {/if}
      <button type="button" class="set-row" onclick={restoreFile}>
        <span class="text">Restore from a file<span class="sub" style="display:block">A .wmvault or .wmbackup file, from a backup or another device</span></span>
      </button>
      {#if host().places}
        {#each places.list as place (place.id)}
          <button type="button" class="set-row" onclick={() => openPlace(place)}>
            <span class="text">Restore from {place.label}<span class="sub" style="display:block">The newest copy kept there, or an older one</span></span>
          </button>
        {/each}
        <button type="button" class="set-row" onclick={() => { returning = false; sheet = 'place'; }}>
          <span class="text">Restore from a backup location<span class="sub" style="display:block">{placeKindsText()}</span></span>
        </button>
      {/if}
      <button type="button" class="set-row" onclick={() => { returning = false; sheet = 'account'; }}>
        <span class="text">Open a KeePass file or sign in<span class="sub" style="display:block">KeePass, Bitwarden, Vaultwarden or a WM Pass server</span></span>
      </button>
      <button type="button" class="set-row" onclick={() => { returning = false; sheet = 'shares'; }}>
        <span class="text">Recover with emergency shares<span class="sub" style="display:block">When someone gave you part of their key</span></span>
      </button>
      <!-- Always here, whether a password was forgotten or a wipe left nothing that opens. -->
      {#if !creating}
        <button type="button" class="set-row" onclick={() => startCreating(true)}>
          <span class="text">Make a new vault<span class="sub" style="display:block">Empty, with a password of its own</span></span>
        </button>
      {/if}
      {#if problem}<p class="danger-text">{problem}</p>{/if}
    </div>
    {#snippet foot()}<Btn label="Close" onclick={() => (returning = false)} />{/snippet}
  </Dialog>
{/if}

{#if sheet === 'link'}
  <Dialog title="Use the vault in the desktop app" onclose={() => (sheet = null)}>
    <p class="dim" style="padding-bottom:10px">A browser cannot reach your other devices itself, so the WM Pass app on this computer lends it the vault it has open. In the app, open <strong>Settings, Browser extension</strong> and turn on <strong>Let the extension connect</strong>, then choose <strong>Connect</strong> here. To get the vault onto this computer first, use <strong>Get it from another device</strong> in the app.</p>
    <DesktopLinkPage />
    {#snippet foot()}<Btn label="Done" onclick={() => { sheet = null; if (desktopLinked) void openDesktop(); }} />{/snippet}
  </Dialog>
{/if}
{#if sheet === 'join'}
  <JoinSheet
    onclose={() => (sheet = null)}
    ondone={(from) => {
      sheet = null;
      creating = false;
      arrivedFrom = from;
    }}
  />
{/if}
{#if sheet === 'account'}
  <AddAccount
    onclose={() => (sheet = null)}
    onadded={(ref) => {
      creating = false;
      password = '';
      choose(ref);
    }}
  />
{/if}
{#if editing}<AddAccount existing={editing} onclose={() => (editing = null)} onadded={choose} />{/if}

{#if sheet === 'place'}
  <PlaceDialog
    onclose={() => {
      if (sheet === 'place') sheet = null;
    }}
    onsaved={(place) => {
      fromPlace = place;
      sheet = 'copies';
    }}
  />
{/if}
{#if sheet === 'copies' && fromPlace}
  <CopiesDialog place={fromPlace} onclose={() => { sheet = null; fromPlace = null; }} onchoose={restorePlaceCopy} />
{/if}

{#if sheet === 'shares'}
  <Dialog title="Emergency shares" onclose={() => (sheet = null)}>
    <div class="stack">
      <p class="dim">The kit lists how many shares are needed and the agreed waiting period. WM Pass cannot enforce the wait.</p>
      <Btn
        label={sharesFile ? 'Vault copy chosen' : 'Choose a copy of the vault'}
        icon="folder"
        wide
        onclick={async () => {
          const file = await host().pickFile('Choose a copy of the vault');
          if (file) sharesFile = file.bytes;
        }}
      />
      <Field bind:value={shares} multiline rows={5} mono placeholder="Paste the shares, one on each line" />
      <PasswordField bind:value={sharesPassword} placeholder="A new password for it" />
      {#if problem}<p class="danger-text">{problem}</p>{/if}
    </div>
    {#snippet foot()}
      <Btn label="Cancel" onclick={() => (sheet = null)} />
      <Btn label={busy ? 'Opening…' : 'Open it'} variant="primary" disabled={busy || !sharesFile || !shares.trim() || !sharesPassword} onclick={recover} />
    {/snippet}
  </Dialog>
{/if}

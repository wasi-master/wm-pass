<script lang="ts">
  import { untrack } from 'svelte';
  import Btn from '../parts/Btn.svelte';
  import Dialog from '../parts/Dialog.svelte';
  import Field from '../parts/Field.svelte';
  import Segmented from '../parts/Segmented.svelte';
  import { host } from '../engine/host';
  import { pass } from '../engine/pass.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import { accountHost, accounts, sameAccount, serverAddress, type AccountRef } from './accounts.svelte';

  // Adding an account stores only where it is. Signing in happens at the door, since an account
  // opens in place of the vault: added from Settings, it offers to lock this vault and go there.
  // Added from the door, `onadded` has the door choose it. A server is asked first whether it answers
  // as Bitwarden does, so a mistyped address is never kept; the password can only be tried at the
  // door. With `existing` it changes that account instead.
  let { existing = null, onclose, onadded }: { existing?: AccountRef | null; onclose: () => void; onadded?: (ref: AccountRef) => void } = $props();

  // The dialog is made anew for each account, so it reads this once.
  const was = untrack(() => existing);
  let added = $state<AccountRef | null>(null);

  type Kind = 'bitwarden' | 'eu' | 'server' | 'kdbx';
  function kindOf(ref: AccountRef): Kind {
    if (ref.kind === 'kdbx') return 'kdbx';
    if (ref.server) return 'server';
    return ref.region === 'eu' ? 'eu' : 'bitwarden';
  }

  let kind = $state<Kind>(was ? kindOf(was) : host().network ? 'bitwarden' : 'kdbx');
  let server = $state(was?.server ?? '');
  let email = $state(was?.email ?? '');
  let label = $state(was?.label ?? '');
  let path = $state(was?.uri ?? '');
  let checking = $state(false);
  let problem = $state<string | null>(null);
  let chosenName = $state('');
  let chosenBytes = $state<Uint8Array | null>(null);
  // Closed while a server is being asked: whatever it answers, nothing is kept.
  let closed = false;
  $effect(() => () => {
    closed = true;
  });

  const servers: [Kind, string][] = [['bitwarden', 'Bitwarden'], ['eu', 'Bitwarden EU'], ['server', 'Own server']];
  // The kind stays what it was: a KeePass file turned Bitwarden account is a new account.
  const options: [Kind, string][] = was ? (was.kind === 'kdbx' ? [] : servers) : [...(host().network ? servers : []), ['kdbx', 'KeePass file']];
  // An open account keeps saving to where it was opened from, so only its name can change.
  const open = was !== null && pass.account === was.id;
  // Where the app keeps the only copy of a KeePass file, another file would replace it.
  const choosable = !was || (!!host().outside && !open);

  async function choose() {
    const outside = host().outside;
    if (outside) {
      const file = await outside.choose('Choose the KeePass file', ['kdbx']);
      if (file) {
        path = file.path;
        chosenName = file.name;
      }
      return;
    }
    const file = await host().pickFile('Choose the KeePass file', ['kdbx']);
    if (file) {
      chosenBytes = file.bytes;
      chosenName = file.name;
    }
  }

  const ready = $derived(kind === 'kdbx' ? !!chosenName || !!was : !!email.trim() && (kind !== 'server' || !!server.trim()));

  /** The account as typed so far. */
  function draft(): AccountRef {
    const ref: AccountRef = {
      id: was?.id ?? '',
      kind: kind === 'kdbx' ? 'kdbx' : 'bitwarden',
      label: label.trim(),
      server: kind === 'server' ? serverAddress(server) : '',
      region: kind === 'eu' ? 'eu' : '',
      email: email.trim(),
      uri: path,
      opened: false,
    };
    // A change to where it lives is a setup that has not been tried yet.
    if (was && sameAccount(was, ref)) ref.opened = was.opened !== false;
    if (!ref.label && kind === 'kdbx') ref.label = 'KeePass';
    if (!ref.label) ref.label = kind === 'server' ? accountHost(ref) : 'Bitwarden';
    return ref;
  }
  /** This device has an offline copy under the old details, which goes with them. */
  const drops = $derived(was?.kind === 'bitwarden' && was.opened !== false && !sameAccount(was, draft()));

  async function save() {
    if (!ready || checking) return;
    const ref = draft();
    problem = null;
    if (kind !== 'kdbx' && !(was && sameAccount(was, ref))) {
      checking = true;
      problem = await accounts.checkServer(ref.server, ref.region, ref.email);
      checking = false;
      if (problem || closed) return;
      // Keeping one is the owner's yes to reaching it.
      prefs.set('network_allowed', true);
    }
    if (was) {
      await accounts.update(ref);
      onadded?.(ref);
      onclose();
      return;
    }
    ref.id = accounts.newId();
    if (chosenBytes) await accounts.keepFile(ref.id, chosenBytes);
    await accounts.add(ref);
    if (pass.state.kind === 'unlocked' && !onadded) {
      added = ref;
      return;
    }
    if (onadded) onadded(ref);
    else accounts.signInNext(ref.id);
    onclose();
  }

  function signInNow() {
    if (!added) return;
    accounts.signInNext(added.id);
    onclose();
    void pass.lock();
  }
</script>

{#if added}
  <Dialog title="Sign in to {added.label}" {onclose}>
    <p class="dim">An account opens in place of this vault. Signing in locks this one, and the unlock screen asks for the account's password.</p>
    {#snippet foot()}
      <Btn label="Later" onclick={onclose} />
      <Btn label="Sign in now" variant="primary" onclick={signInNow} />
    {/snippet}
  </Dialog>
{:else}
  <Dialog title={was ? `Change ${was.label}` : 'Add an account'} {onclose}>
    <div class="stack">
      {#if options.length && !open}<Segmented value={kind} {options} onchange={(k) => { kind = k; problem = null; }} />{/if}
      {#if open}
        <p class="dim">This account is open, so only its name can change. Lock it to change the rest.</p>
      {:else if kind === 'kdbx' && !choosable}
        <p class="dim">WM Pass keeps this file itself here. To use another one, add it as another account.</p>
      {:else if kind === 'kdbx'}
        <p class="dim">The file stays where it is and WM Pass writes back to it, keeping one earlier copy beside its own files. Syncthing or a cloud app can carry it.</p>
        <Btn label={chosenName || (was ? 'Choose another file' : 'Choose the file')} icon="folder" wide onclick={choose} />
      {:else}
        {#if kind === 'server'}<Field bind:value={server} placeholder="https://vault.example.com" />{/if}
        <Field bind:value={email} placeholder="Email" />
        <p class="dim">This needs the network. Your password is never sent: a key derived from it proves who you are, as with any Bitwarden client.</p>
        {#if drops}<p class="dim">The offline copy kept under the old details goes, with any change in it that has not reached the server.</p>{/if}
      {/if}
      <Field bind:value={label} placeholder="A name for the door, such as Work" />
      {#if problem}<p class="danger-text">{problem}</p>{/if}
    </div>
    {#snippet foot()}
      <Btn label="Cancel" onclick={onclose} />
      <Btn label={checking ? 'Checking the server…' : was ? 'Save' : 'Add'} variant="primary" disabled={!ready || checking} onclick={save} />
    {/snippet}
  </Dialog>
{/if}

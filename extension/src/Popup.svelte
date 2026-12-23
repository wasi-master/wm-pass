<script lang="ts">
  import HelpSheet from '../../ui/src/help/HelpSheet.svelte';
  import { help } from '../../ui/src/help/help.svelte';
  import Btn from '../../ui/src/parts/Btn.svelte';
  import Field from '../../ui/src/parts/Field.svelte';
  import IconBtn from '../../ui/src/parts/IconBtn.svelte';
  import Tile from '../../ui/src/parts/Tile.svelte';
  import Door from '../../ui/src/door/Door.svelte';
  import { followLook } from '../../ui/src/theme/look.svelte';
  import { kindName } from '../../ui/src/engine/face';
  import { sentence } from '../../ui/src/engine/text';
  import { host } from '../../ui/src/engine/host';
  import { pass } from '../../ui/src/engine/pass.svelte';
  import { prefs } from '../../ui/src/engine/prefs.svelte';
  import { nothingToUnlock } from '../../ui/src/settings/accounts.svelte';
  import { send } from './host';
  import type { SiteAnswer, SiteRow } from './shared';

  const chrome = (globalThis as any).chrome;

  let tabUrl = $state('');
  let site = $state<SiteAnswer | null>(null);
  let query = $state('');
  let message = $state<string | null>(null);
  // The row Enter acts on, as in the desktop app's quick search.
  let chosen = $state(0);

  followLook();

  const unlocked = $derived(pass.state.kind === 'unlocked');
  const fromDesktop = $derived(site?.source === 'desktop' && !site.locked);
  const hostname = $derived.by(() => {
    try {
      return tabUrl.startsWith('http') ? new URL(tabUrl).hostname : '';
    } catch {
      return '';
    }
  });

  async function load() {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    tabUrl = tab?.url ?? '';
    site = tabUrl.startsWith('http') ? await send<SiteAnswer>({ type: 'site', url: tabUrl }) : { source: unlocked ? 'vault' : 'none', locked: !unlocked, rows: [], foreign: null };
  }

  $effect(() => {
    void pass.state.kind;
    void load();
  });

  // The vault open in the desktop app, all of it. The app asks its person the first time, and this
  // window closes when it does, so opening the popup only goes ahead where the answer was yes.
  let triedDesktop = false;
  $effect(() => {
    if (unlocked || triedDesktop || !(fromDesktop || nothingToUnlock())) return;
    triedDesktop = true;
    void host().link?.option('vaultAllowed', false).then((allowed) => (allowed ? openDesktop(true) : undefined));
  });

  async function openDesktop(quietly = false) {
    message = null;
    try {
      if (!(await pass.openDesktop()) && !quietly) message = 'The vault in the WM Pass app is locked. Unlock it there first.';
    } catch (failure: any) {
      if (!quietly) message = sentence(failure.message ?? 'The desktop app did not answer.');
    }
  }

  // The whole vault, ranked by the engine's own search: logins, codes, cards and notes alike.
  let found = $state.raw<(SiteRow & { login: boolean })[]>([]);
  let searching = 0;
  $effect(() => {
    const words = query.trim();
    void pass.revision;
    const run = ++searching;
    if (!words || !unlocked) {
      found = [];
      return;
    }
    void pass.search(words, 'relevance').then((list) => {
      if (run !== searching) return;
      found = list.slice(0, 30).map((e) => ({
        id: e.id,
        title: e.title,
        subtitle: e.subtitle || kindName(e.kind),
        site: e.site,
        icon: e.icon,
        has_password: e.has_password,
        has_otp: e.has_otp,
        hotp: e.hotp,
        login: e.kind === 'login',
      }));
    }, () => undefined);
  });

  const rows = $derived<(SiteRow & { login?: boolean })[]>(query.trim() ? found : (site?.rows ?? []));
  const isOnSite = (row: SiteRow) => site?.rows.some((r) => r.id === row.id) ?? false;
  $effect(() => {
    void query;
    chosen = 0;
  });
  $effect(() => {
    if (chosen >= rows.length) chosen = Math.max(0, rows.length - 1);
  });

  /** Enter fills a login for this page, or copies the password or code. Mod+Enter copies the username. */
  async function act(row: SiteRow & { login?: boolean }, event: KeyboardEvent) {
    if (event.metaKey || event.ctrlKey) {
      if (row.login !== false) await copy(row, 'username');
    } else if (isOnSite(row)) await fill(row);
    else if (row.has_password) await copy(row, 'password');
    else if (row.has_otp) await copy(row, 'code');
  }

  function keys(event: KeyboardEvent) {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      chosen = Math.min(chosen + 1, rows.length - 1);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      chosen = Math.max(chosen - 1, 0);
    } else if (event.key === 'Enter' && rows[chosen]) {
      event.preventDefault();
      void act(rows[chosen], event);
    }
  }

  async function fill(row: SiteRow) {
    message = null;
    try {
      await send({ type: 'fill.tab', id: row.id });
      window.close();
    } catch (failure: any) {
      message = failure.message === 'refused' ? 'Not filled.' : failure.message;
    }
  }

  async function copy(row: SiteRow, what: 'username' | 'password' | 'code') {
    message = null;
    const clear = prefs.v.clipboard_seconds;
    try {
      if (what === 'username') await host().copyText(row.subtitle, false, 0);
      else if (what === 'password') await pass.copySecret('entry.reveal', { id: row.id, field: 'password' }, clear);
      else if (row.hotp) await pass.copyNextCode(row.id, clear);
      else await pass.copySecret('otp.code', { id: row.id }, clear);
    } catch (failure: any) {
      message = sentence(failure.message ?? 'That could not be copied.');
      return;
    }
    message = what === 'username' ? 'Username copied.' : what === 'password' ? 'Password copied.' : 'Code copied.';
  }

  const openFull = () => chrome.tabs.create({ url: 'vault.html' });
</script>

<div class="popup">
  {#if unlocked || fromDesktop}
    <header>
      <div class="where">
        <strong>{hostname || 'WM Pass'}</strong>
        {#if pass.desktop || (fromDesktop && !unlocked)}<span class="dim small">From the desktop app</span>{/if}
      </div>
      <IconBtn icon="help" label="About this window" onclick={() => help.open('screen.popup')} />
      <IconBtn icon="open_in_new" label="Open WM Pass in a tab" onclick={openFull} />
      <!-- The desktop app's vault is locked in the app; closing this window leaves it. -->
      {#if unlocked && !pass.desktop}<IconBtn icon="lock" label="Lock" onclick={() => pass.lock()} />{/if}
    </header>
    {#if unlocked}
      <div class="search"><Field bind:value={query} placeholder="Search your vault" autofocus onkeydown={keys} /></div>
    {:else}
      <div class="search"><Btn label="Search the whole vault" icon="search" wide onclick={() => openDesktop()} /></div>
    {/if}
    <div class="rows scroll">
      {#each rows as row, index (row.id)}
        <div class="row" class:chosen={unlocked && index === chosen} onpointermove={() => (chosen = index)} role="presentation">
          <button class="main" onclick={() => fill(row)} disabled={!isOnSite(row)} title={isOnSite(row) ? 'Fill this page' : 'This login is not for this site'}>
            <Tile title={row.title} site={row.site} icon={row.icon} size={28} />
            <span class="words">
              <span class="title">{row.title}</span>
              <span class="dim small sub">{row.subtitle}</span>
            </span>
          </button>
          {#if unlocked}
            {#if row.login !== false}<IconBtn icon="person" label="Copy username" onclick={() => copy(row, 'username')} />{/if}
            {#if row.has_password}<IconBtn icon="key" label="Copy password" onclick={() => copy(row, 'password')} />{/if}
            {#if row.has_otp}<IconBtn icon="pin" label="Copy code" onclick={() => copy(row, 'code')} />{/if}
          {/if}
        </div>
      {:else}
        <p class="dim empty">{query.trim() ? 'Nothing matches.' : hostname ? `Nothing saved for ${hostname}.` : 'Open a website to see its logins here.'}</p>
      {/each}
    </div>
    {#if message}<p class="small dim note">{message}</p>
    {:else if unlocked && rows.length > 0}<p class="dimmer small note">Enter fills this page or copies the password. {host().os === 'mac' ? '⌘' : 'Ctrl+'}Enter copies the username.</p>{/if}
  {:else if nothingToUnlock()}
    <div class="first">
      <p>No vault here yet.</p>
      <p class="dim small">Create one, bring one from a backup, or connect the WM Pass desktop app in Settings.</p>
      <Btn label="Open WM Pass" variant="primary" onclick={openFull} />
    </div>
  {:else}
    <Door mayAsk={false} />
  {/if}
</div>
<HelpSheet simple />

<style>
  .popup { width: 380px; min-height: 440px; max-height: 600px; display: flex; flex-direction: column; background: var(--bg); }
  header { display: flex; align-items: center; gap: 4px; padding: 10px 10px 8px 14px; }
  .where { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .where strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .search { padding: 0 12px 8px; }
  .rows { flex: 1; min-height: 0; padding: 0 6px 8px; }
  .row { display: flex; align-items: center; gap: 2px; border-radius: var(--r-m); padding-right: 4px; }
  .row:hover, .row.chosen { background: var(--s1); }
  .main { flex: 1; min-width: 0; display: flex; align-items: center; gap: 10px; padding: 7px 8px; border: 0; background: none; color: inherit; text-align: left; cursor: pointer; font: inherit; }
  .main:disabled { cursor: default; }
  .words { min-width: 0; display: flex; flex-direction: column; }
  .title, .sub { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .empty { padding: 28px 16px; text-align: center; }
  .note { padding: 6px 14px 10px; border-top: 1px solid var(--line); margin: 0; }
  .first { padding: 40px 24px; display: grid; gap: 10px; justify-items: start; }
  .first p { margin: 0; }
</style>

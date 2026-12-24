<script lang="ts">
  import Overlays from './parts/Overlays.svelte';
  import Dialog from './parts/Dialog.svelte';
  import Btn from './parts/Btn.svelte';
  import HelpSheet from './help/HelpSheet.svelte';
  import Coach from './help/Coach.svelte';
  import Welcome from './help/Welcome.svelte';
  import { help } from './help/help.svelte';
  import { overlays } from './parts/floating.svelte';
  import { chordOf } from './engine/text';
  import Door from './door/Door.svelte';
  import Main from './vault/Main.svelte';
  import { pass } from './engine/pass.svelte';
  import { prefs } from './engine/prefs.svelte';
  import { host } from './engine/host';
  import { followLook } from './theme/look.svelte';
  import { startWidgetFeed } from './settings/widgets.svelte';
  import { lan } from './settings/lan.svelte';
  import { ui } from './vault/ui.svelte';
  import { onMount, untrack } from 'svelte';

  let main = $state<Main>();
  const WAITING = new Set(['search', 'add', 'codes', 'generator', 'health', 'backups']);
  let pendingRoute = $state<string | null>(null);

  $effect(() => {
    if (!main || !pendingRoute) return;
    const route = pendingRoute;
    pendingRoute = null;
    untrack(() => main?.command(route));
  });
  followLook();

  // Unlocking starts on the page chosen under Open on. Before anything is drawn, so a page a
  // widget or the tray asked for still comes after it.
  let wasOpen = false;
  $effect.pre(() => {
    const open = pass.state.kind === 'unlocked';
    if (open && !wasOpen) untrack(() => ui.start());
    wasOpen = open;
  });
  // Whether a type or a folder is still there is known once the lists have loaded.
  $effect(() => {
    if (pass.revision > 0) untrack(() => ui.settleStart());
  });

  onMount(() => {
    const resize = () => (ui.width = window.innerWidth);
    resize();
    window.addEventListener('resize', resize);
    host().onCommand?.((name) => {
      // A widget's panic lock: the wait is set before the door opens, whatever is on screen.
      if (name === 'panic') void pass.panic();
      // At the door there is no window to explain but the door itself.
      else if (!main && (name === 'help' || name === 'guide')) void help.open('screen.door');
      // A page asked for from a widget waits for the vault to open, as on the phone.
      else if (!main && (WAITING.has(name) || name.startsWith('item:'))) pendingRoute = name;
      else main?.command(name);
    });
    startWidgetFeed();
    return () => {
      window.removeEventListener('resize', resize);
    };
  });

  $effect(() => {
    void host().setScreenProtection?.(prefs.v.screen_protection);
  });

  // ---- locking on its own ----

  let lastActive = Date.now();
  let lastTold = 0;
  function active() {
    lastActive = Date.now();
    if (lastActive - lastTold > 5000) {
      lastTold = lastActive;
      void (host().desktop ?? host().lockGuard)?.activity();
    }
  }

  $effect(() => {
    void (host().desktop ?? host().lockGuard)?.setLockRule(prefs.v.lock_after, prefs.v.lock_on_sleep);
  });

  $effect(() => {
    void host().desktop?.setShortcuts(prefs.shortcuts);
  });

  $effect(() => {
    void host().desktop?.bridgeSetEnabled(prefs.v.bridge_enabled, prefs.v.bridge_ask_every_site);
  });

  $effect(() => {
    if (pass.state.kind !== 'unlocked') return;
    let last = Date.now();
    const timer = setInterval(() => {
      const now = Date.now();
      // A timer that was held up for a long time means the machine was asleep.
      const slept = now - last > 30_000;
      last = now;
      const after = prefs.v.lock_after;
      if ((slept && prefs.v.lock_on_sleep) || (after >= 0 && now - lastActive > Math.max(after, 5) * 1000)) void pass.lock();
    }, 2000);
    const hidden = () => {
      if (document.hidden && prefs.v.lock_on_hide) void pass.lock();
    };
    document.addEventListener('visibilitychange', hidden);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', hidden);
    };
  });

  // ---- devices on this network ----

  // While the vault in this folder is open, the computer waits for its paired devices by itself,
  // so a phone only has to choose Sync now.
  $effect(() => {
    if (pass.state.kind === 'unlocked' && host().lan) void lan.load();
  });
  const listenForDevices = $derived(
    pass.state.kind === 'unlocked' &&
      !pass.state.readOnly &&
      !!host().lan &&
      prefs.v.network_allowed &&
      lan.peers.length > 0 &&
      !!pass.file &&
      pass.account === null &&
      pass.child === null,
  );
  $effect(() => {
    if (!listenForDevices) return;
    untrack(() => lan.listen());
    return () => void lan.stopListening();
  });

  // ---- the guide ----

  // A new vault, or the first one opened on this install, gets the welcome once. Someone who used
  // the app before the guide existed gets one pointer to it instead.
  $effect(() => {
    if (pass.state.kind !== 'unlocked') return;
    untrack(() => {
      if (!prefs.v.help_welcome_seen) help.welcome = true;
      else if (prefs.upgraded && !help.seen('guide-pointer')) {
        help.markSeen('guide-pointer');
        overlays.toast('The Guide explains every setting and screen.', { action: 'Open', run: () => main?.command('guide'), ms: 8000 });
      }
    });
  });

  function doorKey(event: KeyboardEvent) {
    active();
    if (pass.state.kind === 'unlocked') return;
    const chord = chordOf(event, host().os);
    if (chord && chord === prefs.shortcuts.help) {
      event.preventDefault();
      void help.open('screen.door');
    }
  }

  // Leaving the page must not lose a pending save.
  $effect(() => {
    const flush = () => {
      if (pass.handle) void pass.flush();
    };
    window.addEventListener('pagehide', flush);
    return () => window.removeEventListener('pagehide', flush);
  });
</script>

<svelte:window onpointerdown={active} onkeydown={doorKey} onwheel={active} />

{#if pass.state.kind === 'unlocked'}
  <Main bind:this={main} />
{:else}
  {#key pass.state.kind}
    <Door />
  {/key}
{/if}
<HelpSheet />
{#if pass.state.kind === 'unlocked'}
  <Coach />
  {#if help.welcome}<Welcome />{/if}
{/if}
{#if pass.rollback && pass.state.kind === 'unlocked'}
  <Dialog title={pass.rollback === 'file' ? 'This vault is an older copy' : 'A sync location sent an older copy'} onclose={() => (pass.rollback = null)}>
    {#if pass.rollback === 'file'}
      <p>The vault file on this device is older than one WM Pass has opened here. If you did not put an older copy back yourself, something else did, and recent changes may be missing. Check your latest items.</p>
    {:else}
      <p>One of your sync locations handed back an older copy than it had before. Nothing was lost here, since newer values stay. If you did not put it there, check who else can change the files in that place.</p>
    {/if}
    {#snippet foot()}
      <Btn label="OK" variant="primary" onclick={() => (pass.rollback = null)} />
    {/snippet}
  </Dialog>
{/if}
{#if pass.putBack && pass.state.kind === 'unlocked'}
  {@const { back, waiting, stuck } = pass.putBack}
  <Dialog title={stuck.length ? 'A change could not be put back' : back.length ? 'A change was put back' : 'A change is waiting'} onclose={() => (pass.putBack = null)}>
    {#if back.length}
      <p>WM Pass locked before the last change to {back.join(' and ')} could be saved. It kept a sealed copy, and the change is in {back.join(' and ')} again. Check your latest items.</p>
    {/if}
    {#if waiting.length}
      <p>The last change to {waiting.join(' and ')} could not be saved. WM Pass kept a sealed copy, and the change goes in when you next open {waiting.join(' and ')}.</p>
    {/if}
    {#if stuck.length}
      <p>WM Pass locked before the last change to {stuck.join(' and ')} could be saved. It kept a sealed copy, but that copy does not open now. The password may have changed since. WM Pass tries again at each unlock until you delete the copy.</p>
    {/if}
    {#snippet foot()}
      {#if stuck.length}<Btn label="Delete the copy" onclick={() => void pass.dropStuck()} />{/if}
      <Btn label="OK" variant="primary" onclick={() => (pass.putBack = null)} />
    {/snippet}
  </Dialog>
{/if}
<Overlays />

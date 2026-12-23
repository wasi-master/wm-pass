<script lang="ts">
  import Btn from '../parts/Btn.svelte';
  import Dialog from '../parts/Dialog.svelte';
  import PasswordField from '../parts/PasswordField.svelte';
  import IconBtn from '../parts/IconBtn.svelte';
  import Strength from '../parts/Strength.svelte';
  import { overlays } from '../parts/floating.svelte';
  import { host } from '../engine/host';
  import { bytesOf, pass } from '../engine/pass.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import { sentence } from '../engine/text';
  import type { StrengthView, Summary } from '../engine/types';
  import GenControls from './GenControls.svelte';
  import { GenState } from './gen.svelte';

  // A new password for one login, made and saved without leaving Health.
  let { entry, change, onclose }: { entry: Summary; /** The site's own page for changing it, if it has one. */ change: string | null; onclose: () => void } = $props();

  // svelte-ignore state_referenced_locally
  const gen = GenState.forLogin(entry.site ?? '');
  let text = $state('');
  let copied = $state<string | null>(null);
  let rating = $state<StrengthView | null>(null);
  let saving = $state(false);
  let problem = $state<string | null>(null);

  const target = $derived.by(() => {
    const site = change ?? entry.site?.trim();
    return !site ? null : site.includes('://') ? site : `https://${site}`;
  });

  $effect(() => {
    void gen.roll().catch((failure) => (problem = sentence(failure.message)));
  });
  $effect(() => {
    if (gen.value) text = gen.value;
  });
  $effect(() => {
    const value = text;
    if (!value) {
      rating = null;
      return;
    }
    const timer = setTimeout(async () => {
      const bytes = bytesOf(value);
      rating = await pass.strength(bytes).catch(() => null);
      bytes.fill(0);
    }, 90);
    return () => clearTimeout(timer);
  });

  async function copy() {
    const value = text;
    try {
      await host().copyText(value, true, prefs.v.clipboard_seconds);
      copied = value;
    } catch (failure: any) {
      problem = sentence(failure.message ?? 'That could not be copied.');
    }
  }

  async function save() {
    if (!text || saving) return;
    saving = true;
    problem = null;
    const bytes = bytesOf(text);
    try {
      await pass.change('entry.set_secret', { id: entry.id, field: 'password' }, { secret: bytes });
      overlays.toast('New password saved. The old one is in its history.');
      onclose();
    } catch (failure: any) {
      problem = sentence(failure.message);
    } finally {
      bytes.fill(0);
      saving = false;
    }
  }
</script>

<Dialog title="New password for {entry.title || 'this item'}" wide {onclose}>
  <div class="stack" style="gap:12px">
    <p class="dim">Change it on the site first, then save the same one here. The old one stays in this item's history.</p>
    <PasswordField bind:value={text} placeholder="New password" showing onenter={save}>
      {#snippet extra()}<IconBtn icon="casino" label="Make another" size={16} onclick={() => void gen.roll()} />{/snippet}
    </PasswordField>
    <div>
      <Strength score={rating?.score ?? 0} active={rating !== null} />
      <p class="dim small" style="padding-top:6px">{rating ? `Time to crack: ${rating.crack_slow_hash}` : ' '}</p>
    </div>
    <GenControls state={gen} />
    <div class="gap wrap">
      <Btn label={copied === text && text ? 'Copied' : 'Copy'} icon={copied === text && text ? 'check' : 'content_copy'} disabled={!text} onclick={copy} />
      {#if target}<Btn label={change ? 'Open the change page' : 'Open the site'} icon="open_in_new" onclick={() => void host().openUrl(target)} />{/if}
    </div>
    {#if problem}<p class="danger-text" role="alert">{problem}</p>{/if}
  </div>
  {#snippet foot()}
    <Btn label="Cancel" onclick={onclose} />
    <Btn label={saving ? 'Saving…' : 'Save'} variant="primary" disabled={!text || saving} onclick={save} />
  {/snippet}
</Dialog>

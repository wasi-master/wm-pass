<script lang="ts">
  import IconBtn from '../parts/IconBtn.svelte';
  import SecretText from '../parts/SecretText.svelte';
  import Strength from '../parts/Strength.svelte';
  import { bytesOf, pass } from '../engine/pass.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import type { StrengthView } from '../engine/types';
  import type { GenState } from './gen.svelte';
  import LockPattern from './LockPattern.svelte';

  let { state: gen }: { state: GenState } = $props();
  let rating = $state<StrengthView | null>(null);
  let rolls = $state(0);

  // A guess at a lock pattern is a try at the phone, not a hash run offline, so what matters is how
  // many there are.
  const patterns = $derived(gen.mode === 'lock' ? Math.round(2 ** gen.bits) : 0);
  const score = $derived(!patterns ? (rating?.score ?? 0) : gen.bits < 12 ? 1 : gen.bits < 15 ? 2 : gen.bits < 16.5 ? 3 : 4);

  $effect(() => {
    const value = gen.mode === 'lock' ? '' : gen.value;
    const timer = setTimeout(async () => {
      if (!value) return;
      const bytes = bytesOf(value);
      rating = await pass.engine<StrengthView>('strength.assess', { context: [] }, { secret: bytes }).then((r) => r.json);
      bytes.fill(0);
    }, 90);
    return () => clearTimeout(timer);
  });
</script>

{#if gen.mode === 'lock'}<LockPattern value={gen.value} />{/if}
<div class="gen-value">
  <div class="val"><SecretText value={gen.value || ' '} /></div>
  {#key rolls}
    <IconBtn icon="refresh" label="Generate again" class={rolls ? 'spin' : ''} onclick={() => { rolls += 1; void gen.roll(); }} />
  {/key}
</div>
<div style="padding-top:10px">
  <Strength {score} />
  <div class="gap small" style="padding-top:6px">
    <span class="grow dim">{patterns ? `One of ${patterns.toLocaleString()} patterns a phone accepts. Long ones with turns are hardest to guess over a shoulder.` : rating ? `Time to crack: ${rating.crack_slow_hash}` : ' '}</span>
    {#if prefs.v.gen_show_bits}<span class="dimmer tnum">{Math.round(gen.bits)} bits</span>{/if}
  </div>
</div>

<script lang="ts">
  import Btn from '../parts/Btn.svelte';
  import Dialog from '../parts/Dialog.svelte';
  import Icon from '../parts/Icon.svelte';
  import IconBtn from '../parts/IconBtn.svelte';
  import Spinner from '../parts/Spinner.svelte';
  import Switch from '../parts/Switch.svelte';
  import { overlays } from '../parts/floating.svelte';
  import { pass } from '../engine/pass.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import { whenText } from '../engine/text';
  import type { MergePlan, MergeQuestion } from '../engine/types';
  import { ui } from './ui.svelte';

  // Folds several items into one, as on the phone. First which item stays, then a choice for each
  // field the items fill differently. Everything else joins up by itself, and the others go to the
  // trash. Opened from a selection in the list and from Health's duplicates.
  let { ids, onclose, openKept = true }: { ids: string[]; onclose: () => void; /** Shows the item that stayed. */ openKept?: boolean } = $props();

  let plan = $state.raw<MergePlan | null>(null);
  let problem = $state<string | null>(null);
  let keep = $state<string | null>(null);
  /** The value picked for a field, by its place in the question. The kept item's own otherwise. */
  let picked = $state<Record<string, number>>({});
  let both = $state<Record<string, boolean>>({});
  let revealed = $state<Record<string, string>>({});
  let merging = $state(false);

  $effect(() => {
    pass
      .view<MergePlan>('entries.merge_plan', { ids })
      .then((found) => {
        plan = found;
        // The most recently changed stays, unless another is picked.
        keep ??= [...found.items].sort((a, b) => b.changed_ms - a.changed_ms)[0]?.id ?? null;
      })
      .catch((failure) => (problem = failure.message));
  });

  // As on an item's page: after a while, all of it goes back.
  $effect(() => {
    if (Object.keys(revealed).length === 0) return;
    const seconds = prefs.v.reveal_seconds;
    if (seconds <= 0) return;
    const timer = setTimeout(() => (revealed = {}), seconds * 1000);
    return () => clearTimeout(timer);
  });

  const names = $derived(Object.fromEntries((plan?.items ?? []).map((i) => [i.id, i.title || 'Untitled'])));
  const keptName = $derived(keep ? names[keep] : '');
  const shortName = $derived(keptName.length > 28 ? `${keptName.slice(0, 27)}…` : keptName);

  function chosen(question: MergeQuestion) {
    const own = question.values.findIndex((v) => keep !== null && v.ids.includes(keep));
    return picked[question.key] ?? Math.max(0, own);
  }

  function shownText(question: MergeQuestion, shown: string | number | boolean | null) {
    if (shown === null) return null;
    if (typeof shown === 'boolean') return shown ? 'On' : 'Off';
    if (typeof shown === 'number' && question.key.endsWith('_ms')) return whenText(shown);
    return String(shown);
  }

  function stay(id: string) {
    keep = id;
    picked = {};
  }

  async function reveal(question: MergeQuestion, holder: string) {
    const key = `${question.key}/${holder}`;
    if (revealed[key] !== undefined) {
      const { [key]: _, ...rest } = revealed;
      revealed = rest;
      return;
    }
    try {
      revealed = { ...revealed, [key]: await pass.reveal('entry.reveal', { id: holder, field: question.key }) };
    } catch (failure: any) {
      overlays.toast(failure.message);
    }
  }

  async function merge() {
    if (!plan || !keep || merging) return;
    merging = true;
    problem = null;
    const kept = keep;
    const take: Record<string, string> = {};
    for (const question of plan.questions) {
      const holders = question.values[chosen(question)].ids;
      if (!holders.includes(kept)) take[question.key] = holders[0];
    }
    try {
      await pass.change('entries.merge', { keep: kept, ids: plan.items.map((i) => i.id), take, both: Object.keys(both).filter((key) => both[key]) });
      const others = plan.items.length - 1;
      overlays.toast(others === 1 ? 'Merged. The other one is in the trash.' : `Merged. The other ${others} are in the trash.`, { ms: 4000 });
      onclose();
      if (openKept) ui.open(kept);
    } catch (failure: any) {
      problem = failure.message;
      merging = false;
    }
  }
</script>

{#snippet choice(on: boolean, title: string, sub: string, mono: boolean, onclick: () => void, look?: { shown: boolean; toggle: () => void })}
  <div class="set-row act">
    <button type="button" class="hit" role="radio" aria-checked={on} aria-label="{title}. {sub}" {onclick}></button>
    <span class="text"><span class:mono style="display:block;white-space:pre-wrap;overflow-wrap:anywhere">{title}</span><span class="sub" style="display:block">{sub}</span></span>
    {#if look}<IconBtn icon={look.shown ? 'visibility_off' : 'visibility'} label={look.shown ? 'Hide' : 'Show'} size={16} onclick={look.toggle} />{/if}
    <span class="ok-text" style="display:flex;width:18px;pointer-events:none">{#if on}<Icon name="check" size={18} />{/if}</span>
  </div>
{/snippet}

<Dialog title="Merge {ids.length} items" wide {onclose}>
  {#if plan}
    <div class="stack" style="gap:14px">
      <p class="dim">Websites, tags, files, passkeys and custom fields from each join the one that stays. The others go to the trash, where they can still be restored.</p>
      <div role="radiogroup" aria-label="Which one stays">
        <p class="dim small" style="padding-bottom:6px">Which one stays</p>
        <div class="choices">
          {#each plan.items as item (item.id)}
            {@render choice(keep === item.id, item.title || 'Untitled', [item.subtitle, `changed ${whenText(item.changed_ms)}`].filter(Boolean).join(', '), false, () => stay(item.id))}
          {/each}
        </div>
      </div>
      {#if plan.questions.length === 0}<p class="dim">Nothing else differs between them.</p>{/if}
      {#each plan.questions as question (question.key)}
        {@const now = chosen(question)}
        <div role="radiogroup" aria-label={question.label}>
          <p class="dim small" style="padding-bottom:6px">{question.label}</p>
          <div class="choices">
            {#each question.values as value, index (value.ids[0])}
              {@const holder = value.ids[0]}
              {@const shown = revealed[`${question.key}/${holder}`]}
              {@const from = [...new Set(value.ids.map((id) => names[id]))].join(', ')}
              {@const kept = question.both === 'history' && now !== index ? `, kept in the password history of ${keptName}` : ''}
              {@render choice(
                now === index,
                shownText(question, value.shown) ?? shown ?? '••••••••',
                `From ${from}${kept}`,
                question.secret,
                () => (picked = { ...picked, [question.key]: index }),
                // A code's setup key is never shown, here or on the item.
                question.secret && question.key !== 'otp' ? { shown: shown !== undefined, toggle: () => void reveal(question, holder) } : undefined,
              )}
            {/each}
            {#if question.both === 'field' || question.both === 'joined'}
              {@const words = question.both === 'joined' ? 'Keep both, one after the other' : 'Keep the other too, as a field of its own'}
              <div class="set-row"><span class="text">{words}</span><Switch checked={both[question.key] ?? false} label={words} onchange={(on) => (both = { ...both, [question.key]: on })} /></div>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {:else if !problem}
    <Spinner />
  {/if}
  {#if problem}<p class="danger-text" style="padding-top:10px">{problem}</p>{/if}
  {#snippet foot()}
    <Btn label="Cancel" onclick={onclose} />
    <Btn label={merging ? 'Merging…' : keep ? `Merge into ${shortName}` : 'Merge'} icon="layers" variant="primary" disabled={!keep || merging} onclick={merge} />
  {/snippet}
</Dialog>

<style>
  .choices { border: 1px solid var(--hair); border-radius: var(--r-m); overflow: hidden; }
</style>

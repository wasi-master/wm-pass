<script lang="ts">
  import Icon from '../parts/Icon.svelte';
  import IconBtn from '../parts/IconBtn.svelte';
  import Tile from '../parts/Tile.svelte';
  import { pass } from '../engine/pass.svelte';
  import { kindIcon, kindName } from '../engine/face';
  import { QUERY_CHIPS } from './search';
  import { searchHistory } from './searchHistory.svelte';
  import { ui } from './ui.svelte';

  // What the empty search box offers, as on the phone: what was looked for lately, words that
  // narrow a search down, and what was just opened.
  let { onsearch, onopen }: { onsearch: (query: string) => void; onopen: (id: string) => void } = $props();

  $effect(() => void searchHistory.load());

  const kinds = $derived([...new Set(pass.entries.map((e) => e.kind))]);
  const recent = $derived(ui.recents.flatMap((id) => pass.entries.filter((e) => e.id === id)).slice(0, 5));
</script>

<!-- Keeps the box in focus while something here is pressed, so it stays open until it is chosen. -->
<div class="starters scroll" role="group" aria-label="Search suggestions" onmousedown={(e) => e.preventDefault()}>
  {#if searchHistory.items.length}
    <div class="side-title"><span>Recent searches</span><button type="button" class="link small" onclick={() => void searchHistory.clear()}>Clear</button></div>
    {#each searchHistory.items as query (query)}
      <div class="gap" style="gap:0">
        <button type="button" class="side-item" onclick={() => onsearch(query)}><span class="ico"><Icon name="history" size={16} /></span><span class="grow ell">{query}</span></button>
        <IconBtn icon="close" label="Forget {query}" size={14} onclick={() => void searchHistory.forget(query)} />
      </div>
    {/each}
  {/if}
  <div class="side-title">Look for</div>
  <div class="gap wrap" style="gap:6px;padding:2px 8px 6px">
    {#each QUERY_CHIPS as chip (chip.query)}
      <button type="button" class="chip" onclick={() => onsearch(chip.query)}><Icon name={chip.icon} size={14} />{chip.label}</button>
    {/each}
    {#each kinds as kind (kind)}
      <button type="button" class="chip" onclick={() => onsearch(`kind:${kind}`)}><Icon name={kindIcon(kind)} size={14} />{kindName(kind)}</button>
    {/each}
  </div>
  {#if recent.length}
    <div class="side-title">Just opened</div>
    {#each recent as entry (entry.id)}
      <button type="button" class="side-item" style="height:32px" onclick={() => onopen(entry.id)}>
        <Tile title={entry.title} site={entry.site} kind={entry.kind} label={entry.color} icon={entry.icon} size={20} />
        <span class="grow ell">{entry.title || 'Untitled'}</span>
      </button>
    {/each}
  {/if}
</div>

<style>
  .starters {
    position: absolute;
    top: 100%;
    left: 8px;
    right: 8px;
    z-index: 5;
    max-height: min(420px, 70vh);
    padding: 0 4px 6px;
    border: 1px solid var(--line);
    border-radius: var(--r-m);
    background: var(--bg);
    box-shadow: 0 6px 24px rgb(0 0 0 / 0.22);
  }
  .side-item { flex: 1; min-width: 0; }
</style>

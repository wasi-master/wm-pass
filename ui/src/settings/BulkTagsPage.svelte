<script lang="ts">
  import Btn from '../parts/Btn.svelte';
  import Icon from '../parts/Icon.svelte';
  import Row from '../parts/Row.svelte';
  import Group from '../parts/Group.svelte';
  import Switch from '../parts/Switch.svelte';
  import { overlays } from '../parts/floating.svelte';
  import { pass } from '../engine/pass.svelte';
  import type { TagRow } from '../engine/types';

  // Suggested tags for the items already in the vault, added in one go after a look. The surer
  // sources are on to start with and the guesses off, each can be turned either way, and every
  // item can be left out by hand before anything is added. The whole batch can be undone.

  type Source = 'list' | 'name' | 'kind' | 'guess';
  /** One tag one item would get, and why. `untagged` is whether the item has no tags yet. */
  type Offer = { id: string; title: string; tag: string; source: Source; untagged: boolean };

  /** How a suggestion was reached, from surest to least sure. */
  const SOURCES: { id: Source; label: string; about: string }[] = [
    { id: 'list', label: 'Site list', about: 'The site is on WM Pass’s list of known sites' },
    { id: 'name', label: 'Item’s name', about: 'The item’s name is a known site’s, such as PyPI' },
    { id: 'kind', label: 'Kind', about: 'What the item is, such as a card or an SSH key' },
    { id: 'guess', label: 'Guesses', about: 'The offline model’s best guess from the name' },
  ];

  let offers = $state.raw<Offer[] | null>(null);
  let failed = $state<string | null>(null);
  let sources = $state<Source[]>(['list', 'name']);
  let onlyUntagged = $state(false);
  /** Left out by hand. */
  let skipped = $state.raw(new Set<string>());
  let open = $state<string[]>([]);
  let adding = $state(false);

  $effect(() => {
    void pass.revision;
    let stale = false;
    pass
      .view<TagRow[]>('categorise.all')
      .then((rows) => {
        if (stale) return;
        offers = rows.flatMap(offersOf);
        failed = null;
      })
      .catch((e) => {
        if (!stale) failed = e.message;
      });
    return () => {
      stale = true;
    };
  });

  function offersOf(row: TagRow): Offer[] {
    const source = SOURCES.find((s) => s.id === row.source)?.id;
    const found: [string | null, Source | undefined][] = [[row.site, source], [row.by_kind, 'kind']];
    return found.flatMap(([tag, from]) =>
      // Only a tag the item does not have, so undoing never takes one off that was there before.
      tag && from && !row.tags.includes(tag) ? [{ id: row.id, title: row.title, tag, source: from, untagged: row.tags.length === 0 }] : [],
    );
  }

  const keyOf = (o: Offer) => `${o.id}\n${o.tag}`;
  const shown = $derived((offers ?? []).filter((o) => sources.includes(o.source) && (!onlyUntagged || o.untagged)));
  const chosen = $derived(shown.filter((o) => !skipped.has(keyOf(o))));
  const items = $derived(new Set(chosen.map((o) => o.id)).size);
  const byTag = $derived.by(() => {
    const groups = new Map<string, Offer[]>();
    for (const offer of shown) groups.set(offer.tag, [...(groups.get(offer.tag) ?? []), offer]);
    return [...groups]
      .map(([tag, list]) => ({ tag, list: list.sort((a, b) => a.title.localeCompare(b.title)), picked: list.filter((o) => !skipped.has(keyOf(o))).length }))
      .sort((a, b) => a.tag.localeCompare(b.tag));
  });

  function count(n: number, one: string) {
    return `${n} ${one}${n === 1 ? '' : 's'}`;
  }

  function setPicked(list: Offer[], on: boolean) {
    const next = new Set(skipped);
    for (const offer of list) {
      if (on) next.delete(keyOf(offer));
      else next.add(keyOf(offer));
    }
    skipped = next;
  }

  function toggleIn<T>(list: T[], item: T) {
    return list.includes(item) ? list.filter((x) => x !== item) : [...list, item];
  }

  /** Adds or removes the tags, a tag at a time. Returns what was done, in case one of them fails. */
  async function apply(op: 'tag_add' | 'tag_remove', batch: [string, string[]][]) {
    const done: [string, string[]][] = [];
    try {
      for (const [tag, ids] of batch) {
        await pass.change('entries.bulk', { op, tag, ids });
        done.push([tag, ids]);
      }
    } catch (e: any) {
      overlays.toast(e.message);
    }
    return done;
  }

  async function add() {
    if (adding || !chosen.length) return;
    adding = true;
    const batch = new Map<string, string[]>();
    // One item can be offered a tag twice, by its site and by its kind.
    for (const { tag, id } of chosen) {
      const ids = batch.get(tag) ?? [];
      if (!ids.includes(id)) batch.set(tag, [...ids, id]);
    }
    const done = await apply('tag_add', [...batch]);
    adding = false;
    skipped = new Set();
    if (!done.length) return;
    const handle = pass.handle;
    overlays.toast(`Tagged ${count(new Set(done.flatMap(([, ids]) => ids)).size, 'item')}`, {
      action: 'Undo',
      ms: 10_000,
      run: () => {
        if (pass.handle === handle) void apply('tag_remove', done);
      },
    });
  }
</script>

<p class="dim" style="margin-bottom:14px">Tags WM Pass would give the items you already have. Pick how sure a suggestion has to be, look through them, and leave out any you do not want.</p>

{#if failed}
  <p class="danger-text">{failed}</p>
{:else if offers === null}
  <p class="dim">Looking…</p>
{:else}
  <Group title="Suggestions from">
    {#each SOURCES as source (source.id)}
      <Row title="{source.label} ({offers.filter((o) => o.source === source.id).length})" sub={source.about}>
        <Switch checked={sources.includes(source.id)} label={source.label} onchange={() => (sources = toggleIn(sources, source.id))} />
      </Row>
    {/each}
    <Row title="Only items with no tags yet">
      <Switch checked={onlyUntagged} label="Only items with no tags yet" onchange={(on) => (onlyUntagged = on)} />
    </Row>
  </Group>

  {#if byTag.length === 0}
    <p class="dim">{offers.length === 0 ? 'Every item already has the tags WM Pass would suggest.' : 'Nothing from these sources. Turn on another above.'}</p>
  {/if}
  {#each byTag as { tag, list, picked } (tag)}
    {@const unfolded = open.includes(tag)}
    <div class="set-group">
      <div class="body">
        <div class="set-row">
          <input
            type="checkbox"
            aria-label="All of {tag}"
            checked={picked === list.length}
            indeterminate={picked > 0 && picked < list.length}
            onchange={(e) => setPicked(list, e.currentTarget.checked)}
          />
          <button type="button" class="open" aria-expanded={unfolded} onclick={() => (open = toggleIn(open, tag))}>
            <span class="text">
              <span class="ell" style="display:block;font-weight:500">{tag}</span>
              <span class="sub" style="display:block">{picked === list.length ? count(list.length, 'item') : `${picked} of ${count(list.length, 'item')}`}</span>
            </span>
            <Icon name={unfolded ? 'expand_more' : 'chevron_right'} size={18} />
          </button>
        </div>
        {#if unfolded}
          {#each list as offer (keyOf(offer) + offer.source)}
            <label class="set-row">
              <input type="checkbox" checked={!skipped.has(keyOf(offer))} onchange={(e) => setPicked([offer], e.currentTarget.checked)} />
              <span class="text ell">{offer.title || 'Untitled'}</span>
              <span class="small {offer.source === 'guess' ? 'warn-text' : 'dim'}">{SOURCES.find((s) => s.id === offer.source)?.label}</span>
            </label>
          {/each}
        {/if}
      </div>
    </div>
  {/each}

  <Btn
    label={adding ? 'Adding…' : chosen.length === 0 ? 'Nothing chosen' : `Add ${count(chosen.length, 'tag')} to ${count(items, 'item')}`}
    icon="sell"
    variant="primary"
    disabled={adding || chosen.length === 0}
    onclick={add}
  />
{/if}

<style>
  .open { display: flex; align-items: center; gap: 8px; flex: 1; min-width: 0; padding: 0; border: 0; background: transparent; text-align: left; }
  .open .text { flex: 1; min-width: 0; }
</style>

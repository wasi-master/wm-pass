<script lang="ts">
  import Btn from '../parts/Btn.svelte';
  import IconBtn from '../parts/IconBtn.svelte';
  import { overlays } from '../parts/floating.svelte';
  import { host } from '../engine/host';
  import { pass } from '../engine/pass.svelte';
  import { chordLabel } from '../engine/text';
  import MergeDialog from './MergeDialog.svelte';
  import Pickers from './Pickers.svelte';
  import { ui } from './ui.svelte';

  // What can be done to several items at once, as on the phone's selection bar.
  let picker = $state<null | 'folder' | 'colour' | 'tags'>(null);
  let merging = $state.raw<string[] | null>(null);

  const chosen = $derived(pass.entries.filter((e) => ui.multi.includes(e.id)));
  const allFav = $derived(chosen.length > 0 && chosen.every((e) => e.favourite));
  const allPin = $derived(chosen.length > 0 && chosen.every((e) => e.pinned));
  const under = $derived(ui.narrow && !ui.showDetail);
  /** The folder every one is in, or a value no folder has when they differ, so none shows ticked. */
  const sharedFolder = $derived.by(() => {
    const folders = new Set(chosen.map((e) => e.folder ?? null));
    return folders.size === 1 ? [...folders][0] : '~mixed';
  });
  const sharedColour = $derived.by(() => {
    const colours = new Set(chosen.map((e) => e.color ?? null));
    return colours.size === 1 ? [...colours][0] : '~mixed';
  });
  /** The tags every one has: those show as on, and a click takes them off all. */
  const sharedTags = $derived(chosen.length ? chosen[0].tags.filter((t) => chosen.every((e) => e.tags.includes(t))) : []);

  // Asked of the vault rather than of the page: a search made in the trash finds items outside it.
  let trashed = $state.raw<Set<string> | null>(null);
  $effect(() => {
    void pass.revision;
    void pass.trashed().then((list) => (trashed = new Set(list.map((e) => e.id))));
  });
  const inTrash = $derived(trashed && ui.multi.length ? ui.multi.every((id) => trashed!.has(id)) : ui.section === 'trash' && !ui.searchResults);
  const mergeable = $derived(chosen.length > 1 && chosen.length === ui.multi.length && chosen.every((e) => e.kind === chosen[0].kind));

  function done() {
    ui.unpick();
    picker = null;
  }

  async function restore() {
    await ui.bulk('restore', {}, [...ui.multi]);
    done();
  }

  async function purge() {
    // Only what is in the trash now, whatever was chosen before.
    const now = new Set((await pass.trashed()).map((e) => e.id));
    const ids = ui.multi.filter((id) => now.has(id));
    if (!ids.length) return;
    const yes = await overlays.ask({
      title: ids.length === 1 ? 'Delete this item for good?' : `Delete ${ids.length} items for good?`,
      body: `${ids.length === 1 ? 'Its password, history and attachments go with it.' : 'Their passwords, history and attachments go with them.'} A backup made before now would still hold them.`,
      action: 'Delete for good',
      danger: true,
    });
    if (!yes) return;
    if (ui.selected && ids.includes(ui.selected)) ui.selected = null;
    await ui.bulk('purge', {}, ids);
    done();
  }

  async function trash() {
    const ids = [...ui.multi];
    await ui.bulk('trash', {}, ids);
    done();
    overlays.toast(ids.length === 1 ? '1 item moved to the trash.' : `${ids.length} items moved to the trash.`, {
      action: 'Undo',
      run: () => void ui.bulk('restore', {}, ids),
    });
  }

  // The shelf's own items are not among the vault's entries, so there they are all hidden.
  const allHidden = $derived(ui.section === 'shelf' || (chosen.length > 0 && chosen.every((e) => e.hidden)));

  async function hide() {
    await ui.bulk('hide', { flag: !allHidden });
    done();
    overlays.toast(allHidden ? 'Taken off the hidden shelf.' : 'Moved to the hidden shelf.');
  }

  async function retag(next: string[]) {
    const ids = [...ui.multi];
    for (const tag of next.filter((t) => !sharedTags.includes(t))) await ui.bulk('tag_add', { tag }, ids);
    for (const tag of sharedTags.filter((t) => !next.includes(t))) await ui.bulk('tag_remove', { tag }, ids);
  }

  /** Each one lists the others under Linked, keeping the links it had. */
  async function linkTogether() {
    const ids = [...ui.multi];
    const before = new Map<string, string[]>();
    try {
      for (const id of ids) before.set(id, (await pass.detail(id)).links);
      for (const [id, have] of before) {
        const next = [...new Set([...have, ...ids.filter((other) => other !== id)])];
        if (next.length !== have.length) await pass.change('entry.common', { id, links: next });
      }
    } catch (failure: any) {
      overlays.toast(failure.message ?? 'They could not be linked.');
      return;
    }
    done();
    overlays.toast(ids.length === 2 ? 'Linked the two.' : `Linked all ${ids.length}.`, {
      action: 'Undo',
      run: () => {
        void (async () => {
          for (const [id, have] of before) await pass.change('entry.common', { id, links: have });
        })();
      },
    });
  }
</script>

<!-- In a narrow window it sits under the list, so more can be chosen while it is up. -->
<div class={under ? 'bulk-under scroll' : 'detail-body scroll'} style={under ? '' : 'padding-top:40px'}>
  <div class="detail-inner stack">
    <div class="gap">
      <h2 class="page-title grow">{ui.multi.length} selected</h2>
      <IconBtn icon="close" label="Stop selecting" onclick={() => ui.unpick()} />
    </div>
    {#if ui.multi.length === 0}
      <p class="dim">Click the items to work on.</p>
    {:else if inTrash}
      <div class="gap wrap">
        <Btn label="Restore" icon="restore_from_trash" onclick={restore} />
        <Btn label="Delete for good" icon="delete" variant="danger" onclick={purge} />
      </div>
    {:else}
      <div class="gap wrap">
        <Btn label="Move to a folder" icon="folder" onclick={() => (picker = 'folder')} />
        <Btn label="Color" icon="palette" onclick={() => (picker = 'colour')} />
        <Btn label="Tags" icon="sell" onclick={() => (picker = 'tags')} />
        <Btn label="Link together" icon="link" title="Each one lists the others under Linked" disabled={ui.multi.length < 2} onclick={linkTogether} />
        <Btn label="Merge into one" icon="layers" title={mergeable ? 'One of them stays, and takes in the others' : 'Only items of one type merge'} disabled={!mergeable} onclick={() => (merging = [...ui.multi])} />
      </div>
      <div class="gap wrap">
        <Btn label={allFav ? 'Remove from favorites' : 'Add to favorites'} icon="star" onclick={() => ui.bulk('favourite', { flag: !allFav })} />
        <Btn label={allPin ? 'Unpin' : 'Pin to the top'} icon="keep" onclick={() => ui.bulk('pin', { flag: !allPin })} />
        {#if allHidden}
          <Btn label="Remove from hidden shelf" icon="visibility_lock" onclick={hide} />
        {:else}
          <Btn label="Put on the hidden shelf" icon="visibility_lock" title="Out of lists and autofill until you open the shelf" onclick={hide} />
        {/if}
        <Btn label="Move to trash" icon="delete" variant="danger" onclick={trash} />
      </div>
    {/if}
    {#if !ui.selecting}
      <p class="dim small">Hold {host().os === 'mac' ? '⌘' : 'Ctrl'} and click rows to add or remove them. Shift-click chooses a range, and {chordLabel('Mod+A', host().os)} in the list chooses everything in it.</p>
    {/if}
  </div>
</div>

{#if merging}
  <MergeDialog ids={merging} onclose={() => (merging = null)} />
{/if}

{#if picker === 'folder'}
  <Pickers kind="folder" current={sharedFolder} onclose={() => (picker = null)} onpick={(folder) => void ui.bulk('folder', { folder }).then(done)} />
{:else if picker === 'colour'}
  <Pickers kind="colour" current={sharedColour} onclose={() => (picker = null)} onpick={(color) => void ui.bulk('color', { color }).then(done)} />
{:else if picker === 'tags'}
  <Pickers kind="tags" current={sharedTags} onclose={() => (picker = null)} onpick={(next) => void retag(next)} />
{/if}

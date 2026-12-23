<script lang="ts">
  import Dialog from '../parts/Dialog.svelte';
  import Row from '../parts/Row.svelte';
  import { overlays } from '../parts/floating.svelte';
  import PlaceDialog from './PlaceDialog.svelte';
  import { places, type Place } from './places.svelte';

  // What a place's row opens, on the backup page and the sync page: change it, or drop it.
  // `onrestore` adds bringing back a copy, for the backup page.
  let { place, onclose, onrestore }: { place: Place; onclose: () => void; onrestore?: () => void } = $props();

  let editing = $state(false);

  async function stopUsing() {
    const { id, label } = place;
    onclose();
    const yes = await overlays.ask({
      title: `Stop using ${label}?`,
      body: 'WM Pass forgets this place and its login, for backups and for sync. Copies already there stay where they are.',
      action: 'Stop using it',
      danger: true,
    });
    if (yes) await places.remove(id);
  }
</script>

{#if editing}
  <PlaceDialog existing={place} {onclose} />
{:else}
  <Dialog title={place.label} {onclose}>
    <div style="border:1px solid var(--hair);border-radius:var(--r-m);overflow:hidden">
      {#if onrestore}
        <Row title="Bring back a copy" help="action.restore_copy" sub="Merge an older copy into this vault" icon="history" chevron onclick={onrestore} />
      {/if}
      <Row title="Change the details" icon="edit" chevron onclick={() => (editing = true)} />
      <Row title="Stop using it" help="action.place_stop" icon="delete" danger chevron onclick={stopUsing} />
    </div>
  </Dialog>
{/if}

<script lang="ts">
  import Group from '../parts/Group.svelte';
  import { pass } from '../engine/pass.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import Choice from './Choice.svelte';
  import { withNoLimit } from './limits';
  import Toggle from './Toggle.svelte';

  let limit = $state<number | null>(null);
  $effect(() => {
    void pass.info().then((info) => (limit = info.history_limit));
  });
  const limits = $derived(withNoLimit([5, 10, 20, 50], limit ?? 0).map((n) => [n, n === 0 ? 'All of them' : String(n)] as [number, string]));
  const reveals = $derived(withNoLimit([15, 45, 120], prefs.v.reveal_seconds).map((n) => [n, n === 0 ? 'Leaving' : lasting(n)] as [number, string]));

  function lasting(seconds: number) {
    if (seconds % 60) return `${seconds} seconds`;
    return seconds === 60 ? '1 minute' : `${seconds / 60} minutes`;
  }
</script>

<Group title="Buttons at the top">
  <Toggle title="Show them" icon="touch_app" pref="entry_actions" />
  <Toggle title="Copy username" icon="person" pref="entry_action_username" />
  <Toggle title="Open site" icon="open_in_new" pref="entry_action_open" />
</Group>
<Group title="Fields">
  <Toggle title="Click a field to copy it" icon="content_copy" pref="tap_copies" />
  <Choice title="Hide shown secrets after" icon="timer" pref="reveal_seconds" options={reveals} />
  <Toggle title="Color digits and symbols" sub="Makes a password easier to read aloud or retype." icon="palette" pref="colour_secrets" />
</Group>
{#if limit !== null}
  <Group title="History">
    <Choice title="Old passwords to keep" help="action.history_keep" icon="history" value={limit} options={limits} onchange={(value) => { limit = value; void pass.change('vault.prefs', { history_limit: value }); }} />
  </Group>
{/if}

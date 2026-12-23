<script lang="ts">
  import Group from '../parts/Group.svelte';
  import Row from '../parts/Row.svelte';
  import Switch from '../parts/Switch.svelte';
  import type { IconName } from '../engine/icons.svelte';
  import { prefs } from '../engine/prefs.svelte';
  import { ui } from '../vault/ui.svelte';
  import Toggle from './Toggle.svelte';

  const SECTIONS: [string, string, IconName][] = [
    ['sites', 'Websites and apps', 'language'],
    ['otp', 'One-time code', 'pin'],
    ['notes', 'Notes', 'sticky_note_2'],
    ['custom', 'More fields', 'tag'],
    ['questions', 'Security questions', 'help'],
    ['organise', 'Organize', 'folder'],
    ['details', 'More details', 'tune'],
    ['extras', 'Files, links and reminder', 'attach_file'],
  ];
  const open = $derived(prefs.listOf('editor_open'));
</script>

<Group title="Sections open at the start" help="setting.editor_open">
  {#each SECTIONS as [key, name, icon] (key)}
    <Row title={name} {icon}>
      <Switch checked={open.includes(key)} label={name} onchange={(on) => prefs.toggleInList('editor_open', key, on)} />
    </Row>
  {/each}
</Group>
<Group title="Behavior">
  <Toggle title="Remember what I open" sub="A section you open or close stays that way next time." icon="history" pref="editor_remember" />
  <Toggle title="Fold less used fields" sub="Such as a card’s PIN or a database’s connection string." icon="expand_more" pref="editor_fold_details" />
  <Toggle title="Start logins with a password" sub="Fill in a generated password on every new login." icon="casino" pref="editor_generate" />
  <Toggle title="Tag new items" sub="A new item without tags gets the ones its site suggests, such as Banking or Social." icon="sell" pref="auto_tag" />
  {#if prefs.v.auto_tag}
    <Toggle title="Use guesses too" sub="Also tags from the offline model’s guess when no list knows the site. It is wrong more often." icon="sell" pref="auto_tag_guess" />
  {/if}
  <Row title="Add suggested tags" sub="Tag the items already in the vault, after a look." icon="sell" help="action.bulk_tags" onclick={() => (ui.section = 'settings/tags')} />
</Group>

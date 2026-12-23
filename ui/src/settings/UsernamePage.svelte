<script lang="ts">
  import { untrack } from 'svelte';
  import Btn from '../parts/Btn.svelte';
  import Field from '../parts/Field.svelte';
  import Group from '../parts/Group.svelte';
  import Icon from '../parts/Icon.svelte';
  import IconBtn from '../parts/IconBtn.svelte';
  import Spinner from '../parts/Spinner.svelte';
  import Tile from '../parts/Tile.svelte';
  import { host, type UsernameSite } from '../engine/host';
  import { pass } from '../engine/pass.svelte';
  import NetGate from './NetGate.svelte';
  import { networkExists, online } from './net.svelte';

  // `check` sites are asked by the engine, `page` sites are read in a hidden window, and `link`
  // sites are only opened. Every one comes with where a name's page lives there and its mark.
  type Answer = 'checking' | 'free' | 'taken' | 'unknown' | 'open' | { failed: string };

  /** More would be a few hundred requests at once, which sites start refusing. */
  const MAX_NAMES = 10;
  /** Questions out at a time, so no site sees a burst. */
  const AT_ONCE = 6;

  let typed = $state('');
  let known = $state.raw<UsernameSite[]>([]);
  // By name, then site.
  let answers = $state<Record<string, Answer>>({});
  // The names the answers are for, which may no longer be what the field holds.
  let names = $state.raw<string[]>([]);
  // The one whose sites are listed below.
  let asked = $state('');
  // Counts the runs, so an answer to an earlier one is dropped.
  let run = 0;
  let problem = $state<string | null>(null);

  // Sites that answer a plain request are asked from here when this shell has a network. TikTok
  // and Instagram only answer a browser that runs their scripts: the desktop and phone apps open
  // a hidden one, and the extension asks the desktop app to, over its link.
  const remote = host().usernames;
  const local = networkExists();
  const pagesRemote = !!remote && !host().checkUsernamePage;
  // Where no hidden window can be opened, a page site can only be looked at by hand.
  const pagesHere = !!host().checkUsernamePage || pagesRemote;

  async function loadSites() {
    try {
      known = local ? (await pass.engine<UsernameSite[]>('usernames.site_list', {}, {})).json : await remote!.siteList();
      problem = null;
    } catch (failure: any) {
      problem = sentence(failure.message);
    }
  }

  $effect(() => {
    if (local || remote) untrack(() => void loadSites());
  });

  const sites = $derived(known.filter((s) => s.kind !== 'link'));
  const linked = $derived(known.filter((s) => s.kind === 'link'));
  const checkable = $derived(sites.filter((s) => s.kind === 'check' || pagesHere));
  const pending = $derived(namesIn(typed));

  /** The names typed: spaces, commas, semicolons and new lines all part them. */
  function namesIn(text: string): string[] {
    const all = text.split(/[\s,;]+/).map((word) => word.replace(/^@/, ''));
    return [...new Set(all.filter(Boolean))].slice(0, MAX_NAMES);
  }

  const key = (who: string, site: UsernameSite) => `${who}\n${site.name}`;

  function sentence(message: unknown) {
    const text = String(message ?? '') || 'No answer';
    return text.charAt(0).toUpperCase() + text.slice(1);
  }

  function page(site: UsernameSite, who: string) {
    return site.profile.replace('{}', encodeURIComponent(who));
  }

  function hostOf(site: UsernameSite) {
    try {
      return new URL(site.profile.replace('{}', 'x')).hostname.replace(/^www\./, '');
    } catch {
      return '';
    }
  }

  function shortPage(site: UsernameSite, who: string) {
    return page(site, who).replace(/^https:\/\//, '').replace(/^www\./, '');
  }

  async function ask(site: UsernameSite, who: string): Promise<string> {
    if (site.kind === 'page') return pagesRemote ? remote!.check(site.name, who) : host().checkUsernamePage!(site.name, who, online());
    if (!local) return remote!.check(site.name, who);
    return (await pass.engine<{ answer: string }>('usernames.check', { site: site.name, name: who }, { online: online() })).json.answer;
  }

  async function check(site: UsernameSite, who: string) {
    const now = run;
    answers[key(who, site)] = 'checking';
    let answer: Answer;
    try {
      const word = await ask(site, who);
      answer = word === 'free' || word === 'taken' ? word : 'unknown';
    } catch (failure: any) {
      answer = { failed: sentence(failure?.message ?? failure) };
    }
    if (run === now) answers[key(who, site)] = answer;
  }

  /** Works through `jobs`, a few at a time. The rest is left when another run starts. */
  async function work(jobs: [UsernameSite, string][], atOnce: number) {
    const now = run;
    let next = 0;
    const worker = async () => {
      while (next < jobs.length && run === now) await check(...jobs[next++]);
    };
    await Promise.all(Array.from({ length: atOnce }, worker));
  }

  async function checkAll() {
    const wanted = pending;
    if (wanted.length === 0 || running) return;
    run += 1;
    names = wanted;
    asked = wanted[0];
    answers = {};
    // The desktop app may have connected since the page opened.
    if (!local && remote && known.length === 0) await loadSites();
    const queries: [UsernameSite, string][] = [];
    const pages: [UsernameSite, string][] = [];
    for (const who of wanted) {
      for (const site of sites) {
        if (site.kind === 'page' && !pagesHere) answers[key(who, site)] = 'open';
        else {
          answers[key(who, site)] = 'checking';
          (site.kind === 'page' ? pages : queries).push([site, who]);
        }
      }
    }
    // Hidden windows take turns.
    void work(queries, AT_ONCE);
    void work(pages, 1);
  }

  function answersFor(who: string) {
    return checkable.map((s) => answers[key(who, s)]).filter((a) => a !== undefined);
  }
  function freeFor(who: string) {
    const all = answersFor(who);
    return all.includes('checking') ? '…' : `${all.filter((a) => a === 'free').length}/${checkable.length}`;
  }

  const every = $derived(names.flatMap(answersFor));
  const running = $derived(every.some((a) => a === 'checking'));
  const done = $derived(every.filter((a) => a !== 'checking').length);
  const total = $derived(checkable.length * names.length);
  const values = $derived(answersFor(asked));
  const free = $derived(values.filter((a) => a === 'free').length);
  const unclear = $derived(values.filter((a) => a === 'unknown' || typeof a === 'object').length);

  const WORDS: Record<string, string> = { free: 'Free', taken: 'Taken', unknown: 'No clear answer' };
</script>

<NetGate
  remote={!!remote}
  what={`Asks every site at once whether a name is taken. Each site learns the names you looked up. TikTok and Instagram only answer a browser, so their pages load in a hidden, private window that runs their scripts and keeps nothing afterwards${pagesRemote ? '; here the desktop app opens them, while it is connected and allows network features too' : ''}. X, Threads, Reddit and a few others refuse or give the same answer for every name, so their profile pages are linked for you to open yourself.`}
>
  <div class="stack" style="padding-bottom:14px;max-width:420px">
    <Field bind:value={typed} placeholder="One or more usernames, with spaces between" onenter={checkAll} />
    <div><Btn label={running ? 'Checking…' : pending.length > 1 ? `Check ${pending.length} names` : 'Check'} icon="person_search" variant="primary" disabled={running || pending.length === 0} onclick={checkAll} /></div>
    {#if !local && remote && known.length === 0 && problem}<p class="dim">Open the desktop app and connect it under Settings, Desktop app, to check names from here.</p>{/if}
    {#if pagesRemote && local}<p class="dimmer small">TikTok and Instagram are checked by the desktop app, so connect it under Settings, Desktop app, for those two.</p>{/if}
    {#if problem}<p class="danger-text">{problem}</p>{/if}
    {#if every.length > 0}
      <div class="stack" style="gap:6px">
        <p class="dim">
          {running
            ? `Checked ${done} of ${total}`
            : `${asked} is free on ${free} of ${checkable.length}.${unclear > 0 ? ` ${unclear} gave no clear answer.` : ''}`}
        </p>
        <div class="progress" role="progressbar" aria-label="Sites checked" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done}>
          <i style="width:{total === 0 ? 0 : (done * 100) / total}%"></i>
        </div>
      </div>
      {#if names.length > 1}
        <div class="gap wrap" role="group" aria-label="Names checked">
          {#each names as who (who)}
            <button type="button" class="chip" aria-pressed={asked === who} onclick={() => (asked = who)}>{who} {freeFor(who)}</button>
          {/each}
        </div>
      {/if}
    {/if}
  </div>

  {#if sites.length > 0}
    <Group title={names.length > 1 ? `${asked} on ${sites.length} sites` : `${sites.length} sites`}>
      {#each sites as site (site.name)}
        {@const answer = answers[key(asked, site)]}
        {@const failed = typeof answer === 'object' ? answer.failed : null}
        {@const opens = !!asked && answer !== undefined && answer !== 'checking'}
        <div class="set-row" class:act={opens}>
          {#if opens}<button type="button" class="hit" aria-label="Open {shortPage(site, asked)}" onclick={() => void host().openUrl(page(site, asked))}></button>{/if}
          <span style="display:flex;pointer-events:none"><Tile title={site.name} icon={site.icon} size={30} /></span>
          <span class="text">
            <span class="ell" style="display:block">{site.name}</span>
            <span class="sub ell" class:danger-text={!!failed} style="display:block">
              {failed ?? (site.kind === 'page' && !pagesHere ? 'Can only be checked by opening it' : opens ? shortPage(site, asked) : hostOf(site))}
            </span>
          </span>
          {#if answer === 'checking'}
            <Spinner size={16} label="Asking {site.name}" />
          {:else if failed}
            <IconBtn icon="refresh" label="Ask {site.name} again" onclick={() => void check(site, asked)} />
          {:else if answer === 'open'}
            <span class="dimmer" style="display:flex;pointer-events:none"><Icon name="open_in_new" size={18} /></span>
          {:else if answer}
            <span class:ok-text={answer === 'free'} class:dim={answer === 'taken'} class:dimmer={answer === 'unknown'} style="font-weight:500;pointer-events:none">{WORDS[answer as string]}</span>
          {/if}
        </div>
      {/each}
    </Group>
    <p class="dimmer small" style="margin-top:-10px;padding-bottom:18px">Click a site to open that name's page there.</p>
  {/if}

  {#if linked.length > 0}
    <Group title="Look for yourself" help="group.usernames.links">
      {#each linked as site (site.name)}
        <div class="set-row" class:act={!!asked}>
          {#if asked}<button type="button" class="hit" aria-label="Open {shortPage(site, asked)} in your browser" onclick={() => void host().openUrl(page(site, asked))}></button>{/if}
          <span style="display:flex;pointer-events:none"><Tile title={site.name} icon={site.icon} size={30} /></span>
          <span class="text">
            <span class="ell" style="display:block">{site.name}</span>
            <span class="sub ell" style="display:block">{asked ? shortPage(site, asked) : hostOf(site)}</span>
          </span>
          {#if asked}<span class="dimmer" style="display:flex;pointer-events:none"><Icon name="open_in_new" size={18} /></span>{/if}
        </div>
      {/each}
    </Group>
  {/if}
</NetGate>

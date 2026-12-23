<script lang="ts">
  // A phone's lock pattern on its grid of nine dots, each dot numbered in the order a finger
  // reaches it.
  let { value }: { value: string } = $props();

  const NAMES = ['top left', 'top middle', 'top right', 'middle left', 'center', 'middle right', 'bottom left', 'bottom middle', 'bottom right'];

  /** The dots of a pattern written as `2-6-7-1`, as 0 to 8, or none when it is not one. */
  const path = $derived.by(() => {
    const dots = value.split('-').map((n) => Number(n) - 1);
    return dots.length > 1 && dots.every((d) => Number.isInteger(d) && d >= 0 && d < 9) ? dots : [];
  });
  const at = (dot: number) => ({ x: (dot % 3) * 60 + 30, y: Math.floor(dot / 3) * 60 + 30 });
  const line = $derived(path.map((dot) => `${at(dot).x},${at(dot).y}`).join(' '));
</script>

{#if path.length}
  <svg class="lock-pattern" viewBox="0 0 180 180" role="img" aria-label="Lock pattern: {path.map((dot) => NAMES[dot]).join(', ')}">
    <polyline points={line} />
    {#each NAMES as _, dot}
      {@const order = path.indexOf(dot)}
      {#if order === 0}<circle class="first" cx={at(dot).x} cy={at(dot).y} r="17" />{/if}
      <circle class:on={order >= 0} cx={at(dot).x} cy={at(dot).y} r={order >= 0 ? 11 : 4} />
      {#if order >= 0}<text x={at(dot).x} y={at(dot).y}>{order + 1}</text>{/if}
    {/each}
  </svg>
{/if}

<style>
  .lock-pattern { display: block; width: 180px; height: 180px; margin: 0 auto 10px; }
  polyline { fill: none; stroke: var(--primary); stroke-width: 5; stroke-linecap: round; stroke-linejoin: round; opacity: 0.6; }
  circle { fill: var(--text3); }
  circle.on { fill: var(--primary); }
  circle.first { fill: none; stroke: var(--primary); stroke-width: 2; }
  text { fill: var(--bg); font-size: 11px; font-weight: 700; text-anchor: middle; dominant-baseline: central; }
</style>

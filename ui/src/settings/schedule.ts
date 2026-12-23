// When a place's scheduled backup is due. Kept apart from the places store, with nothing imported,
// so it can be tested by itself.

export interface RunResult {
  /** When the last run ended, a backup or a sync. */
  at_ms: number;
  problem: string | null;
  /** When a backup last arrived there and was read back. Kept when a later one fails. */
  ok_ms?: number;
  /** Backups that failed since then, and when the last of them did. */
  failures?: number;
  failed_ms?: number;
}

const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;
/** A failed backup is tried again on each hourly look this many times, then every few hours. */
const QUICK_TRIES = 3;
const SLOW_RETRY_MS = 6 * HOUR_MS;

/** What a place's record says after a run. A sync says nothing about the backups there. */
export function noted(last: RunResult | undefined, problem: string | null, now: number, backup: boolean): RunResult {
  const run: RunResult = { ...last, at_ms: now, problem };
  if (!backup) return run;
  if (problem) return { ...run, failures: (last?.failures ?? 0) + 1, failed_ms: now };
  return { at_ms: now, problem, ok_ms: now };
}

/**
 * The places whose copy is due. `lastMs` stands in for a place with no backup recorded: it is when
 * the whole schedule last ran, from before each place kept its own time.
 */
export function due<P extends { id: string; backup: boolean }>(places: P[], runs: Record<string, RunResult>, now: number, everyDays: number, lastMs: number): P[] {
  if (everyDays <= 0) return [];
  // A time ahead of now is from a clock that has since been set back, and must not hold backups up.
  const passed = (since: number, wait: number) => since > now || now - since >= wait;
  return places.filter((place) => {
    if (!place.backup) return false;
    const run = runs[place.id];
    const failures = run?.failures ?? 0;
    if (failures >= QUICK_TRIES && !passed(run.failed_ms ?? 0, SLOW_RETRY_MS)) return false;
    return passed(run?.ok_ms ?? (failures ? 0 : lastMs), everyDays * DAY_MS);
  });
}

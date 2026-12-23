// The backup copies at a place: what they are called, and which are the oldest. Kept apart from the
// places store, with nothing imported, so it can be tested by itself.
//
// Age comes from the time in the name, never from the place's own time for a file: that is often
// when the file was last moved, and some places, such as Git, have none.

const PREFIX = 'wmpass-backup-';
const EXTENSION = '.wmbackup';
const STAMP = new RegExp(`^${PREFIX}(\\d{4})(\\d{2})(\\d{2})-(\\d{2})(\\d{2})(\\d{2})`);

/** What a copy made now is called. Every client puts the same stamp there, in UTC. */
export function copyName(now: Date): string {
  const two = (n: number) => String(n).padStart(2, '0');
  const day = `${now.getUTCFullYear()}${two(now.getUTCMonth() + 1)}${two(now.getUTCDate())}`;
  return `${PREFIX}${day}-${two(now.getUTCHours())}${two(now.getUTCMinutes())}${two(now.getUTCSeconds())}${EXTENSION}`;
}

/** When a copy was made, from its name, or 0 when that does not say. */
export function madeAt(name: string): number {
  const m = STAMP.exec(name);
  return m ? Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]) : 0;
}

/** The copies among what is at a place, newest first, each with the time it was made. */
export function newestFirst<F extends { name: string; modified_ms: number }>(listing: F[]): F[] {
  return listing
    .filter((f) => f.name.startsWith(PREFIX) && f.name.endsWith(EXTENSION))
    .map((f) => ({ ...f, modified_ms: madeAt(f.name) || f.modified_ms }))
    .sort((a, b) => b.modified_ms - a.modified_ms || (a.name > b.name ? -1 : 1));
}

/**
 * The copies to remove once `name` has arrived, when `keep` of them stay. Never the one just
 * written, whatever the clock says, and never a file whose name gives no time. 0 keeps them all.
 */
export function outdated<F extends { name: string; modified_ms: number }>(listing: F[], name: string, keep: number): F[] {
  if (!(keep > 0)) return [];
  return newestFirst(listing.filter((f) => madeAt(f.name)))
    .slice(keep)
    .filter((f) => f.name !== name);
}

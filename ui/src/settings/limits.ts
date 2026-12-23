/**
 * The amounts a setting offers, with the present one added when another device set one that is not
 * among them. 0 means no limit, so it goes last.
 */
export function withNoLimit(offered: number[], current: number): number[] {
  return [...new Set([...offered, current])].filter((n) => n > 0).sort((a, b) => a - b).concat(0);
}

// The rapid-switch rule: an area triggered again within RAPID_MS of its
// last trigger (holding a key through tabs, arrowing through feeds, a menu
// opened and closed at once) shows at once, without the dissolve. It plays
// again once people pause. Pure (the clock is injected) so it can be tested.

/** Triggers closer together than this show at once. */
export const RAPID_MS = 300;

/**
 * Returns `calm(key)`: whether area `key` has been quiet for `gap` ms
 * since its previous trigger (true the first time). Every call counts as a
 * trigger, so a run of quick ones stays instant until a pause.
 */
export function createCalm(now: () => number, gap = RAPID_MS): (key: string) => boolean {
  const last = new Map<string, number>();
  return (key) => {
    const t = now();
    const prev = last.get(key);
    last.set(key, t);
    return prev === undefined || t - prev >= gap;
  };
}

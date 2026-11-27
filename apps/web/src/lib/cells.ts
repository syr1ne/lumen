// Rows of cells people can reorder and hide (the reader toolbar, the view
// strip): the saved choice is `{ order, hidden }`, and items the app adds
// later appear in their default place.

export interface CellChoice<T> {
  order: T[];
  hidden: T[];
  /** Items hidden by default that people chose to show. */
  shown?: T[];
}

export function isCellChoice<T>(valid: (v: unknown) => v is T) {
  return (v: unknown): v is CellChoice<T> => {
    if (!v || typeof v !== "object") return false;
    const c = v as Partial<CellChoice<unknown>>;
    if (c.shown !== undefined && !Array.isArray(c.shown)) return false;
    return (
      Array.isArray(c.order) &&
      Array.isArray(c.hidden) &&
      [...c.order, ...c.hidden, ...(c.shown ?? [])].every(valid)
    );
  };
}

/**
 * Every item in the chosen order. Saved items that no longer exist are
 * dropped; items missing from the saved order go after the item they
 * follow by default. `fixed` stays first.
 */
export function orderCells<T>(all: readonly T[], choice: CellChoice<T>, fixed?: T): T[] {
  const out = choice.order.filter((x, i) => all.includes(x) && choice.order.indexOf(x) === i && x !== fixed);
  all.forEach((item, i) => {
    if (out.includes(item) || item === fixed) return;
    // After its default predecessor, or first.
    let at = 0;
    for (let j = i - 1; j >= 0; j--) {
      const k = out.indexOf(all[j] as T);
      if (k >= 0) {
        at = k + 1;
        break;
      }
    }
    out.splice(at, 0, item);
  });
  return fixed === undefined ? out : [fixed, ...out];
}

/** Whether an item is hidden: by choice, or by default unless people chose to show it. */
export function isHiddenCell<T>(choice: CellChoice<T>, item: T, defaultHidden?: readonly T[]): boolean {
  return choice.hidden.includes(item) || (!!defaultHidden?.includes(item) && !choice.shown?.includes(item));
}

/** The shown items, in order. */
export function visibleCells<T>(
  all: readonly T[],
  choice: CellChoice<T>,
  fixed?: T,
  defaultHidden?: readonly T[],
): T[] {
  return orderCells(all, choice, fixed).filter((x) => x === fixed || !isHiddenCell(choice, x, defaultHidden));
}

/** Moves item `i` by `delta` places (never before `fixed`). */
export function moveCell<T>(ordered: readonly T[], i: number, delta: number, fixed?: T): T[] {
  const j = i + delta;
  const min = fixed === undefined ? 0 : 1;
  if (i < min || j < min || j >= ordered.length) return [...ordered];
  const next = [...ordered];
  [next[i], next[j]] = [next[j] as T, next[i] as T];
  return next;
}

/** Shows or hides one item (`defaultHidden`: items hidden until people show them). */
export function toggleCell<T>(
  choice: CellChoice<T>,
  item: T,
  show: boolean,
  defaultHidden?: readonly T[],
): CellChoice<T> {
  const hidden = choice.hidden.filter((x) => x !== item);
  const shown = (choice.shown ?? []).filter((x) => x !== item);
  if (show && defaultHidden?.includes(item)) shown.push(item);
  const next: CellChoice<T> = { order: choice.order, hidden: show ? hidden : [...hidden, item] };
  return shown.length > 0 ? { ...next, shown } : next;
}

import { createMemo, For, type JSX } from "solid-js";

/**
 * Like <For>, but rows keep their identity by key rather than by object:
 * when the list is rebuilt (fresh objects from a recomputed tree), a row
 * whose key is still there stays mounted and reads the new object, so its
 * DOM, focus, local state and listeners survive. Only rows whose key left
 * the list are removed.
 */
export function ByKey<T>(props: {
  each: readonly T[];
  by: (item: T) => string | number;
  children: (item: () => T) => JSX.Element;
}): JSX.Element {
  const byKey = createMemo(() => new Map(props.each.map((x) => [props.by(x), x] as const)));
  const keys = createMemo(() => [...byKey().keys()]);
  return (
    <For each={keys()}>
      {(key) => {
        // A removed key keeps its last item until <For> drops the row.
        const item = createMemo<T>((prev) => byKey().get(key) ?? prev, byKey().get(key) as T);
        return props.children(item);
      }}
    </For>
  );
}

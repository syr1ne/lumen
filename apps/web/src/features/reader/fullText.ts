// The reader's "full text" toggle: the website's article instead of the
// feed's text, fetched once and then shown per opening. An answer that comes
// back after another entry opened is ignored: it mustn't switch that entry
// to "full text", keep its button busy or show the other one's error.

import { createEffect, createSignal, on } from "solid-js";

export function createFullText(options: {
  /** The open entry's id (a change starts over). */
  openId: () => number | undefined;
  /** Whether the open entry already has its full text. */
  has: () => boolean;
  /** Fetches an entry's full text and stores it with the entry. */
  fetch: (id: number) => Promise<unknown>;
  /** What to say when fetching failed. */
  failed: (err: unknown) => string;
}) {
  const [shown, setShown] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  // Bumped by each request and each opening: only the latest request counts.
  let latest = 0;
  createEffect(
    on(options.openId, () => {
      latest++;
      setShown(false);
      setBusy(false);
      setError(undefined);
    }),
  );

  /** Shows the full text of `id` (the open entry), fetching it first when needed. */
  const load = async (id: number): Promise<void> => {
    if (id !== options.openId()) return;
    if (options.has()) {
      setShown(true);
      return;
    }
    const run = ++latest;
    setBusy(true);
    setError(undefined);
    try {
      await options.fetch(id);
      if (run === latest) setShown(true);
    } catch (err) {
      if (run === latest) setError(options.failed(err));
    } finally {
      if (run === latest) setBusy(false);
    }
  };

  return { shown, setShown, busy, error, load };
}

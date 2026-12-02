// The modal <dialog>s open now. A modal dialog sits in the top layer, above
// any z-index, and makes the rest of the page inert, so what has to stay
// usable over it goes inside the topmost one (the toasts: Undo after an
// action taken in a dialog), and what belongs to the page under it closes
// (an open menu).

import { createSignal } from "solid-js";

const [hosts, setHosts] = createSignal<readonly HTMLElement[]>([]);

/** An element inside the topmost open modal, where toasts go; none while no modal is open. */
export const modalHost = (): HTMLElement | undefined => hosts().at(-1);

/**
 * A modal opened; `host` is an empty element inside it. Returns a function
 * to call when it closes.
 */
export function modalOpened(host: HTMLElement): () => void {
  setHosts((all) => [...all.filter((h) => h !== host), host]);
  return () => setHosts((all) => all.filter((h) => h !== host));
}

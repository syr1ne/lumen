// The reader's windows, mounted once by the layout and loaded on first use:
// quick look and the "open a link to another site?" question.

import { lazy, Show } from "solid-js";
import type { EntrySummary } from "../../api/client";
import { pendingLink } from "./links";
import { quickLook } from "./peek";

const QuickLook = lazy(() => import("./QuickLook"));
const LinkWarning = lazy(() => import("./LinkWarning"));

export function ReaderHosts(props: { entries: () => readonly EntrySummary[]; onOpen: (id: number) => void }) {
  return (
    <>
      <Show when={quickLook() !== undefined}>
        <QuickLook entries={props.entries} onOpen={props.onOpen} />
      </Show>
      <Show when={pendingLink()}>
        <LinkWarning />
      </Show>
    </>
  );
}

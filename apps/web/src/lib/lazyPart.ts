// Parts of the app loaded when first shown (Solid's `lazy`): the lightbox,
// quick look, settings, dialogs. Their load can fail (offline the first
// time one opens, a server error, a build gone after an upgrade); with plain
// `lazy` that error reaches the crash screen and takes the open article with
// it. Here the part shows nothing and a toast says why, and the next time it
// is shown it loads again. A build that is really gone reloads the page
// (lib/staleBuild.ts).

import { type Component, type ComponentProps, createComponent, lazy } from "solid-js";
import { toast } from "../components/Toasts";
import { t } from "../i18n";

/** `lazy`, but a failed load shows nothing and a toast, and is tried again next time. */
// biome-ignore lint/suspicious/noExplicitAny: the same bound as Solid's `lazy`.
export function lazyPart<T extends Component<any>>(load: () => Promise<{ default: T }>): T {
  const nothing = (() => null) as unknown as T;
  const make = () =>
    lazy<T>(() =>
      load().catch((err: unknown) => {
        console.error(err);
        // The next time the part is shown, it loads again.
        current = make();
        toast({ title: t("error.part_unavailable"), error: true });
        return { default: nothing };
      }),
    );
  let current = make();
  return ((props: ComponentProps<T>) => createComponent(current, props)) as unknown as T;
}

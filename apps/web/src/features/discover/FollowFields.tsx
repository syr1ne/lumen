// The add-feed window's (and page to feed's) category, folder and Hide
// fields, in that order: the category decides which folders are offered.

import { type Accessor, createMemo, createSignal, For, Show } from "solid-js";
import type { Library } from "../../api/client";
import { useFullLibrary, useLibrary } from "../../api/queries";
import { t } from "../../i18n";
import { hiddenUnlocked } from "../hidden/lock";
import { CATEGORY_KEYS } from "../layout/categories";
import { currentTab } from "../layout/state";
import { FolderSelect } from "../library/LibraryDialogs";
import { type CategoryChoice, defaultChoice, followCategory, keepFolder } from "./follow";

/** The fields' state; `suggested` is the feed's own suggestion, when known. */
export function createFollowState(initialFolder: number | null, suggested: Accessor<number | undefined>) {
  const visible = useLibrary();
  const full = useFullLibrary();
  const [touched, setTouched] = createSignal(false);
  const [picked, setPicked] = createSignal<CategoryChoice>(0);
  // In the Hidden tab, new feeds are hidden unless people say otherwise.
  const [hide, setHide] = createSignal(currentTab() === "hidden");
  const [folder, setFolder] = createSignal<number | null>(initialFolder);
  /** Until people choose, the tab's category (or the feed's suggestion). */
  const choice = createMemo<CategoryChoice>(() => {
    if (touched()) return picked();
    const own = full.data?.folders.find((f) => f.id === folder())?.category;
    return own ?? defaultChoice(currentTab(), suggested());
  });
  /** Hidden folders only while unlocked and hiding the feed. */
  const library = (): Library | undefined => (hide() && hiddenUnlocked() ? full.data : visible.data);
  return {
    choice,
    choose: (c: CategoryChoice) => {
      setTouched(true);
      setPicked(c);
      setFolder(keepFolder(library(), c, folder()));
    },
    folder,
    setFolder,
    hide,
    /** Unhiding the feed: a hidden folder picked meanwhile isn't kept (the list no longer shows it). */
    setHide: (on: boolean) => {
      setHide(on);
      const id = folder();
      if (!on && id != null && !visible.data?.folders.some((f) => f.id === id)) setFolder(null);
    },
    library,
    suggested,
    /** What `POST /subscriptions` needs from these fields. */
    body: () => ({
      folder_id: folder(),
      view_type: followCategory(library(), choice(), folder(), suggested()),
      hidden: hide(),
    }),
  };
}

type FollowState = ReturnType<typeof createFollowState>;

export function FollowFields(props: { state: FollowState }) {
  const s = props.state;
  return (
    <>
      <label>
        {t("category.label")}
        <select
          name="category"
          onChange={(e) => {
            const v = e.currentTarget.value;
            s.choose(v === "all" ? "all" : Number(v));
          }}
        >
          <option value="all" selected={s.choice() === "all"}>
            {t("category.all_choice")}
          </option>
          <For each={CATEGORY_KEYS}>
            {(key, i) => (
              <option value={i()} selected={s.choice() === i()}>
                {t(key)}
                {i() === s.suggested() ? ` · ${t("feed.suggested")}` : ""}
              </option>
            )}
          </For>
        </select>
      </label>
      <label>
        {t("folder.label")}
        <FolderSelect
          name="folder"
          value={s.folder()}
          category={s.choice() === "all" ? undefined : (s.choice() as number)}
          library={s.library()}
          onChange={s.setFolder}
        />
      </label>
      <label class="check">
        <input type="checkbox" checked={s.hide()} onChange={(e) => s.setHide(e.currentTarget.checked)} />
        <span>
          {t("hidden.hide")}
          <small class="muted"> · {t("hidden.hide_hint")}</small>
        </span>
      </label>
      <Show when={s.choice() === "all" && s.folder() == null}>
        <p class="muted small">
          {t("category.all_choice_hint", {
            category: t(CATEGORY_KEYS[s.body().view_type] ?? "category.articles"),
          })}
        </p>
      </Show>
    </>
  );
}

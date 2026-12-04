import { useLocation, useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { api, type Folder, type Library, type Subscription, unwrap } from "../../api/client";
import {
  dropFeedsFromLists,
  keys,
  markRead,
  refreshLists,
  useFullLibrary,
  useLibrary,
} from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { toast } from "../../components/Toasts";
import { dateTime, type Key, relativeTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";
import { sortOrder } from "../../lib/prefs";
import { readPref, writePref } from "../../lib/storage";
import { CATEGORY, CATEGORY_KEYS, tabPath } from "../layout/categories";
import { currentTab } from "../layout/state";
import {
  editing,
  newFolderOpen,
  newFolderParent,
  setEditing,
  setNewFolderOpen,
  setNewFolderParent,
} from "../layout/ui";
import {
  deleteFolderWithUndo,
  INTERVALS,
  intervalLabel,
  refetchSubscription,
  refreshSubscription,
  unsubscribeWithUndo,
} from "./actions";
import { expandCategoryGroup, expandFolder, groupKey } from "./sidebarState";
import { folderChoices, hiddenLibrary, inherited, isHiddenFolder, isHiddenSub } from "./tree";

/**
 * A folder picker: one category's folders (a folder holds only its
 * category's feeds), or every folder grouped by category. `exclude` leaves
 * out a folder and everything inside it; `library` replaces the visible
 * library (the Hidden tab's folders).
 */
export function FolderSelect(props: {
  name: string;
  value?: number | null | undefined;
  exclude?: number;
  category?: number | undefined;
  library?: Library | undefined;
  onChange?: (id: number | null) => void;
}) {
  const visible = useLibrary();
  const library = () => props.library ?? visible.data;
  const options = createMemo(() => folderChoices(library(), props.exclude, props.category));
  /** With every category: the folders of each, under its name. */
  const groups = createMemo(() =>
    props.category === undefined
      ? CATEGORY_KEYS.map((key, category) => ({
          key,
          items: options().filter((o) => o.category === category),
        })).filter((g) => g.items.length > 0)
      : [],
  );
  return (
    <select
      name={props.name}
      onChange={(e) => props.onChange?.(e.currentTarget.value ? Number(e.currentTarget.value) : null)}
    >
      <option value="" selected={props.value == null}>
        {t("folder.none")}
      </option>
      <Show
        when={props.category === undefined}
        fallback={
          <For each={options()}>
            {(o) => (
              <option value={o.id} selected={o.id === props.value}>
                {o.label}
              </option>
            )}
          </For>
        }
      >
        <For each={groups()}>
          {(g) => (
            <optgroup label={t(g.key)}>
              <For each={g.items}>
                {(o) => (
                  <option value={o.id} selected={o.id === props.value}>
                    {o.label}
                  </option>
                )}
              </For>
            </optgroup>
          )}
        </For>
      </Show>
    </select>
  );
}

/** A category picker (the six categories). */
function CategorySelect(props: {
  name: string;
  value: number;
  onChange?: (category: number) => void;
  /** A note after a category's name (the feed's suggestion). */
  note?: (category: number) => string | undefined;
}) {
  return (
    <select name={props.name} onChange={(e) => props.onChange?.(Number(e.currentTarget.value))}>
      <For each={CATEGORY_KEYS}>
        {(key, i) => (
          <option value={i()} selected={i() === props.value}>
            {t(key)}
            {props.note?.(i()) ? ` · ${props.note(i())}` : ""}
          </option>
        )}
      </For>
    </select>
  );
}

/** The category a new folder got last on the All tab (offered first next time). */
function lastFolderCategory(): number {
  const saved = readPref("newFolderCategory");
  return typeof saved === "number" && saved >= 0 && saved <= 5 ? saved : CATEGORY.articles;
}

/** "Inherit / On / Off" for a setting a folder can hand down; the inherit choice says what it inherits. */
function TriState(props: {
  name: string;
  value: boolean | null | undefined;
  /** What a folder above says; `undefined` when none does (the default is off). */
  inherits: boolean | undefined;
  label: string;
  hint?: string;
}) {
  const word = (on: boolean) => (on ? t("setting.on") : t("setting.off"));
  return (
    <label>
      {props.label}
      <select name={props.name}>
        <option value="" selected={props.value == null}>
          {props.inherits === undefined
            ? t("setting.default", { value: word(false) })
            : t("setting.inherit", { value: word(props.inherits) })}
        </option>
        <option value="on" selected={props.value === true}>
          {t("setting.on")}
        </option>
        <option value="off" selected={props.value === false}>
          {t("setting.off")}
        </option>
      </select>
      <Show when={props.hint}>
        <small class="muted">{props.hint}</small>
      </Show>
    </label>
  );
}

function triValue(form: FormData, name: string): boolean | null {
  const v = String(form.get(name) ?? "");
  return v === "on" ? true : v === "off" ? false : null;
}

/** Refresh interval: inherited / automatic, the presets, and a custom value if one is set. */
function IntervalSelect(props: {
  name: string;
  value: number | null | undefined;
  inherits: number | undefined;
}) {
  const choices = () =>
    props.value != null && !(INTERVALS as readonly number[]).includes(props.value)
      ? [...INTERVALS, props.value].sort((a, b) => a - b)
      : [...INTERVALS];
  return (
    <label>
      {t("interval.label")}
      <select name={props.name}>
        <option value="" selected={props.value == null}>
          {props.inherits === undefined
            ? t("interval.automatic")
            : t("interval.inherit", { value: intervalLabel(props.inherits) })}
        </option>
        <For each={choices()}>
          {(secs) => (
            <option value={secs} selected={secs === props.value}>
              {intervalLabel(secs)}
            </option>
          )}
        </For>
      </select>
    </label>
  );
}

function numberOrNull(form: FormData, name: string): number | null {
  const raw = String(form.get(name) ?? "");
  return raw ? Number(raw) : null;
}

function folderValue(form: FormData, name: string): number | null {
  const raw = String(form.get(name) ?? "");
  return raw ? Number(raw) : null;
}

/**
 * A new folder, in the current tab's category; on the All and Hidden tabs
 * the dialog asks which (the last one chosen first). A subfolder has its
 * parent's category; in the Hidden tab the folder is hidden.
 */
export function NewFolderDialog() {
  const qc = useQueryClient();
  const full = useFullLibrary();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const inHidden = () => currentTab() === "hidden";
  const parentFolder = () => full.data?.folders.find((f) => f.id === newFolderParent());
  /** The category the tab or the parent decides, if they do. */
  const fixed = () => {
    const parent = parentFolder();
    if (parent) return parent.category;
    const tab = currentTab();
    return typeof tab === "number" ? tab : undefined;
  };
  const [chosen, setChosen] = createSignal(lastFolderCategory());
  const category = () => fixed() ?? chosen();
  const [parent, setParent] = createSignal<number | null>(null);
  createEffect(
    on(newFolderOpen, (open) => {
      if (!open) return;
      setError(undefined);
      setParent(newFolderParent() ?? null);
    }),
  );
  const parents = () => (inHidden() && full.data ? hiddenLibrary(full.data) : undefined);
  const close = () => {
    setNewFolderOpen(false);
    setNewFolderParent(undefined);
    setError(undefined);
  };
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    // A second Enter while saving would make a second folder.
    if (busy()) return;
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const parentId = folderValue(form, "parent");
    setBusy(true);
    try {
      const folder = await unwrap(
        api.POST("/api/v1/folders", {
          body: { name: String(form.get("name")), parent_id: parentId, category: category() },
        }),
      );
      if (inHidden()) {
        try {
          await unwrap(
            api.PATCH("/api/v1/folders/{id}", {
              params: { path: { id: folder.id } },
              body: { hidden: true },
            }),
          );
        } catch (err) {
          // Not left visible (made for the Hidden tab), nor made twice on a retry.
          await unwrap(api.DELETE("/api/v1/folders/{id}", { params: { path: { id: folder.id } } })).catch(
            () => {},
          );
          throw err;
        }
      }
      if (fixed() === undefined) writePref("newFolderCategory", category());
      await qc.invalidateQueries({ queryKey: keys.library });
      // Show the new folder where it went.
      expandCategoryGroup(groupKey(folder.category, inHidden()));
      if (parentId != null) expandFolder(parentId);
      close();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={newFolderOpen()} onClose={close} title={t("folder.new")}>
      <form class="stack" onSubmit={submit}>
        <label>
          {t("folder.name")}
          <input name="name" required maxLength={200} autofocus />
        </label>
        <Show
          when={fixed() === undefined}
          fallback={
            <p class="muted small" data-testid="new-folder-category">
              {t("folder.in_category", { category: t(CATEGORY_KEYS[category()] ?? "category.articles") })}
            </p>
          }
        >
          <label>
            {t("category.label")}
            <CategorySelect
              name="category"
              value={chosen()}
              onChange={(c) => {
                setChosen(c);
                setParent(null);
              }}
            />
          </label>
        </Show>
        <label>
          {t("folder.parent")}
          <FolderSelect
            name="parent"
            value={parent()}
            category={category()}
            library={parents()}
            onChange={setParent}
          />
        </label>
        <FormStatus error={error()} />
        <button class="button primary" type="submit" disabled={busy()}>
          {t("action.create")}
        </button>
      </form>
    </Dialog>
  );
}

/** Last checked, failing since, RSSHub: what the server knows about a feed. */
function FeedFacts(props: { sub: Subscription }) {
  return (
    <div class="feed-facts">
      <p class="muted small">
        <Show when={safeUrl(props.sub.url)} fallback={props.sub.url}>
          {(url) => (
            <a href={url()} target="_blank" rel="noopener noreferrer">
              {props.sub.url}
            </a>
          )}
        </Show>
        <Show when={props.sub.url.startsWith("rsshub://")}>
          {" "}
          <span class="chip">{t("feed.rsshub")}</span>
        </Show>
        <Show when={props.sub.url.startsWith("scrape://")}>
          {" "}
          <span class="chip">{t("feed.page_to_feed")}</span>
        </Show>
      </p>
      <p class="muted small">
        {props.sub.last_checked_at
          ? t("feed.checked", { time: relativeTime(props.sub.last_checked_at) })
          : t("feed.not_checked")}
      </p>
      <Show when={props.sub.error_count > 0 && props.sub.last_error}>
        <p class="form-error">
          {props.sub.error_since
            ? t("feed.failing_since", {
                date: dateTime(props.sub.error_since),
                error: props.sub.last_error ?? "",
              })
            : t("feed.error", { error: props.sub.last_error ?? "" })}
        </p>
      </Show>
    </div>
  );
}

export function EditSubscriptionDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  // Hidden feeds are edited from the Hidden tab too.
  const library = useFullLibrary();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const sub = createMemo(() => {
    const e = editing();
    return e?.kind === "subscription" ? library.data?.subscriptions.find((s) => s.id === e.id) : undefined;
  });
  const subId = createMemo(() => sub()?.id);
  // The folder chosen in the form decides what "inherit" means; the
  // category chosen decides which folders it can go into.
  const [folder, setFolder] = createSignal<number | null>(null);
  const [category, setCategory] = createSignal(0);
  /** The feed's own Hide (a feed in a hidden folder is hidden by the folder too). */
  const [hide, setHide] = createSignal(false);
  createEffect(
    on(subId, () => {
      const s = sub();
      // A request that failed after the last one closed doesn't show here.
      setError(undefined);
      setFolder(s?.folder_id ?? null);
      setCategory(s?.view_type ?? 0);
      setHide(s?.hidden ?? false);
    }),
  );
  /** A hidden feed may go into hidden folders too; other feeds only into shown ones. */
  const folders = () => {
    const s = sub();
    const data = library.data;
    return s && data && isHiddenSub(data, s) ? data : undefined;
  };
  const lib = (): Library => library.data ?? { folders: [], subscriptions: [] };
  const close = () => {
    setEditing(undefined);
    setError(undefined);
  };
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const s = sub();
    if (!s || busy()) return;
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const title = String(form.get("title") ?? "").trim();
    const hidden = hide();
    // Shown again: out of a hidden folder too, or the folder keeps it hidden
    // (as the menus' Show again does).
    const chosen = folderValue(form, "folder");
    const folderId =
      !hidden && chosen != null && library.data && isHiddenFolder(library.data, chosen) ? null : chosen;
    setBusy(true);
    setError(undefined);
    try {
      await unwrap(
        api.PATCH("/api/v1/subscriptions/{id}", {
          params: { path: { id: s.id } },
          body: {
            title: title || null,
            folder_id: folderId,
            hidden,
            view_type: Number(form.get("category")),
            refresh_interval_secs: numberOrNull(form, "interval"),
            paused: form.get("paused") === "on",
            full_text: triValue(form, "full_text"),
            mute_notifications: form.get("mute") === "on",
          },
        }),
      );
      // Hidden or shown: it leaves the lists of the other side at once. The
      // list on screen keeps its place (refreshLists).
      if (hidden !== s.hidden) dropFeedsFromLists(qc, new Set([s.feed_id]), (f) => !!f.hidden !== hidden);
      await Promise.all([qc.invalidateQueries({ queryKey: keys.library }), refreshLists(qc)]);
      if (hidden !== s.hidden) {
        const name = title || s.title;
        toast({ title: hidden ? t("hidden.feed_hidden", { name }) : t("hidden.feed_shown", { name }) });
        // Just hidden while open outside the Hidden tab: back to the tab.
        if (hidden && location.pathname === `/feed/${s.feed_id}`) navigate(tabPath(currentTab()));
        // Shown again while open in the Hidden tab: it isn't there any more.
        if (!hidden && location.pathname === `/hidden/feed/${s.feed_id}`) navigate("/hidden");
      }
      close();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={sub() !== undefined} onClose={close} title={t("feed.edit_title")}>
      <Show when={sub()}>
        {(s) => (
          <form class="stack" onSubmit={save}>
            <FeedFacts sub={s()} />
            <label>
              {t("feed.title")}
              <input name="title" value={s().custom_title ?? ""} placeholder={s().title} maxLength={300} />
            </label>
            <label>
              {t("category.label")}
              <CategorySelect
                name="category"
                value={category()}
                onChange={(c) => {
                  setCategory(c);
                  // A folder holds one category: another one means the top level.
                  const f = library.data?.folders.find((x) => x.id === folder());
                  if (f && f.category !== c) setFolder(null);
                }}
              />
            </label>
            <label>
              {t("folder.label")}
              <FolderSelect
                name="folder"
                value={folder()}
                category={category()}
                library={folders()}
                onChange={setFolder}
              />
            </label>
            <IntervalSelect
              name="interval"
              value={s().refresh_interval_secs}
              inherits={inherited(lib(), folder(), "refresh_interval_secs")}
            />
            <TriState
              name="full_text"
              label={t("setting.full_text")}
              hint={t("setting.full_text_hint")}
              value={s().full_text}
              inherits={inherited(lib(), folder(), "full_text")}
            />
            <label class="check">
              <input type="checkbox" name="mute" checked={s().mute_notifications} />
              {t("feed.mute_notifications")}
            </label>
            <label class="check">
              <input type="checkbox" name="paused" checked={s().paused} />
              {t("feed.pause_refreshing")}
            </label>
            <label class="check">
              <input type="checkbox" checked={hide()} onChange={(e) => setHide(e.currentTarget.checked)} />
              <span>
                {t("hidden.hide")}
                <small class="muted"> · {t("hidden.hide_hint")}</small>
              </span>
            </label>
            <FormStatus error={error()} />
            <div class="row">
              <button class="button primary" type="submit" disabled={busy()}>
                {t("action.save")}
              </button>
              <button class="button" type="button" onClick={() => void refreshSubscription(s().id)}>
                {t("feed.refresh")}
              </button>
              <button class="button" type="button" onClick={() => void refetchSubscription(s())}>
                {t("refetch.menu")}
              </button>
              <button
                class="button"
                type="button"
                onClick={() =>
                  void markRead(qc, { scope: "feed", id: s().feed_id })
                    .then((n) => toast({ title: t("library.marked_read", { n }) }))
                    .catch((err) => setError(errorText(err)))
                }
              >
                {t("action.mark_all_read")}
              </button>
              <button
                class="button danger"
                type="button"
                onClick={async () => {
                  const current = s();
                  close();
                  if (
                    (await unsubscribeWithUndo(qc, [current])) &&
                    location.pathname.endsWith(`/feed/${current.feed_id}`)
                  )
                    // Back to the tab the feed was in, not All.
                    navigate(location.pathname.startsWith("/hidden") ? "/hidden" : tabPath(currentTab()));
                }}
              >
                {t("feed.unsubscribe")}
              </button>
            </div>
          </form>
        )}
      </Show>
    </Dialog>
  );
}

/** The folder colours (`--folder-<name>` in library.css), with "none" first. */
const FOLDER_COLORS = ["red", "orange", "yellow", "green", "teal", "blue", "purple", "grey"] as const;

function ColorSwatches(props: { value: string | null | undefined }) {
  return (
    <fieldset>
      <legend>{t("folder.color")}</legend>
      <div class="swatches">
        <For each={[null, ...FOLDER_COLORS]}>
          {(c) => (
            <label class="swatch" data-color={c ?? "none"} title={c ? t(`color.${c}`) : t("color.none")}>
              <input
                type="radio"
                name="color"
                value={c ?? ""}
                checked={(props.value ?? null) === c}
                class="visually-hidden"
              />
              <span class="visually-hidden">{c ? t(`color.${c}`) : t("color.none")}</span>
            </label>
          )}
        </For>
      </div>
    </fieldset>
  );
}

const ORDER_CHOICES: [string, Key][] = [
  ["newest", "timeline.sorted_newest"],
  ["oldest", "timeline.sorted_oldest"],
];

/**
 * A folder's display setting (legacy dialogs.rs:271-294): its own value,
 * or the parent folder's, else the account's (named in the first option).
 */
function DisplaySelect(props: {
  name: string;
  label: string;
  value: string | null | undefined;
  inherits: string | undefined;
  account: string;
  choices: [string, Key][];
}) {
  const nameOf = (v: string) => {
    const key = props.choices.find(([id]) => id === v)?.[1];
    return key ? t(key) : v;
  };
  return (
    <label>
      {props.label}
      <select name={props.name}>
        <option value="" selected={props.value == null}>
          {props.inherits
            ? t("folder.display_inherit_parent", { value: nameOf(props.inherits) })
            : t("folder.display_inherit_account", { value: nameOf(props.account) })}
        </option>
        <For each={props.choices}>
          {([id, key]) => (
            <option value={id} selected={props.value === id}>
              {t(key)}
            </option>
          )}
        </For>
      </select>
    </label>
  );
}

export function EditFolderDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const library = useFullLibrary();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const folder = createMemo(() => {
    const e = editing();
    return e?.kind === "folder" ? library.data?.folders.find((f) => f.id === e.id) : undefined;
  });
  const folderId = createMemo(() => folder()?.id);
  const [parent, setParent] = createSignal<number | null>(null);
  const [category, setCategory] = createSignal(0);
  createEffect(
    on(folderId, () => {
      setError(undefined);
      setParent(folder()?.parent_id ?? null);
      setCategory(folder()?.category ?? 0);
    }),
  );
  /** Folders it can move into: the hidden ones too when it is hidden. */
  const parents = () => {
    const f = folder();
    const data = library.data;
    return f && data && isHiddenFolder(data, f.id) ? data : undefined;
  };
  const lib = (): Library => library.data ?? { folders: [], subscriptions: [] };
  const close = () => {
    setEditing(undefined);
    setError(undefined);
  };
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const f = folder();
    if (!f || busy()) return;
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const icon = String(form.get("icon") ?? "").trim();
    const chosenCategory = form.get("category");
    setBusy(true);
    setError(undefined);
    try {
      await unwrap(
        api.PATCH("/api/v1/folders/{id}", {
          params: { path: { id: f.id } },
          body: {
            name: String(form.get("name")),
            parent_id: folderValue(form, "parent"),
            icon: icon || null,
            color: String(form.get("color") ?? "") || null,
            ...(chosenCategory !== null && { category: Number(chosenCategory) }),
            refresh_interval_secs: numberOrNull(form, "interval"),
            full_text: triValue(form, "full_text"),
            entry_order: String(form.get("entry_order") ?? "") || null,
          },
        }),
      );
      await Promise.all([qc.invalidateQueries({ queryKey: keys.library }), refreshLists(qc)]);
      close();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  const remove = async (f: Folder, withFeeds: boolean) => {
    const data = library.data;
    if (!data) return;
    if (
      withFeeds &&
      !(await confirmAction(t("folder.delete_with_feeds_confirm", { name: f.name }), t("folder.delete")))
    )
      return;
    close();
    // Only when the deleted folder was open: back to the tab it was in.
    if ((await deleteFolderWithUndo(qc, data, f, withFeeds)) && location.pathname.endsWith(`/folder/${f.id}`))
      navigate(location.pathname.startsWith("/hidden") ? "/hidden" : tabPath(currentTab()));
  };
  return (
    <Dialog open={folder() !== undefined} onClose={close} title={t("folder.edit_title")}>
      <Show when={folder()}>
        {(f) => (
          <form class="stack" onSubmit={save}>
            <div class="form-pair">
              <label>
                {t("folder.name")}
                <input name="name" value={f().name} required maxLength={200} />
              </label>
              <label class="icon-field">
                {t("folder.icon")}
                <input
                  name="icon"
                  value={f().icon ?? ""}
                  maxLength={16}
                  placeholder={t("folder.icon_hint")}
                />
              </label>
            </div>
            <Show
              when={f().parent_id == null}
              fallback={
                <p class="muted small">
                  {t("folder.category_of_parent", {
                    category: t(CATEGORY_KEYS[f().category] ?? "category.articles"),
                  })}
                </p>
              }
            >
              <label>
                {t("category.label")}
                <CategorySelect
                  name="category"
                  value={category()}
                  onChange={(c) => {
                    setCategory(c);
                    const p = library.data?.folders.find((x) => x.id === parent());
                    if (p && p.category !== c) setParent(null);
                  }}
                />
                <small class="muted">{t("folder.category_hint")}</small>
              </label>
            </Show>
            <label>
              {t("folder.parent")}
              <FolderSelect
                name="parent"
                value={parent()}
                exclude={f().id}
                category={category()}
                library={parents()}
                onChange={setParent}
              />
            </label>
            <ColorSwatches value={f().color} />
            <p class="label muted">{t("folder.inherit_note")}</p>
            <IntervalSelect
              name="interval"
              value={f().refresh_interval_secs}
              inherits={inherited(lib(), parent(), "refresh_interval_secs")}
            />
            <DisplaySelect
              name="entry_order"
              label={t("folder.entry_order")}
              value={f().entry_order}
              inherits={inherited(lib(), parent(), "entry_order")}
              account={sortOrder()}
              choices={ORDER_CHOICES}
            />
            <TriState
              name="full_text"
              label={t("setting.full_text")}
              hint={t("setting.full_text_hint")}
              value={f().full_text}
              inherits={inherited(lib(), parent(), "full_text")}
            />
            <FormStatus error={error()} />
            <div class="row">
              <button class="button primary" type="submit" disabled={busy()}>
                {t("action.save")}
              </button>
              <button class="button danger" type="button" onClick={() => void remove(f(), false)}>
                {t("folder.delete")}
              </button>
              <button class="button danger" type="button" onClick={() => void remove(f(), true)}>
                {t("folder.delete_with_feeds")}
              </button>
            </div>
          </form>
        )}
      </Show>
    </Dialog>
  );
}

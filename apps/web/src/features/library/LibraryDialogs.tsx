import { useLocation, useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { api, type Folder, type Library, type Schemas, type Subscription, unwrap } from "../../api/client";
import { keys, markRead, useLibrary } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { toast } from "../../components/Toasts";
import { dateTime, relativeTime, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";
import { VIEW_KEYS } from "../layout/state";
import {
  addFeedInput,
  addFeedOpen,
  editing,
  newFolderOpen,
  newFolderParent,
  setAddFeedInput,
  setAddFeedOpen,
  setEditing,
  setNewFolderOpen,
  setNewFolderParent,
} from "../layout/ui";
import {
  deleteFolderWithUndo,
  INTERVALS,
  intervalLabel,
  refreshSubscription,
  unsubscribeWithUndo,
} from "./actions";
import { expandFolder } from "./sidebarState";
import { folderChoices, inherited } from "./tree";

/** A folder picker; `exclude` leaves out a folder and everything inside it. */
export function FolderSelect(props: {
  name: string;
  value?: number | null | undefined;
  exclude?: number;
  onChange?: (id: number | null) => void;
}) {
  const library = useLibrary();
  const options = createMemo(() => folderChoices(library.data, props.exclude));
  return (
    <select
      name={props.name}
      onChange={(e) => props.onChange?.(e.currentTarget.value ? Number(e.currentTarget.value) : null)}
    >
      <option value="" selected={props.value == null}>
        {t("folder.none")}
      </option>
      <For each={options()}>
        {(o) => (
          <option value={o.id} selected={o.id === props.value}>
            {o.label}
          </option>
        )}
      </For>
    </select>
  );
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

export function AddFeedDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const library = useLibrary();
  const [candidates, setCandidates] = createSignal<Schemas["FeedCandidate"][]>();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  // The view follows the chosen folder's default until picked by hand.
  const [view, setView] = createSignal(0);
  const [viewTouched, setViewTouched] = createSignal(false);
  const close = () => {
    setAddFeedOpen(false);
    setAddFeedInput("");
    setCandidates(undefined);
    setError(undefined);
    setView(0);
    setViewTouched(false);
  };
  const folderChanged = (id: number | null) => {
    if (!viewTouched() && library.data) setView(inherited(library.data, id, "default_view") ?? 0);
  };
  const find = async (e: SubmitEvent) => {
    e.preventDefault();
    const input = String(new FormData(e.currentTarget as HTMLFormElement).get("input") ?? "").trim();
    if (!input) return;
    setBusy(true);
    setError(undefined);
    try {
      const found = await unwrap(api.POST("/api/v1/discover", { body: { input } }));
      if (found.length === 0) setError(t("feed.none_found"));
      setCandidates(found);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  const subscribe = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    setBusy(true);
    setError(undefined);
    try {
      const sub = await unwrap(
        api.POST("/api/v1/subscriptions", {
          body: {
            url: String(form.get("url")),
            folder_id: folderValue(form, "folder"),
            view_type: Number(form.get("view") ?? 0),
          },
        }),
      );
      await qc.invalidateQueries({ queryKey: keys.library });
      close();
      navigate(`/feed/${sub.feed_id}`);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={addFeedOpen()} onClose={close} title={t("feed.add")}>
      <form class="stack" onSubmit={find}>
        <div class="field">
          <label>
            {t("feed.address")}
            <input
              name="input"
              type="text"
              inputmode="url"
              placeholder="https://example.com"
              value={addFeedInput()}
              required
              autofocus
              aria-describedby="feed-address-hint"
            />
          </label>
          <small class="muted" id="feed-address-hint">
            {t("feed.address_hint")}
          </small>
        </div>
        <button class="button" type="submit" disabled={busy()}>
          {t("feed.find")}
        </button>
      </form>
      <Show when={candidates()?.length}>
        <form class="stack candidates" onSubmit={subscribe}>
          <fieldset>
            <legend>{t("feed.choose")}</legend>
            <For each={candidates()}>
              {(c, i) => (
                <label class="choice">
                  <input type="radio" name="url" value={c.url} checked={i() === 0} />
                  <span>
                    <strong>{c.title || c.url}</strong>
                    <small class="muted">{c.url}</small>
                  </span>
                </label>
              )}
            </For>
          </fieldset>
          <label>
            {t("folder.label")}
            <FolderSelect name="folder" onChange={folderChanged} />
          </label>
          <label>
            {t("view.label")}
            <select
              name="view"
              onChange={(e) => {
                setViewTouched(true);
                setView(Number(e.currentTarget.value));
              }}
            >
              <For each={VIEW_KEYS}>
                {(key, i) => (
                  <option value={i()} selected={i() === view()}>
                    {t(key)}
                  </option>
                )}
              </For>
            </select>
          </label>
          <button class="button primary" type="submit" disabled={busy()}>
            {t("feed.subscribe")}
          </button>
        </form>
      </Show>
      <FormStatus error={error()} />
    </Dialog>
  );
}

export function NewFolderDialog() {
  const qc = useQueryClient();
  const [error, setError] = createSignal<string>();
  const close = () => {
    setNewFolderOpen(false);
    setNewFolderParent(undefined);
    setError(undefined);
  };
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const parent = folderValue(form, "parent");
    try {
      await unwrap(
        api.POST("/api/v1/folders", {
          body: { name: String(form.get("name")), parent_id: parent },
        }),
      );
      await qc.invalidateQueries({ queryKey: keys.library });
      // Show the new folder where it went.
      if (parent != null) expandFolder(parent);
      close();
    } catch (err) {
      setError(errorText(err));
    }
  };
  return (
    <Dialog open={newFolderOpen()} onClose={close} title={t("folder.new")}>
      <form class="stack" onSubmit={submit}>
        <label>
          {t("folder.name")}
          <input name="name" required maxLength={200} autofocus />
        </label>
        <label>
          {t("folder.parent")}
          <FolderSelect name="parent" value={newFolderParent()} />
        </label>
        <FormStatus error={error()} />
        <button class="button primary" type="submit">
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
  const library = useLibrary();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const sub = createMemo(() => {
    const e = editing();
    return e?.kind === "subscription" ? library.data?.subscriptions.find((s) => s.id === e.id) : undefined;
  });
  // The folder chosen in the form decides what "inherit" means.
  const [folder, setFolder] = createSignal<number | null>(null);
  createEffect(on(sub, (s) => setFolder(s?.folder_id ?? null)));
  const lib = (): Library => library.data ?? { folders: [], subscriptions: [], lists: [] };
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
    setBusy(true);
    setError(undefined);
    try {
      await unwrap(
        api.PATCH("/api/v1/subscriptions/{id}", {
          params: { path: { id: s.id } },
          body: {
            title: title || null,
            folder_id: folderValue(form, "folder"),
            view_type: Number(form.get("view")),
            refresh_interval_secs: numberOrNull(form, "interval"),
            paused: form.get("paused") === "on",
            full_text: triValue(form, "full_text"),
            hide_from_all: triValue(form, "hide_from_all"),
          },
        }),
      );
      await Promise.all([
        qc.invalidateQueries({ queryKey: keys.library }),
        qc.invalidateQueries({ queryKey: keys.allEntries }),
      ]);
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
              {t("folder.label")}
              <FolderSelect name="folder" value={s().folder_id} onChange={setFolder} />
            </label>
            <label>
              {t("view.label")}
              <select name="view">
                <For each={VIEW_KEYS}>
                  {(key, i) => (
                    <option value={i()} selected={i() === s().view_type}>
                      {t(key)}
                    </option>
                  )}
                </For>
              </select>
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
            <TriState
              name="hide_from_all"
              label={t("setting.hide_from_all")}
              hint={t("setting.hide_from_all_feed_hint")}
              value={s().hide_from_all}
              inherits={inherited(lib(), folder(), "hide_from_all")}
            />
            <label class="check">
              <input type="checkbox" name="paused" checked={s().paused} />
              {t("feed.pause_refreshing")}
            </label>
            <FormStatus error={error()} />
            <div class="row">
              <button class="button primary" type="submit" disabled={busy()}>
                {t("action.save")}
              </button>
              <button class="button" type="button" onClick={() => void refreshSubscription(s().id)}>
                {t("feed.refresh")}
              </button>
              <button
                class="button"
                type="button"
                onClick={() =>
                  void markRead(qc, { scope: "feed", id: s().feed_id }, new Date().toISOString())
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
                    location.pathname === `/feed/${current.feed_id}`
                  )
                    navigate("/");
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
export const FOLDER_COLORS = ["red", "orange", "yellow", "green", "teal", "blue", "purple", "grey"] as const;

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

export function EditFolderDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const library = useLibrary();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const folder = createMemo(() => {
    const e = editing();
    return e?.kind === "folder" ? library.data?.folders.find((f) => f.id === e.id) : undefined;
  });
  const [parent, setParent] = createSignal<number | null>(null);
  createEffect(on(folder, (f) => setParent(f?.parent_id ?? null)));
  const lib = (): Library => library.data ?? { folders: [], subscriptions: [], lists: [] };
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
    const view = String(form.get("default_view") ?? "");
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
            default_view: view ? Number(view) : null,
            refresh_interval_secs: numberOrNull(form, "interval"),
            full_text: triValue(form, "full_text"),
            hide_from_all: triValue(form, "hide_from_all"),
          },
        }),
      );
      await Promise.all([
        qc.invalidateQueries({ queryKey: keys.library }),
        qc.invalidateQueries({ queryKey: keys.allEntries }),
      ]);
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
    if ((await deleteFolderWithUndo(qc, data, f, withFeeds)) && location.pathname === `/folder/${f.id}`)
      navigate("/");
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
            <label>
              {t("folder.parent")}
              <FolderSelect name="parent" value={f().parent_id} exclude={f().id} onChange={setParent} />
            </label>
            <ColorSwatches value={f().color} />
            <p class="label muted">{t("folder.inherit_note")}</p>
            <label>
              {t("folder.default_view")}
              <select name="default_view">
                <option value="" selected={f().default_view == null}>
                  {inherited(lib(), parent(), "default_view") === undefined
                    ? t("folder.default_view_guess")
                    : t("folder.default_view_inherit", {
                        view: t(
                          VIEW_KEYS[inherited(lib(), parent(), "default_view") ?? 0] ?? "view.articles",
                        ),
                      })}
                </option>
                <For each={VIEW_KEYS}>
                  {(key, i) => (
                    <option value={i()} selected={i() === f().default_view}>
                      {t(key)}
                    </option>
                  )}
                </For>
              </select>
            </label>
            <IntervalSelect
              name="interval"
              value={f().refresh_interval_secs}
              inherits={inherited(lib(), parent(), "refresh_interval_secs")}
            />
            <TriState
              name="full_text"
              label={t("setting.full_text")}
              hint={t("setting.full_text_hint")}
              value={f().full_text}
              inherits={inherited(lib(), parent(), "full_text")}
            />
            <TriState
              name="hide_from_all"
              label={t("setting.hide_from_all")}
              hint={t("setting.hide_from_all_folder_hint")}
              value={f().hide_from_all}
              inherits={inherited(lib(), parent(), "hide_from_all")}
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

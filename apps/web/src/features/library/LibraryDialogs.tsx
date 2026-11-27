import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createMemo, createSignal, For, Show } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys, markRead, refreshReading, useLibrary } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";
import { VIEW_KEYS } from "../layout/state";
import {
  addFeedInput,
  addFeedOpen,
  editing,
  newFolderOpen,
  setAddFeedInput,
  setAddFeedOpen,
  setEditing,
  setNewFolderOpen,
} from "../layout/ui";
import { folderChoices } from "./tree";

export function FolderSelect(props: { name: string; value?: number | null | undefined; exclude?: number }) {
  const library = useLibrary();
  const options = createMemo(() => folderChoices(library.data));
  return (
    <select name={props.name}>
      <option value="" selected={props.value == null}>
        {t("folder.none")}
      </option>
      <For each={options().filter((o) => o.id !== props.exclude)}>
        {(o) => (
          <option value={o.id} selected={o.id === props.value}>
            {o.label}
          </option>
        )}
      </For>
    </select>
  );
}

function folderValue(form: FormData, name: string): number | null {
  const raw = String(form.get(name) ?? "");
  return raw ? Number(raw) : null;
}

export function AddFeedDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [candidates, setCandidates] = createSignal<Schemas["FeedCandidate"][]>();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const close = () => {
    setAddFeedOpen(false);
    setAddFeedInput("");
    setCandidates(undefined);
    setError(undefined);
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
            <FolderSelect name="folder" />
          </label>
          <label>
            {t("view.label")}
            <select name="view">
              <For each={VIEW_KEYS}>{(key, i) => <option value={i()}>{t(key)}</option>}</For>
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
    setError(undefined);
  };
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    try {
      await unwrap(
        api.POST("/api/v1/folders", {
          body: { name: String(form.get("name")), parent_id: folderValue(form, "parent") },
        }),
      );
      await qc.invalidateQueries({ queryKey: keys.library });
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
          <FolderSelect name="parent" />
        </label>
        <FormStatus error={error()} />
        <button class="button primary" type="submit">
          {t("action.create")}
        </button>
      </form>
    </Dialog>
  );
}

export function EditSubscriptionDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const library = useLibrary();
  const [error, setError] = createSignal<string>();
  const sub = createMemo(() => {
    const e = editing();
    return e?.kind === "subscription" ? library.data?.subscriptions.find((s) => s.id === e.id) : undefined;
  });
  const close = () => {
    setEditing(undefined);
    setError(undefined);
  };
  const act = async (work: () => Promise<unknown>) => {
    setError(undefined);
    try {
      await work();
      await qc.invalidateQueries({ queryKey: keys.library });
      return true;
    } catch (err) {
      setError(errorText(err));
      return false;
    }
  };
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const s = sub();
    if (!s) return;
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const title = String(form.get("title") ?? "").trim();
    const ok = await act(() =>
      unwrap(
        api.PATCH("/api/v1/subscriptions/{id}", {
          params: { path: { id: s.id } },
          body: {
            title: title || null,
            folder_id: folderValue(form, "folder"),
            view_type: Number(form.get("view")),
          },
        }),
      ),
    );
    if (ok) close();
  };
  return (
    <Dialog open={sub() !== undefined} onClose={close} title={t("feed.edit_title")}>
      <Show when={sub()}>
        {(s) => (
          <>
            <form class="stack" onSubmit={save}>
              <label>
                {t("feed.title")}
                <input name="title" value={s().custom_title ?? ""} placeholder={s().title} maxLength={300} />
              </label>
              <label>
                {t("folder.label")}
                <FolderSelect name="folder" value={s().folder_id} />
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
              <p class="muted small">
                <Show when={safeUrl(s().url)} fallback={s().url}>
                  {(url) => (
                    <a href={url()} target="_blank" rel="noopener noreferrer">
                      {s().url}
                    </a>
                  )}
                </Show>
              </p>
              <Show when={s().last_error}>
                <p class="form-error">{t("feed.error", { error: s().last_error ?? "" })}</p>
              </Show>
              <FormStatus error={error()} />
              <div class="row">
                <button class="button primary" type="submit">
                  {t("action.save")}
                </button>
                <button
                  class="button"
                  type="button"
                  onClick={() =>
                    void act(() =>
                      unwrap(
                        api.POST("/api/v1/subscriptions/{id}/refresh", { params: { path: { id: s().id } } }),
                      ),
                    )
                  }
                >
                  {t("feed.refresh")}
                </button>
                <button
                  class="button"
                  type="button"
                  onClick={() =>
                    void markRead(qc, { scope: "feed", id: s().feed_id }, new Date().toISOString()).catch(
                      (err) => setError(errorText(err)),
                    )
                  }
                >
                  {t("action.mark_all_read")}
                </button>
                <button
                  class="button danger"
                  type="button"
                  onClick={async () => {
                    if (
                      !(await confirmAction(
                        t("feed.unsubscribe_confirm", { name: s().title }),
                        t("feed.unsubscribe"),
                      ))
                    )
                      return;
                    const ok = await act(() =>
                      unwrap(api.DELETE("/api/v1/subscriptions/{id}", { params: { path: { id: s().id } } })),
                    );
                    if (ok) {
                      close();
                      await refreshReading(qc);
                      navigate("/");
                    }
                  }}
                >
                  {t("feed.unsubscribe")}
                </button>
              </div>
            </form>
          </>
        )}
      </Show>
    </Dialog>
  );
}

export function EditFolderDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const library = useLibrary();
  const [error, setError] = createSignal<string>();
  const folder = createMemo(() => {
    const e = editing();
    return e?.kind === "folder" ? library.data?.folders.find((f) => f.id === e.id) : undefined;
  });
  const close = () => {
    setEditing(undefined);
    setError(undefined);
  };
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const f = folder();
    if (!f) return;
    const form = new FormData(e.currentTarget as HTMLFormElement);
    try {
      await unwrap(
        api.PATCH("/api/v1/folders/{id}", {
          params: { path: { id: f.id } },
          body: { name: String(form.get("name")), parent_id: folderValue(form, "parent") },
        }),
      );
      await qc.invalidateQueries({ queryKey: keys.library });
      close();
    } catch (err) {
      setError(errorText(err));
    }
  };
  return (
    <Dialog open={folder() !== undefined} onClose={close} title={t("folder.edit_title")}>
      <Show when={folder()}>
        {(f) => (
          <form class="stack" onSubmit={save}>
            <label>
              {t("folder.name")}
              <input name="name" value={f().name} required maxLength={200} />
            </label>
            <label>
              {t("folder.parent")}
              <FolderSelect name="parent" value={f().parent_id} exclude={f().id} />
            </label>
            <FormStatus error={error()} />
            <div class="row">
              <button class="button primary" type="submit">
                {t("action.save")}
              </button>
              <button
                class="button danger"
                type="button"
                onClick={async () => {
                  if (
                    !(await confirmAction(t("folder.delete_confirm", { name: f().name }), t("folder.delete")))
                  )
                    return;
                  try {
                    await unwrap(api.DELETE("/api/v1/folders/{id}", { params: { path: { id: f().id } } }));
                    await qc.invalidateQueries({ queryKey: keys.library });
                    close();
                    navigate("/");
                  } catch (err) {
                    setError(errorText(err));
                  }
                }}
              >
                {t("folder.delete")}
              </button>
            </div>
          </form>
        )}
      </Show>
    </Dialog>
  );
}

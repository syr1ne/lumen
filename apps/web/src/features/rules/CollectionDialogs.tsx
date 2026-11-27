// Creating and editing smart folders (saved searches) and lists (sets of
// feeds that can be shared publicly).

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { ApiError, api, type Condition, type List, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { useLibrary, useSmartFolders, VIEW_KEYS } from "../layout/state";
import { listDialog, setListDialog, setSmartDialog, smartDialog } from "../layout/ui";
import { FolderSelect } from "../library/LibraryDialogs";
import { ConditionEditor, cleanConditions, groupsOf } from "./ConditionEditor";

function ErrorLine(props: { error: string | undefined }) {
  return (
    <Show when={props.error}>
      <p class="form-error" role="alert">
        {props.error}
      </p>
    </Show>
  );
}

export function SmartFolderDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const folders = useSmartFolders();
  const [groups, setGroups] = createSignal<Condition[][]>(groupsOf(undefined));
  const [error, setError] = createSignal<string>();
  const current = createMemo(() => {
    const d = smartDialog();
    return typeof d === "number" ? folders.data?.find((f) => f.id === d) : undefined;
  });
  createEffect(
    on(smartDialog, () => {
      setGroups(groupsOf(current()?.query.conditions));
      setError(undefined);
    }),
  );
  const close = () => setSmartDialog(undefined);
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const num = (k: string) => {
      const v = String(form.get(k) ?? "");
      return v === "" ? null : Number(v);
    };
    const existing = current();
    const body = {
      name: String(form.get("name")),
      parent_folder_id: num("parent"),
      query: {
        unread_only: form.get("unread") === "on",
        view: num("view"),
        folder_id: num("folder"),
        max_age_days: num("age"),
        conditions: cleanConditions(groups()),
      },
      ...(existing ? { updated_at: existing.updated_at } : {}),
    };
    try {
      const c = current();
      const saved = c
        ? await unwrap(api.PUT("/api/v1/smart-folders/{id}", { params: { path: { id: c.id } }, body }))
        : await unwrap(api.POST("/api/v1/smart-folders", { body }));
      await qc.invalidateQueries({ queryKey: keys.smartFolders });
      await qc.invalidateQueries({ queryKey: keys.allEntries });
      close();
      navigate(`/smart/${saved.id}`);
    } catch (err) {
      setError(err instanceof ApiError && err.status === 409 ? t("rules.stale") : errorText(err));
    }
  };
  return (
    <Dialog
      open={smartDialog() !== undefined}
      onClose={close}
      title={current() ? t("smart.edit") : t("smart.new")}
      class="wide-dialog"
    >
      <form class="stack" onSubmit={save}>
        <label>
          {t("smart.name")}
          <input name="name" required maxLength={100} value={current()?.name ?? ""} />
        </label>
        <label>
          {t("smart.place_in")}
          <FolderSelect name="parent" value={current()?.parent_folder_id} />
        </label>
        <fieldset class="stack">
          <legend>{t("smart.narrow")}</legend>
          <label class="check">
            <input type="checkbox" name="unread" checked={current()?.query.unread_only ?? false} />
            {t("smart.unread_only")}
          </label>
          <label>
            {t("view.label")}
            <select name="view">
              <option value="">{t("smart.any_view")}</option>
              <For each={VIEW_KEYS}>
                {(key, i) => (
                  <option value={i()} selected={current()?.query.view === i()}>
                    {t(key)}
                  </option>
                )}
              </For>
            </select>
          </label>
          <label>
            {t("smart.in_folder")}
            <FolderSelect name="folder" value={current()?.query.folder_id} />
          </label>
          <label>
            {t("smart.max_age")}
            <input name="age" type="number" min="1" max="3650" value={current()?.query.max_age_days ?? ""} />
          </label>
        </fieldset>
        <ConditionEditor groups={groups()} onChange={setGroups} />
        <ErrorLine error={error()} />
        <div class="row">
          <button class="button primary" type="submit">
            {t("action.save")}
          </button>
          <Show when={current()}>
            {(c) => (
              <button
                type="button"
                class="button danger"
                onClick={async () => {
                  if (!confirm(t("smart.delete_confirm", { name: c().name }))) return;
                  try {
                    await unwrap(
                      api.DELETE("/api/v1/smart-folders/{id}", { params: { path: { id: c().id } } }),
                    );
                    await qc.invalidateQueries({ queryKey: keys.smartFolders });
                    close();
                    navigate("/");
                  } catch (err) {
                    setError(errorText(err));
                  }
                }}
              >
                {t("action.delete")}
              </button>
            )}
          </Show>
        </div>
      </form>
    </Dialog>
  );
}

export function shareUrl(list: List): string {
  return `${location.origin}/l/${list.share_slug}`;
}

export function ListDialog() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const library = useLibrary();
  const [error, setError] = createSignal<string>();
  const [copied, setCopied] = createSignal(false);
  const current = createMemo(() => {
    const d = listDialog();
    return typeof d === "number" ? library.data?.lists.find((l) => l.id === d) : undefined;
  });
  createEffect(
    on(listDialog, () => {
      setError(undefined);
      setCopied(false);
    }),
  );
  const close = () => setListDialog(undefined);
  const refresh = () => qc.invalidateQueries({ queryKey: keys.library });
  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const feeds = form.getAll("feed").map(Number);
    const base = {
      title: String(form.get("title")),
      description: String(form.get("description") ?? ""),
      view_type: Number(form.get("view") ?? 0),
      is_public: form.get("public") === "on",
    };
    try {
      const existing = current();
      let list: List;
      if (existing) {
        list = await unwrap(
          api.PATCH("/api/v1/lists/{id}", { params: { path: { id: existing.id } }, body: base }),
        );
        for (const id of list.feed_ids.filter((f) => !feeds.includes(f))) {
          await unwrap(
            api.DELETE("/api/v1/lists/{id}/feeds/{feed_id}", {
              params: { path: { id: list.id, feed_id: id } },
            }),
          );
        }
      } else {
        list = await unwrap(api.POST("/api/v1/lists", { body: base }));
      }
      const added = feeds.filter((f) => !list.feed_ids.includes(f));
      if (added.length > 0) {
        await unwrap(
          api.POST("/api/v1/lists/{id}/feeds", {
            params: { path: { id: list.id } },
            body: { feed_ids: added },
          }),
        );
      }
      await refresh();
      close();
      navigate(`/list/${list.id}`);
    } catch (err) {
      setError(errorText(err));
    }
  };
  return (
    <Dialog
      open={listDialog() !== undefined}
      onClose={close}
      title={current() ? t("list.edit") : t("list.new")}
      class="wide-dialog"
    >
      <form class="stack" onSubmit={save}>
        <label>
          {t("list.title")}
          <input name="title" required maxLength={200} value={current()?.title ?? ""} />
        </label>
        <label>
          {t("list.description")}
          <textarea name="description" rows="2" maxLength={2000} value={current()?.description ?? ""} />
        </label>
        <label>
          {t("view.label")}
          <select name="view">
            <For each={VIEW_KEYS}>
              {(key, i) => (
                <option value={i()} selected={(current()?.view_type ?? 0) === i()}>
                  {t(key)}
                </option>
              )}
            </For>
          </select>
        </label>
        <fieldset class="feed-picker">
          <legend>{t("list.feeds")}</legend>
          <For each={library.data?.subscriptions ?? []}>
            {(s) => (
              <label class="check">
                <input
                  type="checkbox"
                  name="feed"
                  value={s.feed_id}
                  checked={current()?.feed_ids.includes(s.feed_id) ?? false}
                />
                {s.title}
              </label>
            )}
          </For>
        </fieldset>
        <label class="check">
          <input type="checkbox" name="public" checked={current()?.is_public ?? false} />
          {t("list.public")}
        </label>
        <Show when={current()?.is_public && current()}>
          {(l) => (
            <div class="stack share-box">
              <p class="muted small">{t("list.share_hint")}</p>
              <code class="share-url">{shareUrl(l())}</code>
              <div class="row">
                <button
                  type="button"
                  class="button small"
                  onClick={() =>
                    void navigator.clipboard?.writeText(shareUrl(l())).then(() => setCopied(true))
                  }
                >
                  {copied() ? t("list.copied") : t("list.copy_link")}
                </button>
                <button
                  type="button"
                  class="button small"
                  onClick={async () => {
                    if (!confirm(t("list.new_link_confirm"))) return;
                    await unwrap(
                      api.POST("/api/v1/lists/{id}/slug", { params: { path: { id: l().id } } }),
                    ).catch((err) => setError(errorText(err)));
                    await refresh();
                  }}
                >
                  {t("list.new_link")}
                </button>
              </div>
            </div>
          )}
        </Show>
        <ErrorLine error={error()} />
        <div class="row">
          <button class="button primary" type="submit">
            {t("action.save")}
          </button>
          <Show when={current()}>
            {(l) => (
              <button
                type="button"
                class="button danger"
                onClick={async () => {
                  if (!confirm(t("list.delete_confirm", { name: l().title }))) return;
                  try {
                    await unwrap(api.DELETE("/api/v1/lists/{id}", { params: { path: { id: l().id } } }));
                    await refresh();
                    close();
                    navigate("/");
                  } catch (err) {
                    setError(errorText(err));
                  }
                }}
              >
                {t("action.delete")}
              </button>
            )}
          </Show>
        </div>
      </form>
    </Dialog>
  );
}

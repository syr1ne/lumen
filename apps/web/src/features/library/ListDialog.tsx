// Creating, editing and sharing a list (a hand-picked set of feeds with
// its own public page).

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { api, type List, unwrap } from "../../api/client";
import { keys, useLibrary } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { VIEW_KEYS } from "../layout/state";
import { listDialog, setListDialog } from "../layout/ui";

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
  // A list's feeds decide its timeline: refresh both.
  const refresh = () =>
    Promise.all([
      qc.invalidateQueries({ queryKey: keys.library }),
      qc.invalidateQueries({ queryKey: keys.allEntries }),
    ]);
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
                    if (!(await confirmAction(t("list.new_link_confirm"), t("list.new_link")))) return;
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
        <FormStatus error={error()} />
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
                  if (
                    !(await confirmAction(t("list.delete_confirm", { name: l().title }), t("action.delete")))
                  )
                    return;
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

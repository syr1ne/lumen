// "Move to…": pick a folder (or the top level) for one or more feeds and
// folders. A folder holds one category, so only folders of the items'
// category are offered (items of several categories can only go to the top
// level). A folder can't go into itself or anything inside it, so those are
// left out. Typing filters the folders; "Create and move" makes a new one.

import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { api, unwrap } from "../../api/client";
import { keys, useFullLibrary, useLibrary } from "../../api/queries";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { composing } from "../../lib/shortcuts";
import { moveTarget, setMoveTarget } from "../layout/ui";
import { bulk } from "./actions";
import { clearSelection, expandFolder } from "./sidebarState";
import { folderChoices, folderSubtree, isHiddenFolder, isHiddenSub } from "./tree";

export function MoveDialog() {
  const qc = useQueryClient();
  const visible = useLibrary();
  const full = useFullLibrary();
  /** Hidden items (moved from the Hidden tab) may go into hidden folders too. */
  const library = () => {
    const target = moveTarget();
    const data = full.data;
    const hidden =
      !!target &&
      !!data &&
      (target.folders.some((id) => isHiddenFolder(data, id)) ||
        data.subscriptions.some((s) => target.subscriptions.includes(s.id) && isHiddenSub(data, s)));
    return hidden ? data : visible.data;
  };
  /** The one category of everything moved, if there is one. */
  const category = createMemo(() => {
    const target = moveTarget();
    const data = full.data;
    if (!target || !data) return undefined;
    const cats = new Set([
      ...data.subscriptions.filter((s) => target.subscriptions.includes(s.id)).map((s) => s.view_type),
      ...data.folders.filter((f) => target.folders.includes(f.id)).map((f) => f.category),
    ]);
    const [only] = cats;
    return cats.size === 1 ? only : undefined;
  });
  const [filter, setFilter] = createSignal("");
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  // Each opening starts clean (a request may have failed after the last closed).
  createEffect(on(moveTarget, (target) => target && setError(undefined)));
  const close = () => {
    setMoveTarget(undefined);
    setFilter("");
    setError(undefined);
  };
  const choices = createMemo(() => {
    const target = moveTarget();
    const data = library();
    const only = category();
    if (!target || !data || only === undefined) return [];
    const skip = new Set<number>();
    for (const f of target.folders) for (const id of folderSubtree(data, f)) skip.add(id);
    const q = filter().trim().toLocaleLowerCase();
    return folderChoices(data, undefined, only).filter(
      (o) => !skip.has(o.id) && (!q || o.name.toLocaleLowerCase().includes(q)),
    );
  });
  const count = () => (moveTarget()?.subscriptions.length ?? 0) + (moveTarget()?.folders.length ?? 0);
  const moveTo = async (folderId: number | null, already = false) => {
    const target = moveTarget();
    if (!target || (busy() && !already)) return;
    const n = target.subscriptions.length + target.folders.length;
    setBusy(true);
    setError(undefined);
    try {
      if (target.subscriptions.length > 0) {
        await bulk(qc, target.subscriptions, { op: "move", folder_id: folderId });
      }
      for (const id of target.folders) {
        await unwrap(
          api.PATCH("/api/v1/folders/{id}", { params: { path: { id } }, body: { parent_id: folderId } }),
        );
      }
      await qc.invalidateQueries({ queryKey: keys.library });
      if (folderId != null) expandFolder(folderId);
      clearSelection();
      close();
      toast({ title: t("library.moved", { n }) });
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  const createAndMove = async () => {
    const name = filter().trim();
    const only = category();
    if (!name || busy() || only === undefined) return;
    // Busy from the start: a second Enter while the folder is being made
    // would make another.
    setBusy(true);
    try {
      const folder = await unwrap(
        api.POST("/api/v1/folders", { body: { name, parent_id: null, category: only } }),
      );
      await moveTo(folder.id, true);
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  };
  return (
    <Dialog open={moveTarget() !== undefined} onClose={close} title={t("library.move_title", { n: count() })}>
      <div class="stack move-dialog">
        <input
          type="search"
          value={filter()}
          placeholder={t("library.move_filter")}
          aria-label={t("library.move_filter")}
          onInput={(e) => setFilter(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !composing(e)) {
              e.preventDefault();
              // Only a typed filter picks: unfiltered, the first row on
              // screen is "No folder", not the first folder.
              if (!filter().trim()) return;
              const first = choices()[0];
              if (first) void moveTo(first.id);
              else void createAndMove();
            }
          }}
          autofocus
        />
        <ul class="move-list" aria-label={t("library.move_choices")}>
          <Show when={!filter().trim()}>
            <li>
              <button type="button" class="move-choice" disabled={busy()} onClick={() => void moveTo(null)}>
                <Icon name="all" size={16} />
                <span>{t("folder.none")}</span>
              </button>
            </li>
          </Show>
          <For each={choices()}>
            {(o) => (
              <li>
                <button
                  type="button"
                  class="move-choice"
                  style={{ "padding-inline-start": `${16 + o.depth * 18}px` }}
                  disabled={busy()}
                  onClick={() => void moveTo(o.id)}
                >
                  <Icon name="folder" size={16} />
                  <span>{o.name}</span>
                </button>
              </li>
            )}
          </For>
          <Show when={filter().trim() && category() !== undefined}>
            <li>
              <button
                type="button"
                class="move-choice create"
                disabled={busy()}
                onClick={() => void createAndMove()}
              >
                <Icon name="plus" size={16} />
                <span>{t("library.create_and_move", { name: filter().trim() })}</span>
              </button>
            </li>
          </Show>
        </ul>
        <Show when={moveTarget() && category() === undefined}>
          <p class="muted small">{t("library.move_mixed")}</p>
        </Show>
        <FormStatus error={error()} />
      </div>
    </Dialog>
  );
}

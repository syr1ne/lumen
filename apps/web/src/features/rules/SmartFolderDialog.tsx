// Creating and editing smart folders: saved searches across your feeds
// (search words, simple filters and rule conditions). Loaded when first
// opened.

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { ApiError, api, type Condition, unwrap } from "../../api/client";
import { keys, useSmartFolders } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { VIEW_KEYS } from "../layout/state";
import { setSmartDialog, smartDialog } from "../layout/ui";
import { FolderSelect } from "../library/LibraryDialogs";
import { ConditionEditor, cleanConditions, groupsOf } from "./ConditionEditor";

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
        search: String(form.get("search") ?? "").trim() || null,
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
        <label>
          {t("smart.search")}
          <input
            name="search"
            type="search"
            maxLength={200}
            placeholder={t("smart.search_placeholder")}
            value={current()?.query.search ?? ""}
          />
          <small class="muted">{t("smart.search_hint")}</small>
        </label>
        <fieldset class="stack">
          <legend>{t("smart.narrow")}</legend>
          <label class="check">
            {/* New smart folders show unread entries, as most are read that way. */}
            <input
              type="checkbox"
              name="unread"
              checked={current()?.query.unread_only ?? smartDialog() === "new"}
            />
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
        <ConditionEditor groups={groups()} onChange={setGroups} serverError={error()} />
        <FormStatus error={error()} />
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
                  if (
                    !(await confirmAction(t("smart.delete_confirm", { name: c().name }), t("action.delete")))
                  )
                    return;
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

export default SmartFolderDialog;

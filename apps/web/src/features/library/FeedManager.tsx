// The feed manager: every subscription in one table, with activity, filters,
// sorting and bulk changes (move, category, refresh interval, refresh, pause,
// unsubscribe). Loaded on first use (it's rarely open). Hidden feeds aren't
// listed: they are managed from the Hidden tab.

import { useNavigate } from "@solidjs/router";
import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createMemo, createRenderEffect, createSignal, For, type JSX, Show } from "solid-js";
import { api, unwrap } from "../../api/client";
import { useLibrary } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { refocus } from "../../components/focus";
import { toast, toastError } from "../../components/Toasts";
import { relativeTime, t } from "../../i18n";
import { CATEGORY_KEYS } from "../layout/categories";
import { feedManagerOpen, setDrawerOpen, setFeedManagerOpen } from "../layout/ui";
import { type BulkAction, bulk, INTERVALS, intervalLabel, statsKey, unsubscribeWithUndo } from "./actions";
import { filterRows, type ManagerSort, type ManagerStatus, managerRows, perWeekLabel } from "./manager";
import { Favicon } from "./Sidebar";
import { folderChoices } from "./tree";

const STATUSES: { id: ManagerStatus; key: Parameters<typeof t>[0] }[] = [
  { id: "all", key: "manager.status_all" },
  { id: "failing", key: "manager.status_failing" },
  { id: "paused", key: "manager.status_paused" },
  { id: "quiet", key: "manager.status_quiet" },
  { id: "rsshub", key: "feed.rsshub" },
];

const COLUMNS: { id: ManagerSort; key: Parameters<typeof t>[0] }[] = [
  { id: "name", key: "manager.col_feed" },
  { id: "folder", key: "manager.col_folder" },
  { id: "view", key: "manager.col_category" },
  { id: "added", key: "manager.col_added" },
  { id: "per_week", key: "manager.col_per_week" },
  { id: "latest", key: "manager.col_latest" },
  { id: "status", key: "manager.col_status" },
];

export default function FeedManager() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const library = useLibrary();
  const stats = createQuery(() => ({
    queryKey: statsKey,
    queryFn: () => unwrap(api.GET("/api/v1/subscriptions/stats")),
    enabled: feedManagerOpen(),
  }));
  const [query, setQuery] = createSignal("");
  const [status, setStatus] = createSignal<ManagerStatus>("all");
  const [sort, setSort] = createSignal<{ by: ManagerSort; asc: boolean }>({ by: "name", asc: true });
  const [selected, setSelected] = createSignal<ReadonlySet<number>>(new Set());
  const [busy, setBusy] = createSignal(false);
  const all = createMemo(() => (library.data ? managerRows(library.data, stats.data) : []));
  const shown = createMemo(() => filterRows(all(), query(), status(), sort().by, sort().asc));
  /** The one category of the selected feeds, if there is one: folders of it can take them. */
  const moveCategory = createMemo(() => {
    const cats = new Set(
      (library.data?.subscriptions ?? []).filter((s) => selected().has(s.id)).map((s) => s.view_type),
    );
    const [only] = cats;
    return cats.size === 1 ? only : undefined;
  });
  const close = () => {
    setFeedManagerOpen(false);
    setSelected(new Set<number>());
  };
  const toggle = (id: number, on: boolean) => {
    const next = new Set(selected());
    if (on) next.add(id);
    else next.delete(id);
    setSelected(next);
  };
  const allShown = () => shown().length > 0 && shown().every((r) => selected().has(r.sub.id));
  // Only ids still in the library (a feed may have gone meanwhile).
  const chosen = () => all().filter((r) => selected().has(r.sub.id));

  /** The Select all box: where focus goes when the bulk controls it was on are disabled. */
  let selectAll: HTMLInputElement | undefined;
  /** Runs one bulk change; the controls stay disabled until the server answers. */
  const run = async (action: BulkAction, done: string) => {
    const ids = chosen().map((r) => r.sub.id);
    if (ids.length === 0 || busy()) return;
    const from = document.activeElement;
    setBusy(true);
    try {
      const n = await bulk(qc, ids, action);
      toast({
        title:
          action.op === "refresh"
            ? n > 0
              ? t("refresh.queued", { n })
              : t("refresh.up_to_date")
            : t("manager.done", { action: done, n: ids.length }),
      });
    } catch (err) {
      toastError(err);
    } finally {
      setBusy(false);
      // Disabled while it ran: back on the control used, else Select all.
      refocus(from, selectAll);
    }
  };
  const unsubscribe = async () => {
    const subs = chosen().map((r) => r.sub);
    if (subs.length === 0 || busy()) return;
    if (!(await confirmAction(t("library.unsubscribe_n_confirm", { n: subs.length }), t("feed.unsubscribe"))))
      return;
    const from = document.activeElement;
    setBusy(true);
    try {
      if (await unsubscribeWithUndo(qc, subs)) setSelected(new Set<number>());
    } finally {
      setBusy(false);
      // Nothing chosen any more, so the bulk buttons are disabled: Select all.
      refocus(from, selectAll);
    }
  };
  /** A select that runs an action and goes back to its placeholder. */
  const ActionSelect = (p: {
    label: string;
    placeholder: string;
    children: JSX.Element;
    onPick: (v: string) => void;
  }) => (
    <select
      aria-label={p.label}
      disabled={busy() || selected().size === 0}
      onChange={(e) => {
        const v = e.currentTarget.value;
        e.currentTarget.value = "";
        if (v) p.onPick(v);
      }}
    >
      <option value="">{p.placeholder}</option>
      {p.children}
    </select>
  );
  const statusText = (r: ReturnType<typeof all>[number]) =>
    r.sub.paused
      ? t("manager.status_paused")
      : r.sub.error_count > 0
        ? t("manager.failing", { error: r.sub.last_error ?? "" })
        : r.sub.last_success_at
          ? t("manager.ok", { time: relativeTime(r.sub.last_success_at) })
          : t("manager.not_fetched");
  return (
    <Dialog open={feedManagerOpen()} onClose={close} title={t("manager.title")} class="manager-dialog">
      <div class="manager">
        <div class="manager-tools">
          <input
            type="search"
            value={query()}
            placeholder={t("manager.filter")}
            aria-label={t("manager.filter")}
            onInput={(e) => setQuery(e.currentTarget.value)}
          />
          <select
            aria-label={t("manager.show")}
            onChange={(e) => setStatus(e.currentTarget.value as ManagerStatus)}
          >
            <For each={STATUSES}>
              {(s) => (
                <option value={s.id} selected={status() === s.id}>
                  {t(s.key)}
                </option>
              )}
            </For>
          </select>
          <span class="muted small" aria-live="polite">
            {t("manager.shown", { shown: shown().length, total: all().length })}
          </span>
        </div>
        <div class="manager-bulk" data-active={selected().size > 0 ? "" : undefined}>
          <span class="label">
            {selected().size === 0 ? t("manager.select_hint") : t("library.selected", { n: selected().size })}
          </span>
          <ActionSelect
            label={t("library.move_to")}
            placeholder={t("library.move_to")}
            onPick={(v) =>
              void run({ op: "move", folder_id: v === "top" ? null : Number(v) }, t("manager.moved"))
            }
          >
            <option value="top">{t("folder.none")}</option>
            <Show when={moveCategory() !== undefined}>
              <For each={folderChoices(library.data, undefined, moveCategory())}>
                {(o) => <option value={o.id}>{o.label}</option>}
              </For>
            </Show>
          </ActionSelect>
          <ActionSelect
            label={t("category.label")}
            placeholder={t("manager.category_placeholder")}
            onPick={(v) => void run({ op: "set_view", view_type: Number(v) }, t("manager.category_changed"))}
          >
            <For each={CATEGORY_KEYS}>{(key, i) => <option value={i()}>{t(key)}</option>}</For>
          </ActionSelect>
          <ActionSelect
            label={t("interval.label")}
            placeholder={t("manager.interval_placeholder")}
            onPick={(v) =>
              void run(
                { op: "set_interval", refresh_interval_secs: v === "auto" ? null : Number(v) },
                t("manager.interval_set"),
              )
            }
          >
            <option value="auto">{t("interval.automatic")}</option>
            <For each={INTERVALS}>{(secs) => <option value={secs}>{intervalLabel(secs)}</option>}</For>
          </ActionSelect>
          <div class="cells manager-buttons">
            <button
              type="button"
              class="cell"
              disabled={busy() || selected().size === 0}
              onClick={() => void run({ op: "refresh" }, "")}
            >
              {t("feed.refresh")}
            </button>
            <button
              type="button"
              class="cell"
              disabled={busy() || selected().size === 0}
              onClick={() => void run({ op: "set_paused", paused: true }, t("feed.paused"))}
            >
              {t("feed.pause")}
            </button>
            <button
              type="button"
              class="cell"
              disabled={busy() || selected().size === 0}
              onClick={() => void run({ op: "set_paused", paused: false }, t("feed.resumed"))}
            >
              {t("feed.resume")}
            </button>
            <button
              type="button"
              class="cell danger"
              disabled={busy() || selected().size === 0}
              onClick={() => void unsubscribe()}
            >
              {t("feed.unsubscribe")}
            </button>
          </div>
        </div>
        <div class="manager-scroll">
          <table class="manager-table">
            <thead>
              <tr>
                <th scope="col" class="manager-check">
                  <input
                    type="checkbox"
                    aria-label={t("manager.select_all")}
                    checked={allShown()}
                    // Some of the list chosen: neither ticked nor empty.
                    ref={(el) => {
                      selectAll = el;
                      createRenderEffect(() => {
                        el.indeterminate = !allShown() && shown().some((r) => selected().has(r.sub.id));
                      });
                    }}
                    onChange={(e) => {
                      const on = e.currentTarget.checked;
                      const next = new Set(selected());
                      for (const r of shown()) {
                        if (on) next.add(r.sub.id);
                        else next.delete(r.sub.id);
                      }
                      setSelected(next);
                    }}
                  />
                </th>
                <For each={COLUMNS}>
                  {(col) => (
                    <th
                      scope="col"
                      aria-sort={sort().by === col.id ? (sort().asc ? "ascending" : "descending") : "none"}
                    >
                      <button
                        type="button"
                        class="sort-button"
                        onClick={() =>
                          setSort((s) =>
                            s.by === col.id ? { by: col.id, asc: !s.asc } : { by: col.id, asc: true },
                          )
                        }
                      >
                        {t(col.key)}
                        <span aria-hidden="true">
                          {sort().by === col.id ? (sort().asc ? " ↑" : " ↓") : ""}
                        </span>
                      </button>
                    </th>
                  )}
                </For>
              </tr>
            </thead>
            <tbody>
              <For each={shown()}>
                {(r) => (
                  <tr data-selected={selected().has(r.sub.id) ? "" : undefined}>
                    <td class="manager-check">
                      <input
                        type="checkbox"
                        aria-label={t("manager.select", { name: r.sub.title })}
                        checked={selected().has(r.sub.id)}
                        onChange={(e) => toggle(r.sub.id, e.currentTarget.checked)}
                      />
                    </td>
                    <td class="manager-name">
                      <div>
                        <Favicon src={r.sub.image} />
                        <span>
                          <button
                            type="button"
                            class="link-button"
                            onClick={() => {
                              close();
                              setDrawerOpen(false);
                              navigate(`/feed/${r.sub.feed_id}`);
                            }}
                          >
                            {r.sub.title}
                          </button>
                          <Show when={r.sub.url.startsWith("rsshub://")}>
                            {" "}
                            <span class="chip">{t("feed.rsshub")}</span>
                          </Show>
                          <small class="muted" title={r.sub.url}>
                            {r.sub.url}
                          </small>
                        </span>
                      </div>
                    </td>
                    <td data-label={t("manager.col_folder")}>{r.folder || "—"}</td>
                    <td data-label={t("manager.col_category")}>
                      {t(CATEGORY_KEYS[r.sub.view_type] ?? "category.articles")}
                    </td>
                    <td data-label={t("manager.col_added")}>{relativeTime(r.sub.created_at)}</td>
                    <td data-label={t("manager.col_per_week")} class="num">
                      {perWeekLabel(r.perWeek)}
                    </td>
                    <td data-label={t("manager.col_latest")}>{r.latest ? relativeTime(r.latest) : "—"}</td>
                    <td
                      data-label={t("manager.col_status")}
                      class="manager-status"
                      classList={{ failing: r.sub.error_count > 0 }}
                      title={statusText(r)}
                    >
                      {statusText(r)}
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    </Dialog>
  );
}

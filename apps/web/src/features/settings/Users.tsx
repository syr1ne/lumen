// Settings → Users (admins): every account with what it holds, and what an
// admin can do to one: make or remove admin, disable (signs it out) or
// enable, set a new password (made by the server, shown once) and delete it
// with its library. The server keeps the last admin from being removed.

import { createQuery, useQueryClient } from "@tanstack/solid-query";
import { createSignal, For, Show } from "solid-js";
import { api, type Schemas, unwrap } from "../../api/client";
import { keys } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { focusAfterRemoval } from "../../components/focus";
import { Icon } from "../../components/Icon";
import { type MenuEntry, openMenu } from "../../components/Menu";
import { toast, toastError } from "../../components/Toasts";
import { dateTime, relativeTime, t } from "../../i18n";
import { useUser } from "../auth/AuthGate";
import { OnceSecret } from "./forms";

type AdminUser = Schemas["AdminUser"];

const usersKey = (q: string) => ["admin", "users", q] as const;

export default function Users() {
  const me = useUser();
  const qc = useQueryClient();
  const [search, setSearch] = createSignal("");
  const [query, setQuery] = createSignal("");
  const [reset, setReset] = createSignal<{ who: string; password: string }>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const users = createQuery(() => ({
    queryKey: usersKey(query()),
    queryFn: () =>
      unwrap(api.GET("/api/v1/admin/users", { params: { query: query() ? { q: query() } : {} } })),
    placeholderData: (prev: Schemas["AdminUsers"] | undefined) => prev,
  }));
  const refresh = () => qc.invalidateQueries({ queryKey: ["admin", "users"] });
  const who = (u: AdminUser) => u.name || u.username;

  const patch = async (u: AdminUser, body: { is_admin?: boolean; disabled?: boolean }, done: string) => {
    try {
      await unwrap(api.PATCH("/api/v1/admin/users/{id}", { params: { path: { id: u.id } }, body }));
      toast({ title: done });
    } catch (e) {
      toastError(e);
    }
    await refresh();
    // Removing your own admin hides these pages.
    if (u.id === me().id) await qc.invalidateQueries({ queryKey: keys.session });
  };

  const actions = (u: AdminUser): MenuEntry[] => {
    const self = u.id === me().id;
    return [
      {
        label: u.is_admin ? t("users.remove_admin") : t("users.make_admin"),
        icon: "user",
        run: () =>
          void (async () => {
            if (
              u.is_admin &&
              self &&
              !(await confirmAction(t("users.remove_own_admin_confirm"), t("users.remove_admin")))
            )
              return;
            await patch(
              u,
              { is_admin: !u.is_admin },
              u.is_admin ? t("users.admin_removed", { who: who(u) }) : t("users.admin_made", { who: who(u) }),
            );
          })(),
      },
      {
        label: u.disabled ? t("users.enable") : t("users.disable"),
        icon: "x",
        disabled: self && !u.disabled,
        run: () =>
          void (async () => {
            if (
              !u.disabled &&
              !(await confirmAction(t("users.disable_confirm", { who: who(u) }), t("users.disable")))
            )
              return;
            await patch(
              u,
              { disabled: !u.disabled },
              u.disabled ? t("users.enabled", { who: who(u) }) : t("users.disabled_done", { who: who(u) }),
            );
          })(),
      },
      {
        label: t("users.reset_password"),
        icon: "key",
        run: () =>
          void (async () => {
            if (!(await confirmAction(t("users.reset_confirm", { who: who(u) }), t("users.reset_password"))))
              return;
            try {
              const r = await unwrap(
                api.POST("/api/v1/admin/users/{id}/reset-password", { params: { path: { id: u.id } } }),
              );
              setReset({ who: who(u), password: r.password });
            } catch (e) {
              toastError(e);
            }
          })(),
      },
      { kind: "separator" },
      {
        label: t("users.delete"),
        icon: "trash",
        danger: true,
        disabled: self,
        run: () =>
          void (async () => {
            // The menu has given the focus back to the row's button: once
            // the row is gone, on to the next one's.
            const from = document.activeElement;
            if (from instanceof HTMLElement) focusAfterRemoval(from, "li");
            if (!(await confirmAction(t("users.delete_confirm", { who: who(u) }), t("users.delete")))) return;
            try {
              await unwrap(api.DELETE("/api/v1/admin/users/{id}", { params: { path: { id: u.id } } }));
              toast({ title: t("users.deleted", { who: who(u) }) });
            } catch (e) {
              toastError(e);
            }
            await refresh();
          })(),
      },
    ];
  };

  return (
    <div class="settings-grid users-admin">
      <section class="settings-section" aria-labelledby="users-h">
        <h2 id="users-h">{t("users.title")}</h2>
        <dl class="stat-cells" aria-label={t("users.counts")}>
          <div class="stat-cell">
            <dt class="label">{t("users.total")}</dt>
            <dd data-testid="users-total">{users.data?.counts.total ?? "–"}</dd>
          </div>
          <div class="stat-cell">
            <dt class="label">{t("users.admins")}</dt>
            <dd>{users.data?.counts.admins ?? "–"}</dd>
          </div>
          <div class="stat-cell">
            <dt class="label">{t("users.disabled")}</dt>
            <dd>{users.data?.counts.disabled ?? "–"}</dd>
          </div>
        </dl>
        <label class="search-cell">
          <Icon name="search" size={16} />
          <span class="visually-hidden">{t("users.search")}</span>
          <input
            type="search"
            placeholder={t("users.search")}
            value={search()}
            onInput={(e) => {
              const v = e.currentTarget.value;
              setSearch(v);
              clearTimeout(timer);
              timer = setTimeout(() => setQuery(v.trim()), 250);
            }}
          />
        </label>
        <Show when={reset()}>
          {(r) => (
            <OnceSecret
              label={t("users.new_password_once", { who: r().who })}
              value={r().password}
              onDone={() => setReset(undefined)}
            />
          )}
        </Show>
        <ul class="user-list">
          <For
            each={users.data?.users}
            fallback={<li class="user-empty">{users.isLoading ? t("status.loading") : t("users.none")}</li>}
          >
            {(u) => (
              <li class="user-row" data-testid="user-row" data-username={u.username}>
                <div class="user-text">
                  <strong>
                    {who(u)}
                    <Show when={u.id === me().id}>
                      <span class="badge">{t("users.you")}</span>
                    </Show>
                    <Show when={u.is_admin}>
                      <span class="badge">{t("users.admin")}</span>
                    </Show>
                    <Show when={u.disabled}>
                      <span class="badge badge-danger">{t("users.is_disabled")}</span>
                    </Show>
                  </strong>
                  <Show when={u.name}>
                    <small class="user-username">{u.username}</small>
                  </Show>
                  <small>
                    {t("users.feeds", { n: u.subscriptions })} ·{" "}
                    {u.last_active_at
                      ? t("users.active", { when: relativeTime(u.last_active_at) })
                      : t("users.never_active")}{" "}
                    · {t("users.joined", { when: dateTime(u.created_at) })}
                  </small>
                </div>
                <button
                  type="button"
                  class="cell"
                  aria-label={t("users.actions", { who: who(u) })}
                  onClick={(e) =>
                    openMenu(
                      { label: t("users.actions", { who: who(u) }), items: actions(u) },
                      e.currentTarget.getBoundingClientRect(),
                      e.currentTarget,
                    )
                  }
                >
                  <Icon name="more" size={16} />
                </button>
              </li>
            )}
          </For>
        </ul>
      </section>
    </div>
  );
}

// Creating, editing and sharing a list (a hand-picked set of feeds with its
// own public page). A public list has a random link and, if its owner
// chooses one, an address of their own (`/l/<address>`); changing that
// address retires the old one, so it asks first. Loaded when first opened.

import { useNavigate } from "@solidjs/router";
import { useQueryClient } from "@tanstack/solid-query";
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { ApiError, api, type List, unwrap } from "../../api/client";
import { keys, useLibrary } from "../../api/queries";
import { confirmAction } from "../../components/Confirm";
import { Dialog } from "../../components/Dialog";
import { FormStatus } from "../../components/FormStatus";
import { Icon } from "../../components/Icon";
import { toast } from "../../components/Toasts";
import { type Key, t } from "../../i18n";
import { errorText } from "../../lib/errors";
import { safeUrl } from "../../lib/html";
import { VIEW_KEYS } from "../layout/state";
import { listDialog, setListDialog } from "../layout/ui";
import {
  type AddressProblem,
  addressProblem,
  addressUrl,
  cleanAddress,
  listAddress,
  shareUrl,
  suggestAddress,
} from "./share";
import { folderChoices, folderSubtree } from "./tree";

export { shareUrl } from "./share";

const PROBLEMS: Record<AddressProblem, Key> = {
  length: "list.address_length",
  chars: "list.address_chars",
  hyphens: "list.address_hyphens",
  reserved: "list.address_reserved",
};

/** The API path of a public list's file, by its address. */
const filePath = (list: List, file: string) => `/api/v1/public/lists/${listAddress(list)}/${file}`;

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
  // The form's live state (mounted per opening, so these start fresh).
  const [title, setTitle] = createSignal(current()?.title ?? "");
  const [isPublic, setPublic] = createSignal(current()?.is_public ?? false);
  const [address, setAddress] = createSignal(current()?.custom_slug ?? "");
  const [image, setImage] = createSignal(current()?.image_url ?? "");
  const [selected, setSelected] = createSignal(new Set<number>(current()?.feed_ids ?? []));
  const [filter, setFilter] = createSignal("");
  // The library can arrive after the dialog opens: take the list's values
  // once it does (and whenever another list is opened). Keyed by a memo of
  // the id: `current()` is a new object on every library refetch, and
  // re-reading it would overwrite what's being typed.
  const currentId = createMemo(() => current()?.id);
  createEffect(
    on(currentId, () => {
      const l = current();
      if (!l) return;
      setTitle(l.title);
      setPublic(l.is_public);
      setAddress(l.custom_slug ?? "");
      setImage(l.image_url ?? "");
      setSelected(new Set(l.feed_ids));
      setCopied(false);
    }),
  );
  const subscriptions = () => library.data?.subscriptions ?? [];
  const shown = createMemo(() => {
    const q = filter().trim().toLowerCase();
    return q === ""
      ? subscriptions()
      : subscriptions().filter((s) => s.title.toLowerCase().includes(q) || s.url.toLowerCase().includes(q));
  });
  const typedAddress = () => cleanAddress(address());
  const problem = () => (typedAddress() === "" ? undefined : addressProblem(typedAddress()));
  const picture = () => safeUrl(image().trim());

  const close = () => setListDialog(undefined);
  // A list's feeds decide its timeline: refresh both.
  const refresh = () =>
    Promise.all([
      qc.invalidateQueries({ queryKey: keys.library }),
      qc.invalidateQueries({ queryKey: keys.allEntries }),
    ]);
  const pick = (id: number, on: boolean) => {
    const next = new Set(selected());
    if (on) next.add(id);
    else next.delete(id);
    setSelected(next);
  };
  const addFolder = (folderId: number) => {
    const lib = library.data;
    if (!lib) return;
    const folders = folderSubtree(lib, folderId);
    const next = new Set(selected());
    for (const s of lib.subscriptions)
      if (s.folder_id != null && folders.has(s.folder_id)) next.add(s.feed_id);
    setSelected(next);
  };

  /** Saves the chosen address when it changed; false when it couldn't. */
  const saveAddress = async (list: List): Promise<boolean> => {
    const wanted = typedAddress();
    const before = list.custom_slug ?? "";
    if (wanted === before) return true;
    if (problem()) {
      setError(t(PROBLEMS[problem() as AddressProblem]));
      return false;
    }
    try {
      await unwrap(
        api.PUT("/api/v1/lists/{id}/address", {
          params: { path: { id: list.id } },
          body: { slug: wanted === "" ? null : wanted },
        }),
      );
      return true;
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 409
          ? t("list.address_taken", { address: wanted })
          : errorText(err),
      );
      return false;
    }
  };

  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    setError(undefined);
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const feeds = [...selected()];
    const existing = current();
    // A chosen address that changes retires the old one: ask first.
    const before = existing?.custom_slug ?? "";
    if (
      existing?.is_public &&
      before !== "" &&
      typedAddress() !== before &&
      !(await confirmAction(
        typedAddress() === ""
          ? t("list.address_remove_confirm", { address: addressUrl(before) })
          : t("list.address_change_confirm", { address: addressUrl(before) }),
        t("list.address_change"),
      ))
    )
      return;
    const base = {
      title: title(),
      description: String(form.get("description") ?? ""),
      view_type: Number(form.get("view") ?? 0),
      is_public: isPublic(),
      image_url: image().trim(),
    };
    try {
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
        list = await unwrap(
          api.POST("/api/v1/lists", {
            body: { ...base, image_url: base.image_url === "" ? null : base.image_url },
          }),
        );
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
      const addressSaved = await saveAddress(list);
      await refresh();
      if (!addressSaved) {
        // The rest is saved; stay so the address can be fixed.
        if (!existing) setListDialog(list.id);
        return;
      }
      toast({ title: existing ? t("list.saved") : t("list.created") });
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
      class="wide-dialog list-dialog"
    >
      <form class="stack" onSubmit={save}>
        <label>
          {t("list.title")}
          <input
            name="title"
            required
            maxLength={200}
            value={title()}
            onInput={(e) => setTitle(e.currentTarget.value)}
          />
        </label>
        <label>
          {t("list.description")}
          <textarea name="description" rows="2" maxLength={2000} value={current()?.description ?? ""} />
        </label>
        <div class="list-dialog-row">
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
          <label>
            {t("list.image")}
            <input
              type="url"
              inputMode="url"
              placeholder="https://…"
              maxLength={2000}
              value={image()}
              onInput={(e) => setImage(e.currentTarget.value)}
            />
          </label>
          <Show when={picture()}>
            {(src) => <img class="list-image-preview" src={src()} alt="" referrerpolicy="no-referrer" />}
          </Show>
        </div>
        <fieldset class="feed-picker-box">
          <legend>{t("list.feeds_count", { n: selected().size })}</legend>
          <div class="feed-picker-tools">
            <input
              type="search"
              aria-label={t("list.filter_feeds")}
              placeholder={t("list.filter_feeds")}
              value={filter()}
              onInput={(e) => setFilter(e.currentTarget.value)}
            />
            <select
              aria-label={t("list.add_folder")}
              value=""
              onChange={(e) => {
                const id = Number(e.currentTarget.value);
                e.currentTarget.value = "";
                if (id) addFolder(id);
              }}
            >
              <option value="">{t("list.add_folder")}</option>
              <For each={folderChoices(library.data)}>{(f) => <option value={f.id}>{f.label}</option>}</For>
            </select>
          </div>
          <div class="feed-picker">
            <For each={shown()} fallback={<p class="muted small">{t("list.no_feeds_match")}</p>}>
              {(s) => (
                <label class="check">
                  <input
                    type="checkbox"
                    checked={selected().has(s.feed_id)}
                    onChange={(e) => pick(s.feed_id, e.currentTarget.checked)}
                  />
                  {s.title}
                </label>
              )}
            </For>
          </div>
        </fieldset>
        <label class="check">
          <input type="checkbox" checked={isPublic()} onChange={(e) => setPublic(e.currentTarget.checked)} />
          {t("list.public")}
        </label>
        <Show when={isPublic()}>
          <div class="stack share-box">
            <p class="muted small">{t("list.share_hint")}</p>
            <label>
              {t("list.address")}
              <div class="address-input">
                <span class="address-prefix">/l/</span>
                <input
                  name="address"
                  autocomplete="off"
                  spellcheck={false}
                  maxLength={40}
                  placeholder={suggestAddress(title()) || t("list.address_placeholder")}
                  aria-invalid={!!problem()}
                  value={address()}
                  onInput={(e) => setAddress(e.currentTarget.value)}
                />
              </div>
            </label>
            <Show
              when={problem()}
              fallback={
                <p class="muted small" data-testid="address-preview">
                  {typedAddress() === ""
                    ? t("list.address_hint")
                    : t("list.address_preview", { url: addressUrl(typedAddress()) })}
                </p>
              }
            >
              {(p) => (
                <p class="form-error small" role="alert">
                  {t(PROBLEMS[p()])}
                </p>
              )}
            </Show>
            <Show
              when={!typedAddress() && suggestAddress(title()) && !addressProblem(suggestAddress(title()))}
            >
              <button type="button" class="button small" onClick={() => setAddress(suggestAddress(title()))}>
                {t("list.address_use", { address: suggestAddress(title()) })}
              </button>
            </Show>
            <Show when={current()?.is_public && current()}>
              {(l) => (
                <>
                  <code class="share-url">{shareUrl(l())}</code>
                  <div class="row wrap">
                    <button
                      type="button"
                      class="button small"
                      onClick={() =>
                        void navigator.clipboard?.writeText(shareUrl(l())).then(() => setCopied(true))
                      }
                    >
                      {copied() ? t("list.copied") : t("list.copy_link")}
                    </button>
                    <a class="button small" href={shareUrl(l())} target="_blank" rel="noopener noreferrer">
                      {t("list.open_page")}
                    </a>
                    <a
                      class="button small"
                      href={filePath(l(), "feed.xml")}
                      target="_blank"
                      rel="noopener external"
                    >
                      RSS
                    </a>
                    <a
                      class="button small"
                      href={filePath(l(), "feed.json")}
                      target="_blank"
                      rel="noopener external"
                    >
                      JSON Feed
                    </a>
                    <button
                      type="button"
                      class="button small"
                      title={t("list.new_link_hint")}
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
                </>
              )}
            </Show>
          </div>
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
                <Icon name="trash" size={16} /> {t("action.delete")}
              </button>
            )}
          </Show>
        </div>
      </form>
    </Dialog>
  );
}

export default ListDialog;

// Settings → Appearance: choose and order the reader toolbar's cells and
// the view strip's cells.

import { For, Show } from "solid-js";
import { Icon, type IconName } from "../../components/Icon";
import { t } from "../../i18n";
import { type CellChoice, isHiddenCell, moveCell, orderCells, toggleCell } from "../../lib/cells";
import { categoryTabs, readerTools, setCategoryTabs, setReaderTools } from "../../lib/prefs";
import { ALL_CATEGORIES, CATEGORY_ICONS, CATEGORY_KEYS } from "../layout/categories";
import { HIDDEN_TOOLS, READER_TOOLS } from "../reader/tools";

interface Item<T> {
  id: T;
  label: string;
  icon: IconName;
}

/** A list of cells, each shown or hidden and moved up or down. */
function OrderList<T>(props: {
  label: string;
  items: readonly Item<T>[];
  choice: CellChoice<T>;
  onChange: (c: CellChoice<T>) => void;
  fixed?: T;
  /** Items hidden until people show them. */
  defaultHidden?: readonly T[];
}) {
  const ordered = () =>
    orderCells(
      props.items.map((i) => i.id),
      props.choice,
      props.fixed,
    );
  const item = (id: T) => props.items.find((i) => i.id === id);
  const move = (i: number, delta: number) =>
    props.onChange({ ...props.choice, order: moveCell(ordered(), i, delta, props.fixed) });
  return (
    <ol class="order-list" aria-label={props.label}>
      <For each={ordered()}>
        {(id, i) => {
          const it = () => item(id);
          const hidden = () => isHiddenCell(props.choice, id, props.defaultHidden) && id !== props.fixed;
          const first = () => i() === (props.fixed === undefined ? 0 : 1);
          return (
            <li data-hidden={hidden() ? "" : undefined}>
              <span class="order-name">
                <Icon name={it()?.icon ?? "article"} size={16} />
                {it()?.label}
              </span>
              <Show
                when={id !== props.fixed}
                fallback={<span class="fixed-note label">{t("appearance.always_first")}</span>}
              >
                <button
                  type="button"
                  class="icon-button"
                  disabled={first()}
                  aria-label={t("appearance.move_up", { name: it()?.label ?? "" })}
                  title={t("appearance.move_up", { name: it()?.label ?? "" })}
                  onClick={() => move(i(), -1)}
                >
                  <span class="rot-up">
                    <Icon name="back" size={16} />
                  </span>
                </button>
                <button
                  type="button"
                  class="icon-button"
                  disabled={i() === ordered().length - 1}
                  aria-label={t("appearance.move_down", { name: it()?.label ?? "" })}
                  title={t("appearance.move_down", { name: it()?.label ?? "" })}
                  onClick={() => move(i(), 1)}
                >
                  <span class="rot-down">
                    <Icon name="back" size={16} />
                  </span>
                </button>
                <button
                  type="button"
                  class="toggle"
                  aria-pressed={!hidden()}
                  aria-label={t("appearance.show_item", { name: it()?.label ?? "" })}
                  onClick={() => props.onChange(toggleCell(props.choice, id, hidden(), props.defaultHidden))}
                >
                  {hidden() ? t("appearance.hidden") : t("appearance.shown")}
                </button>
              </Show>
            </li>
          );
        }}
      </For>
    </ol>
  );
}

export function ReaderToolbarSettings() {
  const items = () => READER_TOOLS.map((x) => ({ id: x.id, label: t(x.label), icon: x.icon }));
  return (
    <section class="settings-section" aria-labelledby="toolbar-h">
      <h2 id="toolbar-h">{t("appearance.toolbar")}</h2>
      <p class="setting-hint section-hint">{t("appearance.toolbar_hint")}</p>
      <OrderList
        label={t("appearance.toolbar")}
        items={items()}
        choice={readerTools()}
        onChange={setReaderTools}
        defaultHidden={HIDDEN_TOOLS}
      />
    </section>
  );
}

/** The tab strip's categories: order, and which show (a hidden one is hidden everywhere). */
export function CategoryTabSettings() {
  const items = () =>
    ALL_CATEGORIES.map((c) => ({
      id: c,
      label: t(CATEGORY_KEYS[c] ?? "category.articles"),
      icon: CATEGORY_ICONS[c] ?? "article",
    }));
  return (
    <section class="settings-section" aria-labelledby="categories-h">
      <h2 id="categories-h">{t("appearance.category_tabs")}</h2>
      <p class="setting-hint section-hint">{t("appearance.category_tabs_hint")}</p>
      <OrderList
        label={t("appearance.category_tabs")}
        items={items()}
        choice={categoryTabs()}
        onChange={setCategoryTabs}
      />
    </section>
  );
}

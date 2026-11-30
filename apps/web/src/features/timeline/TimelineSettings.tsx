// Settings › Appearance › Lists: how the timeline groups, sorts and marks
// entries read. Every one syncs to the account (lib/prefs.ts).

import { Show } from "solid-js";
import { t } from "../../i18n";
import {
  expandSocial,
  groupByDate,
  hoverDelayMs,
  markReadOnHover,
  markReadOnRender,
  markReadOnScroll,
  type SortOrder,
  setExpandSocial,
  setGroupByDate,
  setHoverDelayMs,
  setMarkReadOnHover,
  setMarkReadOnRender,
  setMarkReadOnScroll,
  setSortOrder,
  setTileHover,
  sortOrder,
  type TileHover,
  tileHover,
} from "../../lib/prefs";
import { Choice, SwitchRow } from "../settings/controls";

const HOVER_DELAYS = [300, 600, 1000, 2000] as const;

export function TimelineSettings() {
  return (
    <>
      <Choice<SortOrder>
        label={t("timeline.sort_label")}
        value={sortOrder()}
        onChange={setSortOrder}
        options={[
          { value: "newest", label: t("timeline.sorted_newest") },
          { value: "oldest", label: t("timeline.sorted_oldest") },
        ]}
      />
      <SwitchRow
        label={t("timeline.group_by_date")}
        hint={t("timeline.group_by_date_hint")}
        checked={groupByDate()}
        onChange={setGroupByDate}
      />
      <SwitchRow
        label={t("timeline.mark_on_scroll")}
        hint={t("timeline.mark_on_scroll_hint")}
        checked={markReadOnScroll()}
        onChange={setMarkReadOnScroll}
      />
      <SwitchRow
        label={t("timeline.mark_on_render")}
        hint={t("timeline.mark_on_render_hint")}
        checked={markReadOnRender()}
        onChange={setMarkReadOnRender}
      />
      <SwitchRow
        label={t("timeline.mark_on_hover")}
        hint={t("timeline.mark_on_hover_hint")}
        checked={markReadOnHover()}
        onChange={setMarkReadOnHover}
      />
      <Show when={markReadOnHover()}>
        <Choice<number>
          label={t("timeline.hover_delay")}
          value={HOVER_DELAYS.find((d) => d === hoverDelayMs()) ?? 600}
          onChange={setHoverDelayMs}
          options={HOVER_DELAYS.map((d) => ({ value: d, label: t("timeline.seconds", { n: d / 1000 }) }))}
        />
      </Show>
      <SwitchRow label={t("timeline.expand_social")} checked={expandSocial()} onChange={setExpandSocial} />
      <Choice<TileHover>
        label={t("timeline.tile_hover")}
        hint={t("timeline.tile_hover_hint")}
        value={tileHover()}
        onChange={setTileHover}
        options={[
          { value: "subtle", label: t("timeline.tile_hover_subtle") },
          { value: "card", label: t("timeline.tile_hover_card") },
        ]}
      />
    </>
  );
}

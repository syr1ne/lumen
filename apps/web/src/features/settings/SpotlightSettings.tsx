// Settings → Appearance → Spotlight: words or patterns highlighted in
// lists and articles, in priority order.

import { createUniqueId, For, Index, Show } from "solid-js";
import { Icon } from "../../components/Icon";
import { Spot } from "../../components/Spot";
import { t } from "../../i18n";
import { moveCell } from "../../lib/cells";
import { type SpotRule, setSpotRules, spotRules } from "../../lib/prefs";
import { newRule, ruleError, SPOT_COLORS } from "../../lib/spotlight";
import { RadioCell } from "./controls";

function update(i: number, patch: Partial<SpotRule>) {
  setSpotRules(spotRules().map((r, j) => (j === i ? { ...r, ...patch } : r)));
}

function RuleRow(props: { rule: SpotRule; index: number; count: number }) {
  const error = () => ruleError(props.rule);
  const name = createUniqueId();
  const custom = () => !(SPOT_COLORS as readonly string[]).includes(props.rule.color);
  return (
    <div class="spot-rule">
      <div class="cells">
        <input
          type="text"
          value={props.rule.pattern}
          placeholder={t("appearance.spot_pattern")}
          aria-label={t("appearance.spot_pattern")}
          aria-invalid={error() ? "true" : undefined}
          spellcheck={false}
          onChange={(e) => update(props.index, { pattern: e.currentTarget.value })}
        />
        <button
          type="button"
          class="toggle"
          aria-pressed={props.rule.regex}
          title={t("appearance.spot_regex_hint")}
          onClick={() => update(props.index, { regex: !props.rule.regex })}
        >
          {t("appearance.spot_regex")}
        </button>
        <button
          type="button"
          class="toggle"
          aria-pressed={props.rule.caseSensitive}
          aria-label={t("appearance.spot_case")}
          title={t("appearance.spot_case")}
          onClick={() => update(props.index, { caseSensitive: !props.rule.caseSensitive })}
        >
          Aa
        </button>
        <button
          type="button"
          class="toggle"
          aria-pressed={props.rule.enabled}
          aria-label={t("appearance.spot_enabled")}
          onClick={() => update(props.index, { enabled: !props.rule.enabled })}
        >
          {props.rule.enabled ? t("appearance.on") : t("appearance.off")}
        </button>
        <button
          type="button"
          class="icon-button"
          disabled={props.index === 0}
          aria-label={t("appearance.move_up", { name: props.rule.pattern })}
          onClick={() => setSpotRules(moveCell(spotRules(), props.index, -1))}
        >
          <span class="rot-up">
            <Icon name="back" size={16} />
          </span>
        </button>
        <button
          type="button"
          class="icon-button"
          disabled={props.index === props.count - 1}
          aria-label={t("appearance.move_down", { name: props.rule.pattern })}
          onClick={() => setSpotRules(moveCell(spotRules(), props.index, 1))}
        >
          <span class="rot-down">
            <Icon name="back" size={16} />
          </span>
        </button>
        <button
          type="button"
          class="icon-button"
          aria-label={t("appearance.spot_delete")}
          title={t("appearance.spot_delete")}
          onClick={() => setSpotRules(spotRules().filter((_, j) => j !== props.index))}
        >
          <Icon name="x" size={16} />
        </button>
      </div>
      <fieldset class="swatch-cells">
        <legend class="visually-hidden">{t("appearance.spot_color")}</legend>
        <For each={SPOT_COLORS}>
          {(c) => (
            <RadioCell
              name={name}
              class="swatch"
              checked={props.rule.color === c}
              label={c}
              style={{ "--swatch": c }}
              onSelect={() => update(props.index, { color: c })}
            >
              <span class="swatch-fill" />
            </RadioCell>
          )}
        </For>
        <label
          class="swatch swatch-custom"
          data-checked={custom() ? "" : undefined}
          title={t("appearance.accent_custom")}
          style={{ "--swatch": props.rule.color }}
        >
          <Show when={custom()} fallback={<Icon name="plus" size={14} />}>
            <span class="swatch-fill" />
          </Show>
          <input
            type="color"
            aria-label={t("appearance.accent_custom")}
            value={props.rule.color}
            onChange={(e) => update(props.index, { color: e.currentTarget.value.toLowerCase() })}
          />
        </label>
      </fieldset>
      <Show when={error()}>
        {(message) => (
          <p class="form-error" role="alert">
            {t("appearance.spot_invalid", { error: message() })}
          </p>
        )}
      </Show>
    </div>
  );
}

export function SpotlightSettings() {
  return (
    <section class="settings-section" aria-labelledby="spotlight-h">
      <h2 id="spotlight-h">{t("appearance.spotlight")}</h2>
      <p class="setting-hint section-hint">{t("appearance.spotlight_hint")}</p>
      <div class="spot-rules">
        <Index each={spotRules()}>
          {(rule, i) => <RuleRow rule={rule()} index={i} count={spotRules().length} />}
        </Index>
      </div>
      <p class="spot-preview">
        <span class="label">{t("appearance.spot_preview")}</span> <Spot text={t("appearance.spot_sample")} />
      </p>
      <div class="section-actions">
        <button
          type="button"
          class="cell"
          onClick={() =>
            setSpotRules([...spotRules(), newRule(SPOT_COLORS[spotRules().length % SPOT_COLORS.length])])
          }
        >
          <Icon name="plus" size={16} />
          {t("appearance.spot_add")}
        </button>
      </div>
    </section>
  );
}

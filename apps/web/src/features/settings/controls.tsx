// Setting controls in the grid design: a choice is a row of cells, a switch
// is a whole row you can hit anywhere.

import { createUniqueId, For, type JSX, Show } from "solid-js";
import { Icon } from "../../components/Icon";
import { t } from "../../i18n";

/** A setting's name (and an optional hint or value) above its control. */
export function Setting(props: { label: string; hint?: string; value?: string; children: JSX.Element }) {
  return (
    <div class="setting">
      <div class="setting-head">
        <span class="label">{props.label}</span>
        <Show when={props.value}>
          <span class="value">{props.value}</span>
        </Show>
      </div>
      <Show when={props.hint}>
        <p class="setting-hint">{props.hint}</p>
      </Show>
      {props.children}
    </div>
  );
}

/** A radio button drawn as a cell (the input itself is visually hidden). */
export function RadioCell(props: {
  name: string;
  checked: boolean;
  onSelect: () => void;
  label?: string;
  class?: string;
  style?: JSX.CSSProperties;
  children: JSX.Element;
}) {
  return (
    <label class={props.class ?? "cell"} style={props.style} title={props.label}>
      <input
        type="radio"
        class="visually-hidden"
        name={props.name}
        checked={props.checked}
        aria-label={props.label}
        onChange={(e) => e.currentTarget.checked && props.onSelect()}
      />
      {props.children}
    </label>
  );
}

/** The last swatch in a row: a colour picker, showing the colour once one is picked. */
export function CustomSwatch(props: {
  picked: boolean;
  /** What the swatch shows. */
  swatch: string;
  /** Where the picker starts. */
  value: string;
  iconSize: number;
  onPick: (colour: string) => void;
}) {
  return (
    <label
      class="swatch swatch-custom"
      data-checked={props.picked ? "" : undefined}
      title={t("appearance.accent_custom")}
      style={{ "--swatch": props.swatch }}
    >
      <Show when={props.picked} fallback={<Icon name="plus" size={props.iconSize} />}>
        <span class="swatch-fill" />
      </Show>
      <input
        type="color"
        aria-label={t("appearance.accent_custom")}
        value={props.value}
        onChange={(e) => props.onPick(e.currentTarget.value.toLowerCase())}
      />
    </label>
  );
}

/** One of several values, as a row of cells (a radio group). */
export function Choice<T>(props: {
  label: string;
  hint?: string;
  value: T;
  options: readonly { value: T; label: string; font?: string }[];
  onChange: (v: T) => void;
  class?: string;
}): JSX.Element {
  const name = createUniqueId();
  return (
    <Setting label={props.label} {...(props.hint ? { hint: props.hint } : {})}>
      <fieldset class={`choice-cells ${props.class ?? ""}`}>
        <legend class="visually-hidden">{props.label}</legend>
        <For each={props.options}>
          {(o) => (
            <RadioCell
              name={name}
              checked={props.value === o.value}
              onSelect={() => props.onChange(o.value)}
              {...(o.font ? { style: { "font-family": o.font } } : {})}
            >
              <span data-font={o.font ? "" : undefined}>{o.label}</span>
            </RadioCell>
          )}
        </For>
      </fieldset>
    </Setting>
  );
}

/** On or off, as a full-width row. */
export function SwitchRow(props: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <button
      type="button"
      class="switch-row"
      role="switch"
      aria-checked={props.checked}
      onClick={() => props.onChange(!props.checked)}
    >
      <span>
        {props.label}
        <Show when={props.hint}>
          <small>{props.hint}</small>
        </Show>
      </span>
      <span class="switch-mark" aria-hidden="true">
        {props.checked ? t("appearance.on") : t("appearance.off")}
      </span>
    </button>
  );
}

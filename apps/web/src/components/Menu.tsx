// A context menu: right-click, long-press on touch screens, or the keyboard's
// menu key (or Shift+F10) on a focused row. One menu at a time, mounted once
// (`MenuHost`). Arrow keys move between items (roving focus), Home/End jump,
// a letter jumps to the next item starting with it, Escape closes and gives
// focus back. It opens beside the pointer or the row, flipping to stay on
// screen, and toward the middle of the window when the sidebar is on the
// right (the layout mirrors). It comes and goes with the pixel dissolve
// (lib/boxyWave); choosing an item acts at once, the ash is only a picture.
// A modal opening over it (the command palette, a dialog) closes it: the
// menu would be left open, unusable, behind it.

import { createEffect, createSignal, For, Match, on, onCleanup, Show, Switch } from "solid-js";
import { boxyWave, WAVES, waveTrigger } from "../lib/boxyWave";
import { isPhone } from "../lib/prefs";
import { uiZoom } from "../lib/uiZoom";
import { Icon, type IconName } from "./Icon";
import { modalHost } from "./modal";

export type MenuEntry =
  | {
      kind?: "item";
      label: string;
      icon?: IconName;
      run: () => void;
      danger?: boolean;
      disabled?: boolean;
      /** A checkable item (aria-checked); `radio` for one-of-a-group choices. */
      checked?: boolean;
      role?: "checkbox" | "radio";
    }
  | { kind: "separator" }
  | { kind: "heading"; label: string };

export interface MenuSpec {
  /** The menu's accessible name. */
  label: string;
  items: MenuEntry[];
}

interface Open extends MenuSpec {
  /** Pointer position, or the element the menu belongs to. */
  at: { x: number; y: number } | DOMRect;
  /** Focus goes back here when the menu closes. */
  returnFocus: HTMLElement | null;
}

const [open, setOpen] = createSignal<Open>();
/** The open menu's element, captured for its dissolve as it closes. */
let menuEl: HTMLDivElement | undefined;

/** Opens a menu at a pointer position or beside an element. */
export function openMenu(spec: MenuSpec, at: { x: number; y: number } | DOMRect, returnFocus?: HTMLElement) {
  if (spec.items.length === 0) return;
  setOpen({ ...spec, at, returnFocus: returnFocus ?? (document.activeElement as HTMLElement | null) });
}

function closeMenu(restoreFocus = true) {
  const current = open();
  if (current && menuEl?.isConnected) {
    // Captured now; the menu itself goes at once.
    const run = waveTrigger("menu");
    if (run.animate) void boxyWave(menuEl, "disappear", { ...WAVES.quickSmall, signal: run.signal });
  }
  setOpen(undefined);
  if (restoreFocus) current?.returnFocus?.focus?.();
}

const LONG_PRESS_MS = 500;
const MOVE_SLOP = 10;

/**
 * Wires an element to a menu: right-click, long-press (touch) and the menu
 * key / Shift+F10. `build` returns the menu, or nothing to let the browser
 * show its own. Use as `ref={(el) => menuTrigger(el, () => spec)}`.
 */
export function menuTrigger(el: HTMLElement, build: (e: Event) => MenuSpec | undefined): void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let start: { x: number; y: number } | undefined;
  let suppressClick = false;
  const cancel = () => {
    clearTimeout(timer);
    timer = undefined;
    start = undefined;
  };
  const onContext = (e: MouseEvent) => {
    const spec = build(e);
    if (!spec) return;
    e.preventDefault();
    // A touch long-press already opened it.
    if (open()) return;
    openMenu(spec, { x: e.clientX, y: e.clientY }, e.target instanceof HTMLElement ? e.target : el);
  };
  const onDown = (e: PointerEvent) => {
    if (e.pointerType !== "touch") return;
    cancel();
    start = { x: e.clientX, y: e.clientY };
    const target = e.target instanceof HTMLElement ? e.target : el;
    timer = setTimeout(() => {
      const at = start;
      cancel();
      const spec = build(e);
      if (!spec || !at) return;
      suppressClick = true;
      openMenu(spec, at, target);
    }, LONG_PRESS_MS);
  };
  const onMove = (e: PointerEvent) => {
    if (start && Math.hypot(e.clientX - start.x, e.clientY - start.y) > MOVE_SLOP) cancel();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "ContextMenu" && !(e.shiftKey && e.key === "F10")) return;
    const spec = build(e);
    if (!spec) return;
    e.preventDefault();
    const target = e.target instanceof HTMLElement ? e.target : el;
    openMenu(spec, target.getBoundingClientRect(), target);
  };
  // The click that ends a long-press must not also open the link.
  const onClick = (e: MouseEvent) => {
    if (!suppressClick) return;
    suppressClick = false;
    e.preventDefault();
    e.stopPropagation();
  };
  el.addEventListener("contextmenu", onContext);
  el.addEventListener("pointerdown", onDown);
  el.addEventListener("pointermove", onMove);
  el.addEventListener("pointerup", cancel);
  el.addEventListener("pointercancel", cancel);
  el.addEventListener("keydown", onKey);
  el.addEventListener("click", onClick, { capture: true });
  onCleanup(() => {
    cancel();
    el.removeEventListener("contextmenu", onContext);
    el.removeEventListener("pointerdown", onDown);
    el.removeEventListener("pointermove", onMove);
    el.removeEventListener("pointerup", cancel);
    el.removeEventListener("pointercancel", cancel);
    el.removeEventListener("keydown", onKey);
    el.removeEventListener("click", onClick, { capture: true });
  });
}

const GAP = 8;

/**
 * Where a menu of `size` goes: at the point (flipped left or up when it
 * would leave the window), or beside a row: aligned to the row's start
 * edge, or its end edge when the sidebar is on the right, just below it.
 */
export function placeMenu(
  at: { x: number; y: number } | DOMRect,
  size: { width: number; height: number },
  viewport: { width: number; height: number },
  sideRight: boolean,
): { x: number; y: number } {
  let x: number;
  let y: number;
  if ("width" in at) {
    x = sideRight ? at.right - size.width : at.left;
    y = at.bottom;
    if (y + size.height > viewport.height - GAP) y = at.top - size.height;
  } else {
    x = at.x;
    y = at.y;
    if (x + size.width > viewport.width - GAP) x = at.x - size.width;
    if (y + size.height > viewport.height - GAP) y = at.y - size.height;
  }
  x = Math.min(Math.max(GAP, x), Math.max(GAP, viewport.width - size.width - GAP));
  y = Math.min(Math.max(GAP, y), Math.max(GAP, viewport.height - size.height - GAP));
  return { x, y };
}

/** Mounted once; shows the open menu. */
export function MenuHost() {
  let ref: HTMLDivElement | undefined;
  const [pos, setPos] = createSignal<{ x: number; y: number }>();
  const items = () => [
    ...(ref?.querySelectorAll<HTMLButtonElement>("[data-menu-item]:not(:disabled)") ?? []),
  ];
  const focusAt = (i: number) => {
    const all = items();
    if (all.length === 0) return;
    all[(i + all.length) % all.length]?.focus();
  };
  createEffect(on(modalHost, (host) => host && closeMenu(false), { defer: true }));
  createEffect(() => {
    const current = open();
    setPos(undefined);
    if (!current || !ref) return;
    // Phones: a sheet along the bottom, under the thumb (CSS places it).
    if (isPhone()) setPos({ x: 0, y: 0 });
    const rect = ref.getBoundingClientRect();
    const p = placeMenu(
      current.at,
      { width: rect.width, height: rect.height },
      { width: window.innerWidth, height: window.innerHeight },
      document.documentElement.dataset.side === "right",
    );
    // Logical offsets: left-to-right documents measure from the left edge.
    const rtl = getComputedStyle(document.documentElement).direction === "rtl";
    const at = rtl ? { x: window.innerWidth - p.x - rect.width, y: p.y } : p;
    // Placed in window pixels; the menu's offsets are in the zoomed app's.
    const k = uiZoom(ref);
    if (!isPhone()) setPos({ x: at.x / k, y: at.y / k });
    queueMicrotask(() => {
      focusAt(0);
      // Placed by now (and not painted yet).
      const el = ref;
      if (!el?.isConnected || open() !== current) return;
      const run = waveTrigger("menu");
      if (!run.animate) return;
      el.classList.add("waving");
      void boxyWave(el, "appear", { ...WAVES.quickSmall, signal: run.signal }).then(() =>
        el.classList.remove("waving"),
      );
    });
    const away = (e: Event) => {
      if (ref && e.target instanceof Node && ref.contains(e.target)) return;
      closeMenu(false);
    };
    const gone = () => closeMenu(false);
    // Close when people scroll (wheel, touch), not on every scroll event: the
    // timeline adjusts its own scroll position as rows settle, which used to
    // close a menu the moment it opened.
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("wheel", away, { capture: true, passive: true });
    document.addEventListener("touchmove", away, { capture: true, passive: true });
    window.addEventListener("resize", gone);
    window.addEventListener("blur", gone);
    onCleanup(() => {
      document.removeEventListener("pointerdown", away, true);
      document.removeEventListener("wheel", away, true);
      document.removeEventListener("touchmove", away, true);
      window.removeEventListener("resize", gone);
      window.removeEventListener("blur", gone);
    });
  });
  const onKey = (e: KeyboardEvent) => {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    switch (e.key) {
      case "ArrowDown":
        focusAt(at + 1);
        break;
      case "ArrowUp":
        focusAt(at < 0 ? -1 : at - 1);
        break;
      case "Home":
        focusAt(0);
        break;
      case "End":
        focusAt(-1);
        break;
      case "Escape":
        closeMenu();
        break;
      case "Tab":
        closeMenu();
        break;
      default: {
        if (e.key.length !== 1 || e.metaKey || e.ctrlKey || e.altKey) return;
        const letter = e.key.toLocaleLowerCase();
        const next = [...all.slice(at + 1), ...all.slice(0, at + 1)].find((b) =>
          (b.textContent ?? "").trim().toLocaleLowerCase().startsWith(letter),
        );
        next?.focus();
      }
    }
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <Show when={open()}>
      {(m) => (
        <>
          {/* Behind the sheet; a tap on it is a tap away, which closes. */}
          <Show when={isPhone()}>
            <div class="menu-scrim" aria-hidden="true" />
          </Show>
          <div
            ref={(el) => {
              ref = el;
              menuEl = el;
            }}
            class="menu"
            role="menu"
            aria-label={m().label}
            tabIndex={-1}
            data-placed={pos() ? "" : undefined}
            data-sheet={isPhone() ? "" : undefined}
            style={
              isPhone()
                ? undefined
                : {
                    "inset-inline-start": `${pos()?.x ?? 0}px`,
                    "inset-block-start": `${pos()?.y ?? 0}px`,
                  }
            }
            on:keydown={onKey}
          >
            <Show when={isPhone()}>
              <div class="menu-sheet-head label" aria-hidden="true">
                {m().label}
              </div>
            </Show>
            <For each={m().items}>
              {(entry) => (
                <Switch>
                  <Match when={entry.kind === "separator"}>
                    <hr class="menu-separator" />
                  </Match>
                  <Match when={entry.kind === "heading" && entry}>
                    {(h) => <div class="menu-heading label">{h().label}</div>}
                  </Match>
                  <Match when={(entry.kind ?? "item") === "item" && entry.kind !== "heading" && entry}>
                    {(raw) => {
                      const item = raw() as Extract<MenuEntry, { run: () => void }>;
                      return (
                        <button
                          type="button"
                          data-menu-item
                          class="menu-item"
                          classList={{ danger: !!item.danger }}
                          {...(item.role
                            ? { role: `menuitem${item.role}`, "aria-checked": item.checked ?? false }
                            : { role: "menuitem" })}
                          tabIndex={-1}
                          disabled={item.disabled}
                          onClick={() => {
                            closeMenu();
                            item.run();
                          }}
                        >
                          <span class="menu-mark" aria-hidden="true">
                            <Show
                              when={item.checked !== undefined}
                              fallback={item.icon ? <Icon name={item.icon} size={16} /> : null}
                            >
                              <Show when={item.checked}>
                                <Icon name="check" size={16} />
                              </Show>
                            </Show>
                          </span>
                          <span class="menu-label">{item.label}</span>
                        </button>
                      );
                    }}
                  </Match>
                </Switch>
              )}
            </For>
          </div>
        </>
      )}
    </Show>
  );
}

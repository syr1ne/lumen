import { createRoot, createSignal } from "solid-js";
import { afterEach, describe, expect, it } from "vitest";
import { drawerModal } from "./drawer";

describe("the phone's drawer", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  const layout = () => {
    document.body.innerHTML = `
      <div class="reader-layout">
        <nav class="sidebar">
          <div class="sidebar-tools"><button id="add">Add</button></div>
          <div class="sidebar-scroll">
            <a href="/view/0" id="all">All</a>
            <a href="/feed/2" id="feed" aria-current="page">Feed</a>
          </div>
        </nav>
        <button class="drawer-scrim" tabindex="-1" aria-hidden="true"></button>
        <section class="timeline"><button id="feeds">Feeds</button></section>
        <section class="reader"></section>
        <dialog class="palette"></dialog>
        <nav class="reading-bar" data-own-inert=""></nav>
      </div>`;
    return document.querySelector(".reader-layout") as HTMLElement;
  };
  const $ = (sel: string) => document.querySelector(sel) as HTMLElement;
  const inert = (sel: string) => $(sel).hasAttribute("inert");

  it("takes the focus to the open list, leaves the rest inert, and gives focus back as it closes", () => {
    const root = layout();
    const [open, setOpen] = createSignal(false);
    const dispose = createRoot((dispose) => {
      drawerModal(root, open);
      return dispose;
    });
    $("#feeds").focus();
    setOpen(true);
    expect(document.activeElement).toBe($("#feed"));
    expect(inert(".timeline")).toBe(true);
    expect(inert(".reader")).toBe(true);
    // The scrim closes it with a tap; the drawer itself stays usable.
    expect(inert(".drawer-scrim")).toBe(false);
    expect(inert(".sidebar")).toBe(false);
    // A dialog kept mounted can open over the drawer (Edit feed from a row's menu).
    expect(inert(".palette")).toBe(false);
    // The reading bar sets its own (ReadingBar.tsx): left to it.
    expect(inert(".reading-bar")).toBe(false);

    setOpen(false);
    expect(inert(".timeline")).toBe(false);
    expect(inert(".reader")).toBe(false);
    expect(document.activeElement).toBe($("#feeds"));
    dispose();
  });

  it("leaves the focus where something opened from the drawer took it", () => {
    const root = layout();
    const palette = document.createElement("input");
    document.body.append(palette);
    const [open, setOpen] = createSignal(false);
    const dispose = createRoot((dispose) => {
      drawerModal(root, open);
      return dispose;
    });
    $("#feeds").focus();
    setOpen(true);
    palette.focus();
    setOpen(false);
    expect(document.activeElement).toBe(palette);
    dispose();
  });

  it("leaves what was already inert as it was, and lets go of the rest when unmounted", () => {
    const root = layout();
    $(".reader").setAttribute("inert", "");
    const [open, setOpen] = createSignal(false);
    const dispose = createRoot((dispose) => {
      drawerModal(root, open);
      return dispose;
    });
    setOpen(true);
    expect(inert(".timeline")).toBe(true);
    dispose();
    expect(inert(".timeline")).toBe(false);
    expect(inert(".reader")).toBe(true);
  });
});

import { afterEach, describe, expect, it } from "vitest";
import { focusAfterRemoval, refocus } from "./focus";

const tick = () => new Promise((r) => setTimeout(r));

describe("focusAfterRemoval", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  const list = (n: number) => {
    document.body.innerHTML = `<section><ul>${Array.from(
      { length: n },
      (_, i) => `<li id="r${i}"><button>Test</button><button class="remove">Remove ${i}</button></li>`,
    ).join("")}</ul><input id="after"></section>`;
  };
  const remove = (i: number) =>
    document.querySelector<HTMLButtonElement>(`#r${i} .remove`) as HTMLButtonElement;

  it("moves the focus to the same button of the row taking the removed one's place", async () => {
    list(3);
    remove(1).focus();
    focusAfterRemoval(remove(1), "li");
    document.querySelector("#r1")?.remove();
    await tick();
    expect(document.activeElement).toBe(remove(2));
  });

  it("goes to the row before after the last, and out of the list after the only one", async () => {
    list(2);
    remove(1).focus();
    focusAfterRemoval(remove(1), "li");
    document.querySelector("#r1")?.remove();
    await tick();
    expect(document.activeElement).toBe(remove(0));

    focusAfterRemoval(remove(0), "li");
    document.querySelector("ul")?.remove();
    await tick();
    expect(document.activeElement).toBe(document.querySelector("#after"));
  });

  it("finds the row in its place when the whole list is drawn again", async () => {
    list(3);
    remove(0).focus();
    focusAfterRemoval(remove(0), "li");
    const ul = document.querySelector("ul") as HTMLUListElement;
    ul.innerHTML = `<li><button>Test</button><button class="remove">Remove 1</button></li>`;
    await tick();
    expect(document.activeElement?.textContent).toBe("Remove 1");
  });

  it("leaves the focus alone while the row stays, or once it is somewhere else", async () => {
    list(3);
    remove(1).focus();
    focusAfterRemoval(remove(1), "li");
    // Something else changes (a toast): the row is still there.
    document.body.append(document.createElement("div"));
    await tick();
    expect(document.activeElement).toBe(remove(1));
    // Focus moved on by itself before the row went.
    (document.querySelector("#after") as HTMLInputElement).focus();
    document.querySelector("#r1")?.remove();
    await tick();
    expect(document.activeElement).toBe(document.querySelector("#after"));
  });
});

describe("refocus", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  it("moves the focus off a control that was disabled, to the first usable target", () => {
    document.body.innerHTML = `<button id="used">Unsubscribe</button><button id="off" disabled>Pause</button><input id="all" type="checkbox">`;
    const used = document.getElementById("used") as HTMLButtonElement;
    used.focus();
    used.disabled = true;
    refocus(used, document.getElementById("off"), document.getElementById("all"));
    expect(document.activeElement?.id).toBe("all");
  });

  it("gives it back to the control used once it is enabled again, and leaves usable focus alone", () => {
    document.body.innerHTML = `<button id="used">Pause</button><input id="all" type="checkbox"><input id="elsewhere">`;
    const used = document.getElementById("used") as HTMLButtonElement;
    // Gone to <body> while it was disabled.
    refocus(used, document.getElementById("all"));
    expect(document.activeElement).toBe(used);
    (document.getElementById("elsewhere") as HTMLInputElement).focus();
    refocus(used);
    expect(document.activeElement?.id).toBe("elsewhere");
  });
});

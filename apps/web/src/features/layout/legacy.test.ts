import { describe, expect, it } from "vitest";
import { legacyPath } from "./legacy";

describe("legacyPath", () => {
  it("maps legacy lists to today's routes", () => {
    expect(legacyPath("/pictures")).toBe("/view/2");
    expect(legacyPath("/articles")).toBe("/view/0");
    expect(legacyPath("/notifications/")).toBe("/view/5");
    expect(legacyPath("/articles/feed/3")).toBe("/feed/3");
    expect(legacyPath("/social/folder/9")).toBe("/folder/9");
    expect(legacyPath("/starred")).toBe("/starred");
    expect(legacyPath("/later")).toBe("/later");
    expect(legacyPath("/history")).toBe("/history");
    expect(legacyPath("/list/4")).toBe("/list/4");
    expect(legacyPath("/smart/5")).toBe("/smart/5");
    expect(legacyPath("/everything")).toBe("/");
  });

  it("keeps the open entry and the search", () => {
    expect(legacyPath("/articles/feed/3/entry/42")).toBe("/feed/3?entry=42");
    expect(legacyPath("/articles/folder/3/entry/42")).toBe("/folder/3?entry=42");
    expect(legacyPath("/pictures/entry/7")).toBe("/view/2?entry=7");
    expect(legacyPath("/articles/feed/3/search/a%20b")).toBe("/feed/3?q=a+b");
    // Older search links search All.
    expect(legacyPath("/search/rust")).toBe("/?q=rust");
    expect(legacyPath("/videos/search/rust%20%26%20co%2F2/entry/3")).toBe(
      "/view/3?q=rust+%26+co%2F2&entry=3",
    );
    expect(legacyPath("/everything/search/x/entry/5")).toBe("/?q=x&entry=5");
  });

  it("reads markers from the end (search words may look like markers)", () => {
    expect(legacyPath("/history/search/entry")).toBe("/history?q=entry");
    expect(legacyPath("/starred/search/search/entry/8")).toBe("/starred?q=search&entry=8");
  });

  it("sends anything else to All", () => {
    expect(legacyPath("/nonsense/path")).toBe("/");
    expect(legacyPath("/inbox/2")).toBe("/");
    expect(legacyPath("/inbox/2/entry/9")).toBe("/?entry=9");
    expect(legacyPath("/articles/feed/x")).toBe("/");
    expect(legacyPath("/list/abc")).toBe("/");
    expect(legacyPath("/ai/3")).toBe("/");
    // Blank searches and bad entry ids are dropped.
    expect(legacyPath("/starred/search/%20")).toBe("/starred");
    expect(legacyPath("/starred/entry/abc")).toBe("/starred");
    expect(legacyPath("/search/%E0%A4%A")).toBe("/?q=%25E0%25A4%25A");
  });
});

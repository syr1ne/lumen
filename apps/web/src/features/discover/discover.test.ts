import { describe, expect, it } from "vitest";
import { exportHref } from "./exportLink";
import {
  feedMatches,
  fillRoute,
  folderMatches,
  folderState,
  folderUrls,
  importTree,
  isSearchWord,
  matchingUrls,
  type OpmlPreviewFeed,
  opmlText,
  routeDocsUrl,
  withUrls,
} from "./logic";

describe("RSSHub routes", () => {
  const path = "/github/issue/:user/:repo/:state?/:labels?";
  it("fills required and optional parameters", () => {
    expect(fillRoute(path, { user: "rust-lang", repo: "rust" })).toBe("rsshub://github/issue/rust-lang/rust");
    expect(fillRoute(path, { user: "a", repo: "b", state: "open", labels: "bug" })).toBe(
      "rsshub://github/issue/a/b/open/bug",
    );
    // A later optional parameter can't be given without the one before it.
    expect(fillRoute(path, { user: "a", repo: "b", labels: "bug" })).toBe("rsshub://github/issue/a/b");
    expect(fillRoute(path, { user: "a" })).toBeUndefined();
    expect(fillRoute(path, { user: " ", repo: "b" })).toBeUndefined();
  });
  it("escapes what would end the path: a value can't add a query or cut the address", () => {
    expect(fillRoute("/twitter/user/:id", { id: "a?limit=1#x" })).toBe(
      "rsshub://twitter/user/a%3Flimit=1%23x",
    );
    expect(fillRoute("/twitter/user/:id", { id: "a/b%20c" })).toBe("rsshub://twitter/user/a/b%20c");
  });
  it("keeps parameter names with patterns and spaces encoded", () => {
    expect(fillRoute("/x/:id{\\d+}/:q?", { id: "12", q: "a b" })).toBe("rsshub://x/12/a%20b");
  });
  it("links the docs of the first category", () => {
    expect(routeDocsUrl({ categories: ["programming", "x"] })).toBe(
      "https://docs.rsshub.app/routes/programming",
    );
    expect(routeDocsUrl({ categories: [] })).toBe("https://docs.rsshub.app/");
  });
  it("tells words from addresses", () => {
    expect(isSearchWord("github")).toBe(true);
    expect(isSearchWord("bilibili video")).toBe(true);
    for (const a of ["example.com", "https://x", "rsshub://a/b", "localhost:8080", "a/b", " "]) {
      expect(isSearchWord(a)).toBe(false);
    }
  });
});

describe("OPML export", () => {
  it("sends only what differs from the defaults", () => {
    expect(exportHref({ layout: "folders", rsshub: "url" })).toBe("/api/v1/opml");
    expect(exportHref({ folder: 3, layout: "flat", rsshub: "route" })).toBe(
      "/api/v1/opml?folder=3&layout=flat&rsshub=route",
    );
  });
});

describe("OPML import preview", () => {
  const feed = (
    url: string,
    folder: number | null,
    status: OpmlPreviewFeed["status"] = "new",
  ): OpmlPreviewFeed => ({
    url,
    title: url.toUpperCase(),
    html_url: null,
    folder,
    status,
    reason: null,
  });
  const preview = {
    folders: [
      { id: 0, name: "Tech", parent: null },
      { id: 1, name: "Deep", parent: 0 },
      { id: 2, name: "News", parent: null },
    ],
    feeds: [
      feed("a", 0),
      feed("b", 1),
      feed("old", 1, "subscribed"),
      feed("c", 2),
      feed("a", 2, "duplicate"),
      feed("top", null),
      feed("bad", null, "invalid"),
    ],
  };
  const tree = importTree(preview);

  it("builds the folder tree", () => {
    expect(tree.folders.map((f) => f.name)).toEqual(["Tech", "News"]);
    expect(tree.folders[0]?.folders[0]?.name).toBe("Deep");
    expect(tree.feeds.map((f) => f.url)).toEqual(["top", "bad"]);
  });

  it("chooses whole folders, new feeds only", () => {
    const tech = tree.folders[0];
    if (!tech) throw new Error("no folder");
    expect(folderUrls(tech)).toEqual(["a", "b"]);
    expect(folderUrls(tree)).toEqual(["top", "a", "b", "c"]);
    let chosen = withUrls(new Set(), folderUrls(tech), true);
    expect(folderState(tech, chosen)).toBe("all");
    chosen = withUrls(chosen, ["b"], false);
    expect(folderState(tech, chosen)).toBe("some");
    expect(folderState(tech, new Set())).toBe("none");
  });

  it("filters by name or address", () => {
    expect(feedMatches({ url: "https://x.example", title: "Rust blog" }, "rust")).toBe(true);
    expect(feedMatches({ url: "https://x.example", title: null }, "rust")).toBe(false);
    expect(matchingUrls(preview, "a")).toEqual(["a"]);
    expect(matchingUrls(preview, "")).toEqual(["a", "b", "c", "top"]);
    const news = tree.folders[1];
    if (!news) throw new Error("no folder");
    expect(folderMatches(news, "news")).toBe(true);
    expect(folderMatches(news, "c")).toBe(true);
    expect(folderMatches(news, "zzz")).toBe(false);
  });
});

describe("OPML files", () => {
  const doc = (decl: string) =>
    `${decl}<opml version="2.0"><body><outline text="Café" xmlUrl="https://a.example/rss"/></body></opml>`;
  const latin1 = (text: string) => Uint8Array.from(text, (ch) => ch.charCodeAt(0));
  const utf16 = (text: string, le: boolean) => {
    const out = [le ? 0xff : 0xfe, le ? 0xfe : 0xff];
    for (const ch of text) {
      const u = ch.charCodeAt(0);
      out.push(...(le ? [u & 0xff, u >> 8] : [u >> 8, u & 0xff]));
    }
    return Uint8Array.from(out);
  };
  const utf8 = (text: string) => new TextEncoder().encode(text);

  it("are read in the encoding they declare", () => {
    const want = doc("");
    expect(opmlText(latin1(doc('<?xml version="1.0" encoding="ISO-8859-1"?>')))).toContain('text="Café"');
    expect(opmlText(latin1(doc("<?xml version='1.0' encoding='windows-1252'?>\n")))).toContain("Café");
    expect(opmlText(utf16(doc('<?xml version="1.0" encoding="UTF-16"?>'), true))).toContain(want);
    expect(opmlText(utf16(doc(""), false))).toBe(want);
  });

  it("are UTF-8 otherwise", () => {
    expect(opmlText(utf8(doc("")))).toBe(doc(""));
    expect(opmlText(Uint8Array.from([0xef, 0xbb, 0xbf, ...utf8(doc(""))]))).toBe(doc(""));
    // Wrong about UTF-16 (the declaration was read as ASCII), or unknown.
    for (const decl of [
      '<?xml version="1.0" encoding="UTF-16"?>',
      '<?xml version="1.0" encoding="klingon"?>',
    ]) {
      expect(opmlText(utf8(doc(decl)))).toBe(doc(decl));
    }
  });
});

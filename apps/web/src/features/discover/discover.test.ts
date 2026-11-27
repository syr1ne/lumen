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
  listFeedAddress,
  matchingUrls,
  type OpmlPreviewFeed,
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

describe("list addresses", () => {
  it("finds a public list's feed", () => {
    expect(listFeedAddress("https://r.example/l/abc")).toBe(
      "https://r.example/api/v1/public/lists/abc/feed.xml",
    );
    expect(listFeedAddress("https://r.example/api/v1/public/lists/abc/opml")).toBe(
      "https://r.example/api/v1/public/lists/abc/feed.xml",
    );
    expect(listFeedAddress("https://old.example/public/lists/7.opml")).toBe(
      "https://old.example/public/lists/7.rss",
    );
    expect(listFeedAddress("https://x.example/subs.opml")).toBeUndefined();
    expect(listFeedAddress("not a url")).toBeUndefined();
    expect(listFeedAddress("javascript:alert(1)//l/x")).toBeUndefined();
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

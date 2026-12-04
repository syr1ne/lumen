import { describe, expect, it } from "vitest";
import { isHiddenCell, toggleCell, visibleCells } from "../../lib/cells";
import { prepareHtml } from "../media/article";
import { folderPath } from "./Article";
import { entrySlides } from "./actions";
import {
  barPosition,
  cleanDomain,
  collectHeadings,
  currentHeading,
  fileName,
  findRanges,
  focusOwnsKey,
  hostOf,
  humanSize,
  markdownLink,
  matchOffsets,
  needsLinkWarning,
  passageLink,
  quoteMarkdown,
  stepMatch,
} from "./extras";
import { highlightCode, tokenize } from "./highlight";
import { wrapLines } from "./quoteCard";

const html = (s: string) => {
  const div = document.createElement("div");
  div.innerHTML = s;
  return div;
};

describe("table of contents", () => {
  it("collects h2/h3 with ids, skipping empty ones and cutting long ones", () => {
    const root = html(
      `<h1>Title</h1><h2>One</h2><p>x</p><h3> Two  <b>bold</b></h3><h2>  </h2><h4>no</h4><h2>${"x".repeat(200)}</h2>`,
    );
    const h = collectHeadings(root);
    expect(h.map((x) => [x.level, x.text.length > 100 ? "long" : x.text])).toEqual([
      [2, "One"],
      [3, "Two bold"],
      [2, "long"],
    ]);
    expect(h[2]?.text.length).toBe(120);
    expect(h[2]?.text.endsWith("…")).toBe(true);
    // Each heading can be jumped to by its id.
    for (const x of h) expect(root.querySelector(`#${x.id}`)?.textContent).toBeTruthy();
    expect(new Set(h.map((x) => x.id)).size).toBe(3);
  });

  it("keeps two articles' heading ids apart (quick look over the reader)", () => {
    const reader = html("<h2>One</h2><h2>Two</h2>");
    const look = html("<h2>Other</h2><h2>Again</h2>");
    document.body.append(reader, look);
    const a = collectHeadings(reader, "lumen-h-cl-1");
    const b = collectHeadings(look, "lumen-h-cl-2");
    expect(a.map((x) => x.id).some((id) => b.some((y) => y.id === id))).toBe(false);
    // The contents of each article jump within it.
    expect(document.getElementById(b[0]?.id ?? "")?.textContent).toBe("Other");
    reader.remove();
    look.remove();
  });

  it("knows which section the reader is in", () => {
    expect(currentHeading([], 50)).toBe(-1);
    expect(currentHeading([100, 400, 900], 50)).toBe(-1);
    expect(currentHeading([-300, 40, 900], 50)).toBe(1);
    expect(currentHeading([-900, -400, -10], 50)).toBe(2);
  });
});

describe("find in article", () => {
  it("matches case-insensitively, any whitespace, with regex characters taken literally", () => {
    expect(matchOffsets("Hello hello HELLO", "hello")).toEqual([
      [0, 5],
      [6, 11],
      [12, 17],
    ]);
    expect(matchOffsets("a+b  c a+b\nc", "a+b c")).toEqual([
      [0, 6],
      [7, 12],
    ]);
    expect(matchOffsets("text", "  ")).toEqual([]);
    expect(matchOffsets("Ünïcode ÜNÏCODE", "ünï")).toEqual([
      [0, 3],
      [8, 11],
    ]);
  });

  it("finds matches across elements as DOM ranges", () => {
    const root = html("<p>Hello from the <b>first</b> story.</p><p>Another first story</p>");
    const ranges = findRanges(root, "first story");
    expect(ranges.map((r) => r.toString())).toEqual(["first story", "first story"]);
    // The first one starts inside <b> and ends in the text after it.
    expect(ranges[0]?.startContainer.parentElement?.tagName).toBe("B");
    expect(ranges[0]?.endContainer.parentElement?.tagName).toBe("P");
    expect(findRanges(root, "missing")).toEqual([]);
    expect(findRanges(root, "story").length).toBe(2);
  });

  it("finds matches at node edges and across empty and many text nodes", () => {
    const root = html("<p>ab</p>");
    const p = root.firstChild as HTMLElement;
    p.append(document.createTextNode(""), "cd", document.createTextNode(""));
    for (let i = 0; i < 200; i++) p.append(document.createElement("i"), `w${i} `);
    const [bc] = findRanges(root, "bc");
    expect(bc?.toString()).toBe("bc");
    expect((bc?.startContainer as Text | undefined)?.data).toBe("ab");
    expect(bc?.startOffset).toBe(1);
    expect((bc?.endContainer as Text | undefined)?.data).toBe("cd");
    expect(bc?.endOffset).toBe(1);
    expect(findRanges(root, "abcd")[0]?.toString()).toBe("abcd");
    expect(findRanges(root, "w199")[0]?.toString()).toBe("w199");
    expect(findRanges(root, "w1").length).toBe(111);
  });

  it("steps through matches, wrapping around", () => {
    expect(stepMatch(-1, 0, 1)).toBe(-1);
    expect(stepMatch(-1, 3, 1)).toBe(0);
    expect(stepMatch(-1, 3, -1)).toBe(2);
    expect(stepMatch(2, 3, 1)).toBe(0);
    expect(stepMatch(0, 3, -1)).toBe(2);
  });
});

describe("external link warning", () => {
  const opts = { enabled: true, here: "lumen.example", trusted: ["trusted.org", "www.wiki.net"] };
  it("asks only for other sites when on", () => {
    expect(needsLinkWarning("https://news.example.com/a", opts)).toBe(true);
    expect(needsLinkWarning("https://news.example.com/a", { ...opts, enabled: false })).toBe(false);
    expect(needsLinkWarning("https://lumen.example/feed/1", opts)).toBe(false);
    expect(needsLinkWarning("mailto:a@b.c", opts)).toBe(false);
    expect(needsLinkWarning("not a url", opts)).toBe(false);
  });
  it("never asks for trusted sites or their subdomains", () => {
    expect(needsLinkWarning("https://trusted.org/x", opts)).toBe(false);
    expect(needsLinkWarning("https://blog.trusted.org/x", opts)).toBe(false);
    expect(needsLinkWarning("https://wiki.net/x", opts)).toBe(false);
    expect(needsLinkWarning("https://www.wiki.net/x", opts)).toBe(false);
    expect(needsLinkWarning("https://nottrusted.org/x", opts)).toBe(true);
    expect(needsLinkWarning("https://trusted.org.evil.com/x", opts)).toBe(true);
  });
  it("cleans domains people type or paste", () => {
    expect(cleanDomain(" Example.COM ")).toBe("example.com");
    expect(cleanDomain("https://www.example.com/path?q=1")).toBe("example.com");
    expect(cleanDomain("sub.example.co.uk")).toBe("sub.example.co.uk");
    expect(cleanDomain("")).toBeUndefined();
    expect(cleanDomain("not a domain")).toBeUndefined();
    expect(hostOf("https://www.Example.com/x")).toBe("example.com");
    expect(hostOf("nope")).toBeUndefined();
  });
});

describe("copying", () => {
  it("makes Markdown links, quotes and passage links", () => {
    expect(markdownLink("A [b] c", "https://x.test/a (b)")).toBe("[A \\[b\\] c](https://x.test/a%20%28b%29)");
    expect(quoteMarkdown("one\ntwo", "Title", "https://x.test")).toBe(
      "> one\n> two\n\n— [Title](https://x.test)",
    );
    expect(quoteMarkdown("one", "Title")).toBe("> one\n\n— Title");
    expect(passageLink("https://x.test/a#top", "  short-text, here ")).toBe(
      "https://x.test/a#:~:text=short%2Dtext%2C%20here",
    );
    const long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen";
    expect(passageLink("https://x.test/a", long)).toBe(
      "https://x.test/a#:~:text=one%20two%20three%20four,twelve%20thirteen%20fourteen%20fifteen",
    );
  });
});

describe("selection toolbar placement", () => {
  const container = { top: 100, left: 50, width: 600, height: 2000 };
  const bar = { width: 200, height: 40 };
  it("sits centred above the selection, inside the container", () => {
    const sel = { top: 400, left: 300, width: 100, height: 20 };
    expect(barPosition(sel, container, bar, { visibleTop: 60 })).toEqual({
      top: 400 - 8 - 40 - 100,
      left: 300 + 50 - 50 - 100,
      below: false,
    });
  });
  it("clamps at the container's edges", () => {
    expect(
      barPosition({ top: 400, left: 40, width: 10, height: 20 }, container, bar, { visibleTop: 0 }).left,
    ).toBe(0);
    expect(
      barPosition({ top: 400, left: 640, width: 10, height: 20 }, container, bar, { visibleTop: 0 }).left,
    ).toBe(400);
  });
  it("goes below when there's no room above, or on touch screens", () => {
    const sel = { top: 120, left: 300, width: 100, height: 20 };
    expect(barPosition(sel, container, bar, { visibleTop: 100 })).toMatchObject({
      top: 120 + 20 + 8 - 100,
      below: true,
    });
    expect(barPosition({ ...sel, top: 600 }, container, bar, { visibleTop: 100, below: true }).below).toBe(
      true,
    );
  });
});

describe("attachments", () => {
  it("names files and sizes", () => {
    expect(fileName("https://x.test/a/episode%201.mp3?token=1")).toBe("episode 1.mp3");
    expect(fileName("https://x.test/")).toBeUndefined();
    expect(fileName("https://x.test/a/bad%E0%A4%A.pdf")).toBe("bad%E0%A4%A.pdf");
    expect(humanSize(512)).toBe("512 B");
    expect(humanSize(13_400)).toBe("13 KB");
    expect(humanSize(4_200_000)).toBe("4.2 MB");
    expect(humanSize(1_250_000_000)).toBe("1.25 GB");
  });
});

describe("code colouring", () => {
  it("colours comments, strings, numbers, keywords and calls", () => {
    const toks = tokenize('let x = "a<b"; // done\nfoo(42)', false);
    const kinds = toks.filter((t) => typeof t !== "string");
    expect(kinds).toEqual([
      { kind: "k", text: "let" },
      { kind: "s", text: '"a<b"' },
      { kind: "c", text: "// done" },
      { kind: "f", text: "foo" },
      { kind: "n", text: "42" },
    ]);
    expect(tokenize("# note\nx = 1", true)[0]).toEqual({ kind: "c", text: "# note" });
    // Text is kept whole.
    expect(
      tokenize("a1 = b /* c */ 'd'", false)
        .map((t) => (typeof t === "string" ? t : t.text))
        .join(""),
    ).toBe("a1 = b /* c */ 'd'");
  });

  it("colours plain blocks once, as text (no HTML is parsed)", () => {
    const root = html(
      '<pre><code class="language-python"># hi\nprint("&lt;b&gt;")</code></pre><pre><code>x <a href="#">y</a></code></pre>',
    );
    highlightCode(root);
    highlightCode(root);
    const [py, linked] = root.querySelectorAll("pre");
    expect(py?.querySelector(".tok-c")?.textContent).toBe("# hi");
    expect(py?.querySelector(".tok-s")?.textContent).toBe('"<b>"');
    expect(py?.querySelector("b")).toBeNull();
    expect(py?.querySelectorAll("[data-hl]").length).toBe(0);
    expect(py?.hasAttribute("data-hl")).toBe(true);
    // Blocks with their own markup are left alone.
    expect(linked?.querySelector("span")).toBeNull();
  });
});

describe("reader helpers", () => {
  it("drops the feed's inline styles when asked", () => {
    expect(prepareHtml('<p style="color: red">x</p>')).toContain("style=");
    expect(prepareHtml('<p style="color: red">x</p>', { inlineStyles: false })).not.toContain("style=");
  });

  it("boxes a feed's tables so a wide one scrolls on its own, not the whole reader", () => {
    const box = document.createElement("div");
    box.innerHTML = prepareHtml(
      "<table><tr><td><table><tr><td>inner</td></tr></table></td></tr></table><p>after</p>",
    );
    const outer = box.querySelector("table");
    expect(outer?.parentElement?.className).toBe("table-scroll");
    // A table inside a table isn't boxed again.
    expect(box.querySelectorAll(".table-scroll")).toHaveLength(1);
    expect(box.textContent).toBe("innerafter");
    // Rendered again (a re-render of prepared HTML): still one box.
    box.innerHTML = prepareHtml(box.innerHTML);
    expect(box.querySelectorAll(".table-scroll")).toHaveLength(1);
  });

  it("loads a card's pictures as thumbnails, keeping the original for the lightbox", () => {
    const url = "https://cdn.example/a.jpg";
    const box = document.createElement("div");
    box.innerHTML = prepareHtml(`<p><img src="${url}" srcset="${url} 2x"></p>`, { thumbWidth: 300 });
    const img = box.querySelector("img");
    expect(img?.getAttribute("src")).toMatch(/^\/api\/v1\/proxy\/image\?url=.*&w=\d+$/);
    expect(img?.dataset.src).toBe(url);
    expect(img?.dataset.thumbOf).toBe(url);
    expect(img?.hasAttribute("srcset")).toBe(false);
    expect(img?.getAttribute("decoding")).toBe("async");
    // Without a width (the reader): the picture itself.
    box.innerHTML = prepareHtml(`<img src="${url}">`);
    expect(box.querySelector("img")?.getAttribute("src")).toBe(url);
  });

  it("builds the folder path, outermost first, without looping", () => {
    const folders = [
      { id: 1, name: "Tech", parent_id: null },
      { id: 2, name: "Rust", parent_id: 1 },
      { id: 3, name: "Loop", parent_id: 4 },
      { id: 4, name: "Back", parent_id: 3 },
    ];
    expect(folderPath(folders, 2).map((f) => f.name)).toEqual(["Tech", "Rust"]);
    expect(folderPath(folders, null)).toEqual([]);
    expect(folderPath(folders, 3).map((f) => f.name)).toEqual(["Back", "Loop"]);
  });

  it("merges an entry's media pictures into its gallery without repeats", () => {
    const body = html('<img src="https://x.test/a.png"><img src="https://x.test/a.png">');
    body.dataset.entryId = "7";
    const entry = {
      id: 7,
      title: "T",
      media: [
        { kind: "image", url: "https://x.test/a.png" },
        { kind: "image", url: "https://x.test/b.png" },
      ],
    } as never;
    expect(entrySlides(body, entry).map((s) => s.src)).toEqual([
      "https://x.test/a.png",
      "https://x.test/b.png",
    ]);
    expect(entrySlides(undefined, entry).length).toBe(2);
  });

  it("wraps quote cards", () => {
    const lines = wrapLines("aa bb cc dd", 5, (s) => s.length);
    expect(lines).toEqual(["aa bb", "cc dd"]);
    expect(wrapLines("a b c d e", 1, (s) => s.length, 3)).toEqual(["a", "b", "c…"]);
  });
});

describe("toolbar cells hidden by default", () => {
  const all = ["a", "b", "c"];
  it("hides them until shown, and remembers both choices", () => {
    const none = { order: [], hidden: [] };
    expect(visibleCells(all, none, undefined, ["b"])).toEqual(["a", "c"]);
    const shown = toggleCell(none, "b", true, ["b"]);
    expect(shown.shown).toEqual(["b"]);
    expect(visibleCells(all, shown, undefined, ["b"])).toEqual(all);
    const hidden = toggleCell(shown, "b", false, ["b"]);
    expect(isHiddenCell(hidden, "b", ["b"])).toBe(true);
    expect(hidden.shown).toBeUndefined();
    // Ordinary cells don't collect a `shown` list.
    expect(toggleCell(toggleCell(none, "a", false), "a", true, ["b"])).toEqual(none);
  });
});

describe("focusOwnsKey", () => {
  it("leaves media controls and text fields their keys, and Space / Enter to buttons", () => {
    const root = html(
      '<video></video><input><button>b</button><a href="https://x.example">a</a><div tabindex="-1">d</div>',
    );
    const [video, input, button, link, div] = [...root.children];
    expect(focusOwnsKey(video ?? null, "ArrowRight")).toBe(true);
    expect(focusOwnsKey(input ?? null, "j")).toBe(true);
    expect(focusOwnsKey(button ?? null, " ")).toBe(true);
    expect(focusOwnsKey(link ?? null, "Enter")).toBe(true);
    expect(focusOwnsKey(button ?? null, "ArrowRight")).toBe(false);
    expect(focusOwnsKey(div ?? null, " ")).toBe(false);
    expect(focusOwnsKey(null, " ")).toBe(false);
  });
});

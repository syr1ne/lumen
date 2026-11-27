import { describe, expect, it } from "vitest";
import { anchorFromRange, indexText, locate, markAll, marksOf, type Placed, unmarkAll } from "./anchor";

const html = (s: string) => {
  const div = document.createElement("div");
  div.innerHTML = s;
  document.body.append(div);
  return div;
};

/** A range over the `n`th occurrence of `needle` in `root`'s raw text. */
function select(root: Element, needle: string, n = 0): Range {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  for (let t = walker.nextNode(); t; t = walker.nextNode()) nodes.push(t as Text);
  const raw = nodes.map((t) => t.data).join("");
  let at = -1;
  for (let i = 0; i <= n; i++) at = raw.indexOf(needle, at + 1);
  if (at < 0) throw new Error(`no ${needle}`);
  const point = (pos: number): [Text, number] => {
    let acc = 0;
    for (const t of nodes) {
      if (pos <= acc + t.length) return [t, pos - acc];
      acc += t.length;
    }
    throw new Error("past the end");
  };
  const range = document.createRange();
  range.setStart(...point(at));
  range.setEnd(...point(at + needle.length));
  return range;
}

/** Anchors a selection, as the reader does when highlighting. */
function capture(root: Element, needle: string, n = 0) {
  const anchor = anchorFromRange(indexText(root), select(root, needle, n));
  if (!anchor) throw new Error("no anchor");
  return { ...anchor, start_offset: anchor.start, end_offset: anchor.end };
}

const marked = (root: Element, id: number) =>
  marksOf(root, id)
    .map((m) => m.textContent)
    .join("");

describe("anchoring", () => {
  it("collapses whitespace and keeps context", () => {
    const root = html("<p>The   cat\n sat.</p>\n\n<p>The cat <b>ran</b> away.</p>");
    const index = indexText(root);
    expect(index.text).toBe("The cat sat. The cat ran away.");
    const a = capture(root, "cat ran", 0);
    expect(a.quote).toBe("cat ran");
    expect(a.prefix.endsWith("sat. The ")).toBe(true);
    expect(a.suffix).toBe(" away.");
    expect(index.text.slice(a.start, a.end)).toBe("cat ran");
  });

  it("trims spaces at the selection's edges", () => {
    const root = html("<p>alpha beta gamma</p>");
    const a = capture(root, " beta ");
    expect(a.quote).toBe("beta");
    expect(a.start).toBe(6);
  });

  it("anchors selections that start or end at element boundaries", () => {
    const root = html("<p>one</p><p>two <em>three</em></p>");
    const range = document.createRange();
    const p2 = root.children[1] as Element;
    range.setStart(p2, 0);
    range.setEnd(p2, p2.childNodes.length);
    const a = anchorFromRange(indexText(root), range);
    expect(a?.quote).toBe("two three");
  });

  it("picks the occurrence whose context matches", () => {
    const text = "the cat sat. The cat ran.";
    expect(locate(text, { quote: "cat", prefix: "The ", suffix: " ran", start_offset: 0 }, false)).toEqual({
      start: 17,
      end: 20,
      approximate: false,
    });
    // Same text: the stored offset wins at once.
    expect(locate(text, { quote: "cat", prefix: "", suffix: "", start_offset: 4 }, true)?.start).toBe(4);
    expect(locate(text, { quote: "dog", prefix: "", suffix: "", start_offset: 0 }, false)).toBeUndefined();
  });

  it("finds a passage again after the text around it changed", () => {
    const before = html("<p>Intro.</p><p>The <i>quick</i> brown fox jumps over the lazy dog.</p>");
    const h = capture(before, "brown fox jumps");
    // A paragraph added above, different markup and spacing.
    const after = html(
      "<p>Breaking: an update.</p><p>Intro.</p>\n<p>The quick   brown fox <a href='#'>jumps</a> over the lazy dog.</p>",
    );
    const text = indexText(after).text;
    const found = locate(text, h, true);
    expect(found && text.slice(found.start, found.end)).toBe("brown fox jumps");
    expect(found?.approximate).toBe(false);
  });

  it("finds an edited passage by its context", () => {
    const before = html(
      "<p>Some opening words here. The results were very good indeed, said the author of the study.</p>",
    );
    const h = capture(before, "The results were very good indeed");
    const after = html(
      "<p>Some opening words here. The results were extremely good indeed, said the author of the study.</p>",
    );
    const text = indexText(after).text;
    const found = locate(text, h, true);
    expect(found?.approximate).toBe(true);
    expect(found && text.slice(found.start, found.end)).toBe("The results were extremely good indeed");
    // Too little context to trust: not found.
    expect(locate(text, { ...h, prefix: "re. ", suffix: ", said" }, true)).toBeUndefined();
  });

  it("finds feed-text highlights in the full text", () => {
    const feed = html("<p>A summary sentence that matters.</p>");
    const h = capture(feed, "sentence that matters");
    const full = html(
      "<h1>Title</h1><p>Lots of text first.</p><p>A summary sentence that matters.</p><p>More.</p>",
    );
    const text = indexText(full).text;
    const found = locate(text, h, false);
    expect(found && text.slice(found.start, found.end)).toBe("sentence that matters");
  });
});

describe("marking", () => {
  it("wraps passages across elements without breaking markup", () => {
    const root = html("<p>Hello <b>bold world</b> and <a href='#'>link</a> end.</p>");
    const h = capture(root, "world and link");
    markAll(indexText(root), [{ id: 1, start: h.start, end: h.end, color: "green" }]);
    expect(marked(root, 1)).toBe("world and link");
    expect(root.querySelector("b")?.textContent).toBe("bold world");
    expect(root.querySelector("a")?.textContent).toBe("link");
    expect(root.querySelector("b mark.hl")?.getAttribute("data-color")).toBe("green");
    expect(root.textContent).toBe("Hello bold world and link end.");
    unmarkAll(root);
    expect(root.querySelectorAll("mark").length).toBe(0);
    expect(root.innerHTML).toBe('<p>Hello <b>bold world</b> and <a href="#">link</a> end.</p>');
  });

  it("splits overlapping highlights and shows the innermost", () => {
    const root = html("<p>one two three four five</p>");
    const text = indexText(root).text;
    const at = (s: string) => text.indexOf(s);
    const placed: Placed[] = [
      { id: 1, start: at("two"), end: at("four") + 4, color: "yellow" },
      { id: 2, start: at("three"), end: at("five") + 4, color: "blue" },
      { id: 3, start: at("three"), end: at("three") + 5, color: "pink" },
    ];
    markAll(indexText(root), placed);
    expect(marked(root, 1)).toBe("two three four");
    expect(marked(root, 2)).toBe("three four five");
    const three = [...root.querySelectorAll<HTMLElement>("mark.hl")].find((m) => m.textContent === "three");
    expect(three?.dataset.hl).toBe("3");
    expect(three?.dataset.hls?.split(" ").sort()).toEqual(["1", "2", "3"]);
    expect(three?.hasAttribute("data-overlap")).toBe(true);
    expect(root.textContent).toBe("one two three four five");
  });

  it("leaves layout whitespace in lists and tables alone", () => {
    const root = html("<ul>\n<li>first item</li>\n<li>second item</li>\n</ul>");
    const h = capture(root, "item\nsecond");
    expect(h.quote).toBe("item second");
    markAll(indexText(root), [{ id: 7, start: h.start, end: h.end, color: "yellow" }]);
    for (const m of root.querySelectorAll("mark")) expect(m.parentElement?.tagName).toBe("LI");
    expect(marked(root, 7)).toBe("itemsecond");
  });

  it("re-marks after the body is rendered again", () => {
    const source = "<p>Keep this passage marked.</p>";
    const root = html(source);
    const h = capture(root, "passage");
    markAll(indexText(root), [{ id: 4, start: h.start, end: h.end, color: "yellow" }]);
    root.innerHTML = source;
    expect(root.querySelector("mark")).toBeNull();
    const index = indexText(root);
    const found = locate(index.text, h, true);
    if (!found) throw new Error("lost");
    markAll(index, [{ id: 4, start: found.start, end: found.end, color: "yellow" }]);
    expect(marked(root, 4)).toBe("passage");
  });

  it("marks many highlights in a long article quickly", () => {
    const paras = Array.from(
      { length: 2000 },
      (_, i) => `<p>Paragraph ${i} has <em>some</em> words and a phrase number ${i} to find.</p>`,
    );
    const root = html(paras.join("\n"));
    const index = indexText(root);
    const anchors = Array.from({ length: 500 }, (_, k) => {
      const i = k * 4;
      const quote = `phrase number ${i} to`;
      const start = index.text.indexOf(quote);
      return {
        id: k + 1,
        quote,
        prefix: index.text.slice(start - 20, start),
        suffix: index.text.slice(start + quote.length, start + quote.length + 20),
        // Stale offsets (the text above changed): every one is searched.
        start_offset: start + 7,
      };
    });
    const t0 = performance.now();
    const fresh = indexText(root);
    const placed: Placed[] = [];
    for (const a of anchors) {
      const found = locate(fresh.text, a, true);
      if (found) placed.push({ id: a.id, start: found.start, end: found.end, color: "yellow" });
    }
    markAll(fresh, placed);
    const elapsed = performance.now() - t0;
    expect(placed.length).toBe(500);
    expect(marked(root, 500)).toBe("phrase number 1996 to");
    expect(root.querySelectorAll("mark.hl").length).toBe(500);
    // Generous for slow CI machines; legacy took seconds at this size.
    expect(elapsed).toBeLessThan(1500);
  });
});

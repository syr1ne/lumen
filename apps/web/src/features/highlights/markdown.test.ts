import { describe, expect, it } from "vitest";
import { allMarkdown, entryMarkdown } from "./markdown";

const h = (entry_id: number, quote: string, start_offset: number, note = "") => ({
  entry_id,
  quote,
  note,
  start_offset,
});

describe("highlights as Markdown", () => {
  it("lists one entry's passages in reading order with their notes", () => {
    const md = entryMarkdown(
      { title: "A [great] story", url: "https://example.com/a (1)", feedTitle: "The Feed" },
      [h(1, "second", 50, "  why it matters  "), h(1, "first", 3)],
      "Untitled",
    );
    expect(md).toBe(
      "# [A \\[great\\] story](https://example.com/a%20%281%29)\n\n*The Feed*\n\n> first\n\n> second\n\nwhy it matters\n",
    );
    expect(entryMarkdown({}, [h(1, "x", 0)], "Untitled")).toBe("# Untitled\n\n> x\n");
  });

  it("groups many entries under one title", () => {
    const md = allMarkdown(
      "Highlights",
      [
        { ...h(2, "newest", 9), entry_title: "Two", entry_url: null, feed_title: "F" },
        { ...h(1, "old", 1), entry_title: "One", entry_url: "https://one.example/", feed_title: "G" },
        { ...h(2, "earlier in two", 2), entry_title: "Two", entry_url: null, feed_title: "F" },
      ],
      "Untitled",
    );
    expect(md).toBe(
      "# Highlights\n\n## Two\n\n*F*\n\n> earlier in two\n\n> newest\n\n## [One](https://one.example/)\n\n*G*\n\n> old\n",
    );
  });

  it("leaves out links that aren't web or mail addresses", () => {
    const md = entryMarkdown({ title: "Bad", url: "javascript:alert(1)" }, [h(1, "x", 0)], "Untitled");
    expect(md).toBe("# Bad\n\n> x\n");
  });
});

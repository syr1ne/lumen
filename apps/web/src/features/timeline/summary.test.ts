import { describe, expect, it } from "vitest";
import { rowSummary } from "./summary";

describe("rowSummary", () => {
  it("turns a Hacker News summary into its site and counts", () => {
    expect(
      rowSummary(
        "Article URL: https://www.adventofcode.com/2026 Comments URL: https://news.ycombinator.com/item?id=50714945 Points: 35 # Comments: 4",
      ),
    ).toBe("adventofcode.com · 35 points · 4 comments");
  });
  it("copes with missing counts", () => {
    expect(
      rowSummary("Article URL: https://example.com/a Comments URL: https://news.ycombinator.com/item?id=1"),
    ).toBe("example.com");
  });
  it("leaves other summaries alone", () => {
    expect(rowSummary("Last month, Tesla unveiled its Roadster.")).toBe(
      "Last month, Tesla unveiled its Roadster.",
    );
    expect(rowSummary("Article URL: in the middle of a sentence")).toBe(
      "Article URL: in the middle of a sentence",
    );
  });
});

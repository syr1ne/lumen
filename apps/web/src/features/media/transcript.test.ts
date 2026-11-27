import { describe, expect, it } from "vitest";
import { cueAt, searchCues, speakerTurns, transcriptText } from "./Transcript";

const cues = [
  { start: 1, end: 4, text: "Welcome to the show.", speaker: "Ana" },
  { start: 5, end: 9, text: "Glad to be here.", speaker: "Ben" },
  { start: 10, end: 12, text: "Thanks for coming.", speaker: "Ben" },
  { start: 13, end: 15, text: "Let's begin.", speaker: null },
];

describe("transcript", () => {
  it("finds the line being spoken, a little early", () => {
    expect(cueAt(cues, 0)).toBe(-1);
    expect(cueAt(cues, 0.8)).toBe(0);
    expect(cueAt(cues, 4.8)).toBe(1);
    expect(cueAt(cues, 11)).toBe(2);
    expect(cueAt(cues, 999)).toBe(3);
    expect(cueAt([], 3)).toBe(-1);
  });

  it("names the speaker once per turn", () => {
    expect(speakerTurns(cues)).toEqual(["Ana", "Ben", undefined, undefined]);
  });

  it("searches every word, in text and speaker", () => {
    expect(searchCues(cues, "ben glad")).toEqual([1]);
    expect(searchCues(cues, "THE")).toEqual([0]);
    expect(searchCues(cues, "  ")).toEqual([]);
  });

  it("copies as plain text with times", () => {
    expect(transcriptText(cues.slice(0, 3))).toBe(
      "[0:01] Ana: Welcome to the show.\n[0:05] Ben: Glad to be here.\n[0:10] Thanks for coming.",
    );
  });
});

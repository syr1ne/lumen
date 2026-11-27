import { describe, expect, it } from "vitest";
import { crashDetails, diagnostics } from "./about";

describe("diagnostics", () => {
  it("lists the versions and the device", () => {
    const text = diagnostics({ web: "0.1.0", server: "0.2.0", language: "ja" });
    expect(text).toContain("Lumen web 0.1.0");
    expect(text).toContain("Lumen server 0.2.0");
    expect(text).toContain("Desktop app no");
    expect(text).toContain("Language ja");
    expect(text).toMatch(/Screen \d+x\d+/);
  });
  it("says when the server version isn't known", () => {
    expect(diagnostics({ web: "1", language: "en" })).toContain("Lumen server ?");
  });
});

describe("crashDetails", () => {
  it("keeps the stack once", () => {
    const err = new TypeError("x is undefined");
    err.stack = "TypeError: x is undefined\n    at f (app.js:1:2)";
    const text = crashDetails(err, "Lumen web 1", "/feed/3");
    expect(text.match(/x is undefined/g)).toHaveLength(1);
    expect(text).toContain("at f (app.js:1:2)");
    expect(text).toContain("Page /feed/3");
    expect(text.endsWith("Lumen web 1")).toBe(true);
  });
  it("adds the message to stacks that leave it out", () => {
    const err = new Error("boom");
    err.stack = "f@app.js:1:2";
    expect(crashDetails(err, "", "/")).toMatch(/^Error: boom\nf@app\.js/);
  });
  it("prints anything thrown", () => {
    expect(crashDetails("plain", "", "/")).toMatch(/^plain/);
  });
});

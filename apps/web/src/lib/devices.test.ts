import { describe, expect, it } from "vitest";
import { deviceLabel, parseUserAgent } from "./devices";

const UA = {
  chromeMac:
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  safariMac:
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
  firefoxWin: "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
  edgeWin:
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
  safariIphone:
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1",
  chromeIphone:
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0 Mobile/15E148 Safari/604.1",
  chromeAndroid:
    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
  firefoxLinux: "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
  operaWin:
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 OPR/115.0.0.0",
  chromebook:
    "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
};

describe("user agents", () => {
  it("names the browser and system", () => {
    expect(parseUserAgent(UA.chromeMac)).toEqual({ browser: "Chrome", os: "macOS" });
    expect(parseUserAgent(UA.safariMac)).toEqual({ browser: "Safari", os: "macOS" });
    expect(parseUserAgent(UA.firefoxWin)).toEqual({ browser: "Firefox", os: "Windows" });
    expect(parseUserAgent(UA.edgeWin)).toEqual({ browser: "Edge", os: "Windows" });
    expect(parseUserAgent(UA.safariIphone)).toEqual({ browser: "Safari", os: "iOS" });
    expect(parseUserAgent(UA.chromeIphone)).toEqual({ browser: "Chrome", os: "iOS" });
    expect(parseUserAgent(UA.chromeAndroid)).toEqual({ browser: "Chrome", os: "Android" });
    expect(parseUserAgent(UA.firefoxLinux)).toEqual({ browser: "Firefox", os: "Linux" });
    expect(parseUserAgent(UA.operaWin)).toEqual({ browser: "Opera", os: "Windows" });
    expect(parseUserAgent(UA.chromebook)).toEqual({ browser: "Chrome", os: "ChromeOS" });
  });

  it("copes with unknown or missing agents", () => {
    expect(parseUserAgent(null)).toEqual({});
    expect(parseUserAgent("curl/8.4.0")).toEqual({});
    expect(parseUserAgent("Lumen-Desktop/0.1.0")).toEqual({});
  });

  it("labels sessions", () => {
    expect(deviceLabel({ kind: "browser", name: "", user_agent: UA.chromeMac })).toBe("Chrome on macOS");
    expect(deviceLabel({ kind: "browser", name: "", user_agent: "curl/8" })).toBe("Web browser");
    expect(
      deviceLabel({ kind: "device", name: "Lumen desktop (Windows)", user_agent: "Lumen-Desktop/0.1.0" }),
    ).toBe("Lumen for Windows");
    expect(deviceLabel({ kind: "device", name: "Pixel", user_agent: null })).toBe("Pixel");
    expect(deviceLabel({ kind: "token", name: "Backup script" })).toBe("Backup script");
  });
});

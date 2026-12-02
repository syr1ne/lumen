import { clearMocks, mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { setShellImageKey, setShellServer } from "../../api/transport";
import { escapeHtml, safeUrl, textParagraph } from "../../lib/html";
import { setProxyImages, setThumbsViaServer } from "../../lib/prefs";
import { articleSlides, prepareHtml } from "./article";
import {
  audioOf,
  bodyHasVideo,
  clock,
  columnSrc,
  embedUrl,
  galleryTileWidth,
  hasTranscript,
  hasVideoOrGif,
  imageSrc,
  installImageFallback,
  isDirectVideo,
  isPendingThumb,
  isShort,
  lowThumbSrc,
  PENDING_RETRY_MS,
  PENDING_TRIES,
  previewSrc,
  proxiedSrc,
  proxyBase,
  readerGallery,
  readingColumnWidth,
  retryWithoutThumb,
  serverYoutubeEmbed,
  snapWidth,
  thumbnailOf,
  thumbSrc,
  videoDurationOf,
  videoOf,
  viewSrc,
  viewWidth,
  youtubeId,
  youtubeStart,
} from "./media";

describe("youtubeId", () => {
  it("reads every address form", () => {
    expect(youtubeId("https://www.youtube.com/watch?v=dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
    expect(youtubeId("https://youtu.be/dQw4w9WgXcQ?t=3")).toBe("dQw4w9WgXcQ");
    expect(youtubeId("https://www.youtube.com/shorts/abcDEF12345")).toBe("abcDEF12345");
    expect(youtubeId("https://m.youtube.com/embed/abcDEF12345")).toBe("abcDEF12345");
  });
  it("refuses other sites and odd ids", () => {
    expect(youtubeId("https://evil.example/watch?v=dQw4w9WgXcQ")).toBeUndefined();
    expect(youtubeId("https://youtube.com/watch?v=<script>")).toBeUndefined();
    expect(youtubeId("not a url")).toBeUndefined();
    expect(youtubeId(null)).toBeUndefined();
  });
});

describe("media helpers", () => {
  const entry = (url: string | null, media: unknown[], attachments: unknown[] = []) =>
    ({ url, media, attachments }) as unknown as Parameters<typeof videoOf>[0] & { attachments: unknown };

  it("plays YouTube through the privacy-enhanced embed and files natively", () => {
    expect(videoOf(entry("https://youtu.be/dQw4w9WgXcQ", []))).toEqual({
      embed: "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
    });
    expect(videoOf(entry(null, [{ kind: "video", url: "https://cdn.example/a.mp4" }]))).toMatchObject({
      src: "https://cdn.example/a.mp4",
    });
    expect(videoOf(entry("https://blog.example/post", []))).toBeUndefined();
  });

  it("finds shorts, thumbnails, audio and transcripts", () => {
    expect(isShort({ url: "https://www.youtube.com/shorts/abcDEF12345" })).toBe(true);
    expect(isShort({ url: "https://www.youtube.com/watch?v=abcDEF12345" })).toBe(false);
    expect(thumbnailOf({ media: [{ kind: "image", url: "https://x/a.png" }] } as never)).toBe(
      "https://x/a.png",
    );
    expect(
      audioOf({
        media: [],
        attachments: [{ url: "https://x/e.mp3", mime: "audio/mpeg", duration_secs: 60 }],
      }),
    ).toEqual({
      url: "https://x/e.mp3",
      duration: 60,
    });
    expect(hasTranscript({ attachments: [{ url: "https://x/t.vtt", rel: "transcript" }] })).toBe(true);
    expect(hasTranscript({ attachments: "garbage" })).toBe(false);
  });

  it("formats times and leaves non-web images alone", () => {
    expect(clock(65)).toBe("1:05");
    expect(clock(3723)).toBe("1:02:03");
    expect(imageSrc("data:image/png;base64,AAAA")).toBe("data:image/png;base64,AAAA");
  });

  it("escapes text placed next to sanitised HTML", () => {
    expect(escapeHtml(`<img src=x onerror="a()">&'`)).toBe(
      "&#60;img src=x onerror=&#34;a()&#34;&#62;&#38;&#39;",
    );
    expect(textParagraph("a < b")).toBe("<p>a &#60; b</p>");
  });
});

describe("thumbnails through the server", () => {
  it("snaps widths up to the sizes the server makes", () => {
    expect(snapWidth(0)).toBe(160);
    expect(snapWidth(160)).toBe(160);
    expect(snapWidth(161)).toBe(320);
    expect(snapWidth(400)).toBe(480);
    expect(snapWidth(1281)).toBe(1280);
    expect(snapWidth(10_000)).toBe(1280);
  });

  it("asks for the column's width in device pixels, unless turned off", () => {
    const dpr = globalThis.devicePixelRatio;
    try {
      Object.defineProperty(globalThis, "devicePixelRatio", { value: 2, configurable: true });
      const url = "https://cdn.example/p/a b.jpg?x=1&w=9";
      expect(thumbSrc(url, 200)).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(url)}&w=480`);
      expect(thumbSrc(url, 36)).toContain("&w=160");
      // Not a web address: as it is.
      expect(thumbSrc("data:image/png;base64,AAAA", 200)).toBe("data:image/png;base64,AAAA");
      setThumbsViaServer(false);
      expect(thumbSrc(url, 200)).toBe(url);
      setProxyImages(true);
      expect(thumbSrc(url, 200)).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(url)}`);
    } finally {
      setThumbsViaServer(true);
      setProxyImages(false);
      Object.defineProperty(globalThis, "devicePixelRatio", { value: dpr, configurable: true });
    }
  });

  it("asks for a low-resolution copy first, whatever the column", () => {
    const url = "https://cdn.example/a.jpg";
    expect(lowThumbSrc(url)).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(url)}&w=160`);
    expect(lowThumbSrc("data:image/png;base64,AAAA")).toBe("data:image/png;base64,AAAA");
    try {
      setThumbsViaServer(false);
      expect(lowThumbSrc(url)).toBe(thumbSrc(url, 200));
    } finally {
      setThumbsViaServer(true);
    }
  });

  it("shows the lightbox a screen-sized copy, unless turned off", () => {
    expect(viewWidth(0)).toBe(1280);
    expect(viewWidth(1280)).toBe(1280);
    expect(viewWidth(1281)).toBe(1920);
    expect(viewWidth(2800)).toBe(3840);
    expect(viewWidth(10_000)).toBe(3840);
    const dpr = globalThis.devicePixelRatio;
    const width = globalThis.innerWidth;
    try {
      // 1400 CSS pixels at 2x: 2800 device pixels, the 3840 copy.
      Object.defineProperty(globalThis, "devicePixelRatio", { value: 2, configurable: true });
      Object.defineProperty(globalThis, "innerWidth", { value: 1400, configurable: true });
      const url = "https://www.nasa.gov/wp-content/uploads/2026/11/iss075e0274930orig.jpg";
      expect(viewSrc(url)).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(url)}&w=3840`);
      // A phone: 390 at 3x.
      Object.defineProperty(globalThis, "devicePixelRatio", { value: 3, configurable: true });
      Object.defineProperty(globalThis, "innerWidth", { value: 390, configurable: true });
      expect(viewSrc(url)).toContain("&w=1280");
      expect(viewSrc(url, 1920)).toContain("&w=1920");
      expect(viewSrc("data:image/png;base64,AAAA")).toBe("data:image/png;base64,AAAA");
      // Without server thumbnails: the original, as before.
      setThumbsViaServer(false);
      expect(viewSrc(url)).toBe(url);
      setProxyImages(true);
      expect(viewSrc(url)).toBe(`/api/v1/proxy/image?url=${encodeURIComponent(url)}`);
    } finally {
      setThumbsViaServer(true);
      setProxyImages(false);
      Object.defineProperty(globalThis, "devicePixelRatio", { value: dpr, configurable: true });
      Object.defineProperty(globalThis, "innerWidth", { value: width, configurable: true });
    }
  });

  it("previews a picture with the feed's preview, else the grid's low copy", () => {
    const src = "https://cdn.example/a.jpg";
    expect(previewSrc({ src, preview: "https://cdn.example/a_s.jpg" })).toBe("https://cdn.example/a_s.jpg");
    expect(previewSrc({ src })).toBe(lowThumbSrc(src));
    expect(previewSrc({ src: "data:image/png;base64,AAAA" })).toBeUndefined();
    try {
      // Never the original as its own preview.
      setThumbsViaServer(false);
      expect(previewSrc({ src })).toBeUndefined();
    } finally {
      setThumbsViaServer(true);
    }
  });

  it("falls back to the picture itself once when a thumbnail fails", () => {
    const img = document.createElement("img");
    img.src = thumbSrc("https://cdn.example/a.jpg", 200);
    expect(retryWithoutThumb(img, "https://cdn.example/a.jpg")).toBe(true);
    expect(img.getAttribute("src")).toBe("https://cdn.example/a.jpg");
    expect(retryWithoutThumb(img, "https://cdn.example/a.jpg")).toBe(false);
  });
});

describe("pictures in the reading column (lu-x7j)", () => {
  const url = "https://cdn.example/big.jpg";
  const copy = (w: number) => `/api/v1/proxy/image?url=${encodeURIComponent(url)}&w=${w}`;
  const withRatio = (dpr: number, run: () => void) => {
    const was = globalThis.devicePixelRatio;
    Object.defineProperty(globalThis, "devicePixelRatio", { value: dpr, configurable: true });
    try {
      run();
    } finally {
      Object.defineProperty(globalThis, "devicePixelRatio", { value: was, configurable: true });
    }
  };

  it("asks for a copy at least as wide as the column, never the original", () => {
    withRatio(1, () => {
      // A 720-pixel column: the 960 thumbnail.
      expect(columnSrc(url, 720)).toBe(copy(960));
      // Wider than the largest thumbnail: a lightbox-sized copy, still no narrower.
      expect(columnSrc(url, 1600)).toBe(copy(1920));
    });
    withRatio(2, () => {
      expect(columnSrc(url, 720)).toBe(copy(1920));
      expect(columnSrc(url, 300)).toBe(copy(640));
      // Wider than any copy: the original.
      expect(columnSrc(url, 2000)).toBe(url);
    });
    try {
      setThumbsViaServer(false);
      expect(columnSrc(url, 720)).toBe(url);
    } finally {
      setThumbsViaServer(true);
    }
  });

  it("measures the column before the article's text is laid out, never the window (lu-x7j follow-up)", () => {
    const wide = Object.getOwnPropertyDescriptor(window, "innerWidth");
    Object.defineProperty(window, "innerWidth", { value: 1920, configurable: true });
    // jsdom lays nothing out: the article's text, measured where it would be, is 640 wide.
    const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.classList.contains("article-body") ? 640 : 0;
    });
    try {
      const pane = document.createElement("div");
      document.body.append(pane);
      // The pane is there, the article's text not yet: a hidden copy of its frame, then gone.
      expect(readingColumnWidth(undefined, pane)).toBe(640);
      expect(pane.childElementCount).toBe(0);
      // Laid out: its own width.
      const body = document.createElement("div");
      body.className = "article-body";
      expect(readingColumnWidth(body, pane)).toBe(640);
      // Nothing to measure yet: the default column at most, not 1920.
      width.mockReturnValue(0);
      expect(readingColumnWidth(undefined, undefined)).toBe(720);
      withRatio(1, () => {
        expect(columnSrc(url, readingColumnWidth(undefined, pane))).toBe(copy(960));
      });
      pane.remove();
    } finally {
      width.mockRestore();
      if (wide) Object.defineProperty(window, "innerWidth", wide);
    }
  });

  it("sizes the reader's picture grid tiles as misc.css lays them out", () => {
    expect(galleryTileWidth(1, 720)).toBe(720);
    expect(galleryTileWidth(2, 720)).toBe(360);
    // auto-fill, at least 160 px, 4 px apart: four across 720.
    expect(galleryTileWidth(4, 720)).toBe(180);
    expect(galleryTileWidth(3, 500)).toBeCloseTo(166.7, 1);
    expect(galleryTileWidth(4, 100)).toBe(100);
  });

  it("loads the article's pictures as copies; the lightbox keeps the original", () => {
    withRatio(1, () => {
      const out = prepareHtml(
        `<p><img src="${url}" srcset="${url} 1x, https://cdn.example/big2.jpg 2x"></p>` +
          `<picture><source srcset="https://cdn.example/b.webp" type="image/webp"><img src="https://cdn.example/b.jpg"></picture>`,
        { columnWidth: 720 },
      );
      const doc = new DOMParser().parseFromString(out, "text/html");
      const [img, inPicture] = Array.from(doc.querySelectorAll("img"));
      expect(img?.getAttribute("src")).toBe(copy(960));
      expect(img?.hasAttribute("srcset")).toBe(false);
      expect(img?.getAttribute("decoding")).toBe("async");
      // The lightbox opens this; a copy the server can't make falls back to it.
      expect(img?.dataset.src).toBe(url);
      expect(img?.dataset.thumbOf).toBe(url);
      // The source would load the original instead of the copy.
      expect(doc.querySelector("source")).toBeNull();
      expect(inPicture?.getAttribute("src")).toContain("&w=960");
      if (img) expect(articleSlides(doc.body, img)[0]?.src).toBe(url);
    });
  });
});

describe("safeUrl", () => {
  it("keeps web and mail links only", () => {
    expect(safeUrl("https://example.com/a?b=1")).toBe("https://example.com/a?b=1");
    expect(safeUrl("mailto:me@example.com")).toBe("mailto:me@example.com");
    expect(safeUrl("javascript:alert(1)")).toBeUndefined();
    expect(safeUrl(" JavaScript:alert(1)")).toBeUndefined();
    expect(safeUrl("data:text/html,<script>")).toBeUndefined();
    expect(safeUrl("/relative")).toBeUndefined();
    expect(safeUrl(null)).toBeUndefined();
  });
});

describe("prepareHtml", () => {
  it("puts video players in a 16:9 frame instead of their fixed size", () => {
    const out = prepareHtml(
      '<p>x</p><iframe width="560" height="315" src="https://www.youtube.com/embed/aqz-KE-bpKQ"></iframe>' +
        '<iframe width="300" height="200" src="https://maps.example/embed"></iframe>',
    );
    const doc = new DOMParser().parseFromString(out, "text/html");
    const [player, other] = Array.from(doc.querySelectorAll("iframe"));
    expect(player?.parentElement?.className).toBe("video-frame");
    expect(player?.hasAttribute("width")).toBe(false);
    expect(other?.parentElement?.className).not.toBe("video-frame");
    expect(other?.getAttribute("width")).toBe("300");
  });

  it("routes images before they load and sandboxes frames", () => {
    setProxyImages(true);
    try {
      const out = prepareHtml(
        '<picture><source srcset="https://img.example/a.webp"><img src="https://img.example/a.jpg" srcset="https://img.example/a2.jpg 2x"></picture>' +
          '<iframe src="https://www.youtube.com/embed/x" sandbox="allow-top-navigation"></iframe>',
      );
      const doc = new DOMParser().parseFromString(out, "text/html");
      const img = doc.querySelector("img");
      expect(img?.getAttribute("src")).toBe(
        `/api/v1/proxy/image?url=${encodeURIComponent("https://img.example/a.jpg")}`,
      );
      expect(img?.dataset.src).toBe("https://img.example/a.jpg");
      expect(img?.hasAttribute("srcset")).toBe(false);
      expect(img?.getAttribute("referrerpolicy")).toBe("no-referrer");
      expect(doc.querySelector("source")).toBeNull();
      expect(doc.querySelector("iframe")?.getAttribute("sandbox")).not.toContain("top-navigation");
    } finally {
      setProxyImages(false);
    }
  });
  it("routes pictures given only by srcset, and video posters", () => {
    setProxyImages(true);
    try {
      const out = prepareHtml(
        '<img srcset="https://img.example/s.jpg 1x, https://img.example/s2.jpg 2x">' +
          '<video src="https://cdn.example/v.mp4" poster="https://img.example/p.jpg"></video>',
      );
      const doc = new DOMParser().parseFromString(out, "text/html");
      const img = doc.querySelector("img");
      expect(img?.getAttribute("src")).toBe(
        `/api/v1/proxy/image?url=${encodeURIComponent("https://img.example/s.jpg")}`,
      );
      expect(img?.hasAttribute("srcset")).toBe(false);
      expect(img?.dataset.src).toBe("https://img.example/s.jpg");
      expect(doc.querySelector("video")?.getAttribute("poster")).toBe(
        `/api/v1/proxy/image?url=${encodeURIComponent("https://img.example/p.jpg")}`,
      );
      // The video file itself isn't a picture.
      expect(doc.querySelector("video")?.getAttribute("src")).toBe("https://cdn.example/v.mp4");
    } finally {
      setProxyImages(false);
    }
  });
  it("loads frames when scrolled to, and only the metadata of videos and audio (lu-73u)", () => {
    const out = prepareHtml(
      '<iframe src="https://www.youtube.com/embed/x"></iframe><iframe src="https://maps.example/embed"></iframe>' +
        '<video src="https://cdn.example/v.mp4" preload="auto"></video><video src="https://cdn.example/w.mp4"></video>' +
        '<audio src="https://cdn.example/a.mp3" preload="auto"></audio><audio src="https://cdn.example/b.mp3" preload="none"></audio>',
    );
    const doc = new DOMParser().parseFromString(out, "text/html");
    expect([...doc.querySelectorAll("iframe")].map((f) => f.getAttribute("loading"))).toEqual([
      "lazy",
      "lazy",
    ]);
    expect([...doc.querySelectorAll("video, audio")].map((m) => m.getAttribute("preload"))).toEqual([
      "metadata",
      "metadata",
      "metadata",
      // Already lighter: kept.
      "none",
    ]);
  });
  it("leaves images alone without the proxy", () => {
    const out = prepareHtml('<img src="https://img.example/a.jpg">');
    expect(out).toContain('src="https://img.example/a.jpg"');
    expect(out).toContain('loading="lazy"');
  });
});

describe("video players", () => {
  const entry = (url: string | null, media: unknown[] = [], attachments: unknown[] = []) =>
    ({ url, media, attachments }) as unknown as Parameters<typeof videoOf>[0];

  it("embeds YouTube (every form), Vimeo and Bilibili privately", () => {
    expect(youtubeId("https://www.youtube.com/v/dQw4w9WgXcQ?version=3")).toBe("dQw4w9WgXcQ");
    expect(embedUrl("https://vimeo.com/76979871")).toBe("https://player.vimeo.com/video/76979871?dnt=1");
    expect(embedUrl("https://player.vimeo.com/video/76979871", true)).toBe(
      "https://player.vimeo.com/video/76979871?dnt=1&autoplay=1",
    );
    expect(embedUrl("https://www.bilibili.com/video/BV1GJ411x7h7/?p=2")).toBe(
      "https://player.bilibili.com/player.html?bvid=BV1GJ411x7h7&high_quality=1&autoplay=0",
    );
    expect(embedUrl("https://www.bilibili.com/video/av170001")).toBe(
      "https://player.bilibili.com/player.html?aid=170001&high_quality=1&autoplay=0",
    );
    expect(embedUrl("https://youtu.be/dQw4w9WgXcQ", true)).toBe(
      "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?autoplay=1",
    );
  });

  it("refuses look-alikes and odd ids", () => {
    expect(embedUrl("https://vimeo.com/channels/staffpicks")).toBeUndefined();
    expect(embedUrl("https://evil.example/vimeo.com/123")).toBeUndefined();
    expect(embedUrl("https://vimeo.com.evil.example/123")).toBeUndefined();
    expect(embedUrl("https://www.bilibili.com/video/<script>")).toBeUndefined();
    expect(embedUrl("javascript:alert(1)")).toBeUndefined();
  });

  it("finds files by type or extension, including attachments", () => {
    expect(isDirectVideo("https://cdn.example/a.ogv")).toBe(true);
    expect(isDirectVideo("https://cdn.example/stream?id=1", "video/mp4")).toBe(true);
    expect(isDirectVideo("https://cdn.example/a.mp3", "audio/mpeg")).toBe(false);
    expect(
      videoOf(
        entry("https://blog.example/post", [], [{ url: "https://cdn.example/clip", mime: "video/webm" }]),
      ),
    ).toEqual({ src: "https://cdn.example/clip" });
    expect(videoOf(entry("https://vimeo.com/123", [{ kind: "image", url: "https://x/p.jpg" }]))).toEqual({
      embed: "https://player.vimeo.com/video/123?dnt=1",
      poster: "https://x/p.jpg",
    });
  });

  it("knows when the article already plays the video", () => {
    expect(bodyHasVideo('<p>x</p><iframe src="https://www.youtube-nocookie.com/embed/abc"></iframe>')).toBe(
      true,
    );
    expect(
      bodyHasVideo('<iframe sandbox="" src="https://player.vimeo.com/video/1?a=1&amp;b=2"></iframe>'),
    ).toBe(true);
    expect(bodyHasVideo('<video src="https://x/a.mp4" controls></video>')).toBe(true);
    expect(bodyHasVideo('<iframe src="https://codepen.io/x/embed/y"></iframe><p>videos are fun</p>')).toBe(
      false,
    );
    expect(bodyHasVideo("")).toBe(false);
  });
});

describe("article pictures", () => {
  it("skips repeats and tracking pixels, and captions from alt text or the title", () => {
    const block = document.createElement("div");
    block.dataset.entryId = "9";
    block.dataset.title = "A post";
    block.innerHTML =
      '<img src="https://x/a.jpg" alt="A cat"><figure><img src="https://x/b.jpg"><figcaption>Dogs</figcaption></figure>' +
      '<img src="https://x/a.jpg"><img src="https://x/pixel.gif"><img data-src="https://x/c.jpg" src="/api/v1/proxy/image?url=c">';
    const pixel = block.querySelectorAll("img")[3] as HTMLImageElement;
    Object.defineProperties(pixel, {
      complete: { value: true },
      naturalWidth: { value: 1 },
      naturalHeight: { value: 1 },
    });
    expect(articleSlides(block)).toEqual([
      { kind: "image", src: "https://x/a.jpg", caption: "A cat", entryId: 9 },
      { kind: "image", src: "https://x/b.jpg", caption: "Dogs", entryId: 9 },
      { kind: "image", src: "https://x/c.jpg", caption: "A post", entryId: 9 },
    ]);
    // The picture clicked stays, however small.
    expect(articleSlides(block, pixel).map((s) => s.src)).toContain("https://x/pixel.gif");
  });
});

describe("hasVideoOrGif", () => {
  const entry = (url: string, media: object[]) =>
    ({ url, media }) as unknown as Parameters<typeof hasVideoOrGif>[0];
  it("is true for videos: a player link, a video item, a file", () => {
    expect(hasVideoOrGif(entry("https://www.youtube.com/watch?v=dQw4w9WgXcQ", []))).toBe(true);
    expect(
      hasVideoOrGif(entry("https://x.example/a", [{ kind: "video", url: "https://v.example/c.mp4" }])),
    ).toBe(true);
    expect(
      hasVideoOrGif(
        entry("https://x.example/a", [{ kind: "video", url: "https://v.example/c", mime: "video/webm" }]),
      ),
    ).toBe(true);
  });
  it("is true for GIFs, by type or extension", () => {
    expect(
      hasVideoOrGif(entry("https://x.example/a", [{ kind: "image", url: "https://i.example/a.gif?w=1" }])),
    ).toBe(true);
    expect(
      hasVideoOrGif(
        entry("https://x.example/a", [{ kind: "image", url: "https://i.example/a", mime: "image/gif" }]),
      ),
    ).toBe(true);
  });
  it("is false for articles and still pictures", () => {
    expect(hasVideoOrGif(entry("https://www.theverge.com/story", []))).toBe(false);
    expect(
      hasVideoOrGif(entry("https://x.example/a", [{ kind: "image", url: "https://i.example/a.jpg" }])),
    ).toBe(false);
  });
});

describe("readerGallery", () => {
  const e = {
    media: [
      { kind: "image", url: "https://i.example/a.jpg" },
      { kind: "image", url: "https://i.example/b.jpg", preview_url: "https://i.example/b-small.jpg" },
      { kind: "video", url: "https://v.example/c.mp4" },
    ],
  } as unknown as Parameters<typeof readerGallery>[0];
  it("shows the pictures the text doesn't", () => {
    const html = '<p><img src="https://i.example/a.jpg"></p>';
    expect(readerGallery(e, html, false).map((m) => m.url)).toEqual(["https://i.example/b.jpg"]);
    expect(readerGallery(e, '<img src="https://i.example/b-small.jpg">', false).map((m) => m.url)).toEqual([
      "https://i.example/a.jpg",
    ]);
  });
  it("knows a picture in the text by its address without the query", () => {
    const verge = {
      media: [{ kind: "image", url: "https://i.example/car.jpg?quality=90&strip=all" }],
    } as unknown as Parameters<typeof readerGallery>[0];
    // The HTML escapes `&`, and the text may ask for another size.
    expect(
      readerGallery(verge, '<img src="https://i.example/car.jpg?quality=90&amp;strip=all">', false),
    ).toEqual([]);
    expect(readerGallery(verge, '<img src="https://i.example/car.jpg?w=1200">', false)).toEqual([]);
    expect(readerGallery(verge, '<img src="https://i.example/other.jpg">', false)).toHaveLength(1);
  });
  it("shows every picture of a Pictures entry", () => {
    expect(readerGallery(e, '<img src="https://i.example/a.jpg">', true)).toHaveLength(2);
  });
});

describe("video tile details", () => {
  const e = {
    media: [
      { kind: "video", url: "https://youtube.com/watch?v=x", duration_secs: 0 },
      { kind: "video", url: "https://v.example/c.mp4", duration_secs: 95 },
    ],
  } as unknown as Parameters<typeof videoDurationOf>[0];
  it("finds the length", () => {
    expect(videoDurationOf(e)).toBe(95);
    expect(videoDurationOf({ media: [] })).toBeUndefined();
  });
});

describe("installImageFallback", () => {
  it("retries a failed picture from another site once through the server", () => {
    installImageFallback(document);
    const img = document.createElement("img");
    img.setAttribute("srcset", "https://portswigger.net/a-2x.png 2x");
    img.src = "https://portswigger.net/a.png";
    document.body.append(img);
    let heard = 0;
    img.addEventListener("error", () => heard++);

    img.dispatchEvent(new Event("error"));
    expect(img.getAttribute("src")).toBe(
      `/api/v1/proxy/image?url=${encodeURIComponent("https://portswigger.net/a.png")}`,
    );
    expect(img.hasAttribute("srcset")).toBe(false);
    // The picture's own handler doesn't hear the first failure…
    expect(heard).toBe(0);
    // …but does hear the second, and nothing is retried again.
    img.dispatchEvent(new Event("error"));
    expect(heard).toBe(1);
    expect(img.getAttribute("src")).toContain("/api/v1/proxy/image");
    img.remove();
  });

  it("asks again for a thumbnail still being made, unheard by the picture's own handlers", () => {
    vi.useFakeTimers();
    try {
      const url = "https://images.example/huge.png";
      const img = document.createElement("img");
      img.src = thumbSrc(url, 200);
      document.body.append(img);
      let loads = 0;
      let errors = 0;
      img.addEventListener("load", () => loads++);
      img.addEventListener("error", () => errors++);
      const pending = () => {
        Object.defineProperty(img, "naturalWidth", { value: 1, configurable: true });
        Object.defineProperty(img, "naturalHeight", { value: 1, configurable: true });
        img.dispatchEvent(new Event("load"));
      };
      pending();
      expect(loads).toBe(0);
      vi.advanceTimersByTime(PENDING_RETRY_MS);
      expect(new URL(img.src).searchParams.get("try")).toBe("1");
      expect(new URL(img.src).searchParams.get("w")).toBe(
        new URL(thumbSrc(url, 200), location.href).searchParams.get("w"),
      );
      // The real copy arrives: heard as usual.
      Object.defineProperty(img, "naturalWidth", { value: 320, configurable: true });
      Object.defineProperty(img, "naturalHeight", { value: 200, configurable: true });
      img.dispatchEvent(new Event("load"));
      expect(loads).toBe(1);
      // Never ready: after PENDING_TRIES it fails like any thumbnail.
      img.dataset.pendingTries = String(PENDING_TRIES);
      pending();
      expect(errors).toBe(1);
      img.remove();
    } finally {
      vi.useRealTimers();
    }
  });

  it("takes only the server's 1×1 thumbnail answer as pending", () => {
    const sized = (img: HTMLImageElement, w: number, h: number) => {
      Object.defineProperty(img, "naturalWidth", { value: w, configurable: true });
      Object.defineProperty(img, "naturalHeight", { value: h, configurable: true });
    };
    const img = document.createElement("img");
    img.src = thumbSrc("https://images.example/a.png", 200);
    sized(img, 1, 1);
    expect(isPendingThumb(img)).toBe(true);
    sized(img, 320, 200);
    expect(isPendingThumb(img)).toBe(false);
    img.src = "https://images.example/pixel.gif";
    sized(img, 1, 1);
    expect(isPendingThumb(img)).toBe(false);
    img.src = proxiedSrc("https://images.example/pixel.gif");
    expect(isPendingThumb(img)).toBe(false);
  });

  it("leaves the server's own pictures alone", () => {
    const img = document.createElement("img");
    img.src = `${location.origin}/api/v1/proxy/image?url=x`;
    document.body.append(img);
    img.dispatchEvent(new Event("error"));
    expect(img.dataset.proxyRetried).toBeUndefined();
    img.remove();
  });
});

describe("in the desktop app", () => {
  // The shell serves pictures through its `lumen-image:` scheme, which adds
  // the device token (apps/desktop images.rs).
  const desktop = (os: "macos" | "windows" | "linux" = "macos") => {
    mockIPC(() => null);
    mockConvertFileSrc(os);
  };
  const pic = "https://portswigger.net/cms/images/a b.png?x=1&y=2";
  const enc = encodeURIComponent(pic);
  // The fallback retries the address as the browser resolved it.
  const resolved = `lumen-image://localhost/?url=${encodeURIComponent(new URL(pic).href)}`;

  beforeAll(() => installImageFallback(document));
  afterEach(() => {
    clearMocks();
    setThumbsViaServer(true);
    setProxyImages(false);
  });

  it("reaches the image proxy through the shell's scheme", () => {
    expect(proxyBase()).toBe("/api/v1/proxy/image");
    desktop("macos");
    expect(proxyBase()).toBe("lumen-image://localhost/");
    expect(proxiedSrc(pic, 320)).toBe(`lumen-image://localhost/?url=${enc}&w=320`);
    desktop("linux");
    expect(proxyBase()).toBe("lumen-image://localhost/");
    desktop("windows");
    expect(proxyBase()).toBe("http://lumen-image.localhost/");
    expect(proxiedSrc(pic)).toBe(`http://lumen-image.localhost/?url=${enc}`);
  });

  it("carries the shell's key, which frames in the page don't have (lu-c21)", async () => {
    const { desktop: shell } = await import("../../api/desktop");
    mockIPC((cmd) => (cmd === "desktop_state" ? { server_url: null, image_key: "k3y" } : null));
    mockConvertFileSrc("macos");
    try {
      await shell.state();
      expect(proxiedSrc(pic, 320)).toBe(`lumen-image://localhost/?url=${enc}&w=320&k=k3y`);
      expect(new URL(thumbSrc(pic, 100), location.href).searchParams.get("k")).toBe("k3y");
      // Browsers' addresses never carry it.
      clearMocks();
      expect(proxiedSrc(pic)).toBe(`/api/v1/proxy/image?url=${enc}`);
    } finally {
      setShellImageKey(null);
    }
  });

  it("knows Windows by its user agent when Tauri can't say", () => {
    mockIPC(() => null);
    expect(proxyBase()).toBe("lumen-image://localhost/");
    const ua = vi
      .spyOn(navigator, "userAgent", "get")
      .mockReturnValue("Mozilla/5.0 (Windows NT 10.0) Edg/120");
    try {
      expect(proxyBase()).toBe("http://lumen-image.localhost/");
    } finally {
      ua.mockRestore();
    }
  });

  it("loads thumbnails through the shell, unless turned off", () => {
    desktop();
    const dpr = globalThis.devicePixelRatio;
    try {
      Object.defineProperty(globalThis, "devicePixelRatio", { value: 2, configurable: true });
      expect(thumbSrc(pic, 200)).toBe(`lumen-image://localhost/?url=${enc}&w=480`);
      desktop("windows");
      expect(thumbSrc(pic, 36)).toBe(`http://lumen-image.localhost/?url=${enc}&w=160`);
      expect(thumbSrc("data:image/png;base64,AAAA", 200)).toBe("data:image/png;base64,AAAA");
      setThumbsViaServer(false);
      expect(thumbSrc(pic, 200)).toBe(pic);
      setProxyImages(true);
      expect(thumbSrc(pic, 200)).toBe(`http://lumen-image.localhost/?url=${enc}`);
    } finally {
      Object.defineProperty(globalThis, "devicePixelRatio", { value: dpr, configurable: true });
    }
  });

  it("loads full-size pictures directly unless asked, or when they're plain http", () => {
    desktop();
    expect(imageSrc(pic)).toBe(pic);
    expect(imageSrc("http://old.example/a.jpg")).toBe(
      `lumen-image://localhost/?url=${encodeURIComponent("http://old.example/a.jpg")}`,
    );
    expect(imageSrc("data:image/png;base64,AAAA")).toBe("data:image/png;base64,AAAA");
    setProxyImages(true);
    expect(imageSrc(pic)).toBe(`lumen-image://localhost/?url=${enc}`);
  });

  it("loads plain-http pictures through the shell everywhere, with its key (lu-463)", async () => {
    const { desktop: shell } = await import("../../api/desktop");
    mockIPC((cmd) => (cmd === "desktop_state" ? { server_url: null, image_key: "k3y" } : null));
    mockConvertFileSrc("macos");
    const old = "http://old.example/pics/a.jpg?s=1&t=2";
    /** Where a picture address leads: the scheme's root, the picture and the key. */
    const target = (src: string | null | undefined) => {
      const u = new URL(src ?? "", location.href);
      return [`${u.protocol}//${u.host}${u.pathname}`, u.searchParams.get("url"), u.searchParams.get("k")];
    };
    const viaShell = ["lumen-image://localhost/", old, "k3y"];
    try {
      await shell.state();
      for (const thumbs of [true, false]) {
        setThumbsViaServer(thumbs);
        // Tiles, cards, avatars and favicons; the reader's column and grid; the lightbox.
        for (const src of [
          thumbSrc(old, 36),
          lowThumbSrc(old),
          columnSrc(old, 600),
          columnSrc(old, 5000),
          viewSrc(old),
          previewSrc({ src: "https://cdn.example/a.jpg", preview: old }),
          imageSrc(old),
        ])
          expect(target(src), `${src} (thumbnails ${thumbs})`).toEqual(viaShell);
        // Feed HTML (the reader, Quick Look, social cards); the lightbox opens the original.
        const block = document.createElement("div");
        const feed = `<p><img src="${escapeHtml(old)}" srcset="${escapeHtml(old)} 2x"></p>`;
        block.innerHTML = prepareHtml(feed, { columnWidth: 600 });
        const img = block.querySelector("img");
        expect(target(img?.getAttribute("src"))).toEqual(viaShell);
        expect(img?.hasAttribute("srcset")).toBe(false);
        expect(articleSlides(block).map((s) => s.src)).toEqual([old]);
        // Pictures that never went through the server still don't.
        for (const kept of ["data:image/png;base64,AAAA", "blob:tauri://localhost/1234"]) {
          for (const src of [thumbSrc(kept, 36), columnSrc(kept, 600), viewSrc(kept), imageSrc(kept)])
            expect(src).toBe(kept);
        }
      }
      expect(imageSrc("https://cdn.example/a.jpg")).toBe("https://cdn.example/a.jpg");
    } finally {
      setShellImageKey(null);
    }
  });

  /** A tile: its own error handler tries the picture without the thumbnail, then gives up. */
  function tile(url: string) {
    const img = document.createElement("img");
    const tried: string[] = [];
    let broken = false;
    img.addEventListener("error", () => {
      if (!retryWithoutThumb(img, url)) broken = true;
    });
    img.src = thumbSrc(url, 200);
    document.body.append(img);
    const fail = () => {
      tried.push(img.getAttribute("src") ?? "");
      img.dispatchEvent(new Event("error"));
    };
    return { img, tried, fail, broken: () => broken };
  }

  it("retries a failed picture once through the shell", () => {
    desktop();
    const img = document.createElement("img");
    img.setAttribute("srcset", "https://portswigger.net/a-2x.png 2x");
    img.src = pic;
    document.body.append(img);
    let heard = 0;
    img.addEventListener("error", () => heard++);
    img.dispatchEvent(new Event("error"));
    expect(img.getAttribute("src")).toBe(resolved);
    expect(img.hasAttribute("srcset")).toBe(false);
    expect(heard).toBe(0);
    img.dispatchEvent(new Event("error"));
    expect(heard).toBe(1);
    img.remove();
  });

  it("doesn't retry the shell's own pictures, in either form", () => {
    for (const os of ["macos", "windows"] as const) {
      desktop(os);
      const img = document.createElement("img");
      img.src = proxiedSrc(pic);
      document.body.append(img);
      let heard = 0;
      img.addEventListener("error", () => heard++);
      img.dispatchEvent(new Event("error"));
      expect(img.dataset.proxyRetried, os).toBeUndefined();
      expect(heard, os).toBe(1);
      img.remove();
      clearMocks();
    }
  });

  it("tries the thumbnail, the original, then the original through the shell, and stops", () => {
    desktop();
    const t = tile(pic);
    expect(t.img.getAttribute("src")).toMatch(/^lumen-image:\/\/localhost\/\?url=.+&w=\d+$/);
    const thumb = t.img.getAttribute("src");
    for (let i = 0; i < 6 && !t.broken(); i++) t.fail();
    expect(t.tried).toEqual([thumb, pic, resolved]);
    expect(t.broken()).toBe(true);
    t.img.remove();
  });

  it("without thumbnails: the original, then through the shell, and stops", () => {
    desktop();
    setThumbsViaServer(false);
    const t = tile(pic);
    for (let i = 0; i < 6 && !t.broken(); i++) t.fail();
    expect(t.tried).toEqual([pic, resolved]);
    expect(t.broken()).toBe(true);
    t.img.remove();
  });

  it("with every picture through the server: the thumbnail, the full size, and stops", () => {
    desktop();
    setProxyImages(true);
    const t = tile(pic);
    for (let i = 0; i < 6 && !t.broken(); i++) t.fail();
    expect(t.tried).toHaveLength(2);
    expect(t.tried[1]).toBe(`lumen-image://localhost/?url=${enc}`);
    expect(t.broken()).toBe(true);
    t.img.remove();
  });
});

describe("YouTube in the desktop app", () => {
  // The app's tauri:// page sends no referrer and YouTube's player refuses
  // to start without one (Error 153): the server's page frames it (lu-nv7).
  const server = "https://reader.example.com:8443";
  const desktop = (url: string | null = `${server}/`) => {
    mockIPC(() => null);
    setShellServer(url);
  };
  afterEach(() => {
    clearMocks();
    setShellServer(null);
  });

  it("reads start times", () => {
    expect(youtubeStart("https://youtu.be/dQw4w9WgXcQ?t=90")).toBe(90);
    expect(youtubeStart("https://youtu.be/dQw4w9WgXcQ?t=90s")).toBe(90);
    expect(youtubeStart("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1h2m3s")).toBe(3723);
    expect(youtubeStart("https://www.youtube.com/watch?v=dQw4w9WgXcQ#t=1m30s")).toBe(90);
    expect(youtubeStart("https://www.youtube.com/embed/dQw4w9WgXcQ?start=30")).toBe(30);
    expect(youtubeStart("https://youtu.be/dQw4w9WgXcQ")).toBeUndefined();
    expect(youtubeStart("https://youtu.be/dQw4w9WgXcQ?t=0")).toBeUndefined();
    expect(youtubeStart("https://youtu.be/dQw4w9WgXcQ?t=abc")).toBeUndefined();
    expect(youtubeStart("https://youtu.be/dQw4w9WgXcQ?t=9999999")).toBeUndefined();
  });

  it("browsers keep the direct player", () => {
    setShellServer(`${server}/`);
    expect(serverYoutubeEmbed("https://youtu.be/dQw4w9WgXcQ")).toBeUndefined();
    expect(embedUrl("https://youtu.be/dQw4w9WgXcQ", true)).toBe(
      "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?autoplay=1",
    );
    expect(embedUrl("https://youtu.be/dQw4w9WgXcQ?t=42")).toBe(
      "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=42",
    );
  });

  it("plays through the server's page", () => {
    desktop();
    expect(embedUrl("https://www.youtube.com/watch?v=dQw4w9WgXcQ")).toBe(
      `${server}/embed/youtube/dQw4w9WgXcQ`,
    );
    expect(embedUrl("https://youtu.be/dQw4w9WgXcQ?t=1m5s", true)).toBe(
      `${server}/embed/youtube/dQw4w9WgXcQ?autoplay=1&start=65`,
    );
    expect(
      videoOf({ url: "https://www.youtube.com/shorts/abcDEF12345", media: [] } as unknown as Parameters<
        typeof videoOf
      >[0]),
    ).toEqual({ embed: `${server}/embed/youtube/abcDEF12345` });
    // Other players are untouched.
    expect(embedUrl("https://vimeo.com/76979871")).toBe("https://player.vimeo.com/video/76979871?dnt=1");
  });

  it("falls back to the direct player without a server or a server-sized id", () => {
    desktop(null);
    expect(embedUrl("https://youtu.be/dQw4w9WgXcQ")).toBe(
      "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
    );
    desktop();
    // The server takes exactly 11 characters.
    expect(embedUrl("https://youtu.be/abcdefg")).toBe("https://www.youtube-nocookie.com/embed/abcdefg");
    desktop("not a url");
    expect(serverYoutubeEmbed("https://youtu.be/dQw4w9WgXcQ")).toBeUndefined();
  });

  it("rewrites YouTube frames in feed HTML, keeping their start", () => {
    desktop();
    const out = prepareHtml(
      '<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ?start=30&amp;autoplay=1"></iframe>' +
        '<iframe src="https://player.vimeo.com/video/1"></iframe>',
    );
    const [yt, vimeo] = new DOMParser().parseFromString(out, "text/html").querySelectorAll("iframe");
    expect(yt?.getAttribute("src")).toBe(`${server}/embed/youtube/dQw4w9WgXcQ?start=30`);
    expect(yt?.getAttribute("allow")).toBe("autoplay; encrypted-media; picture-in-picture; fullscreen");
    expect(yt?.hasAttribute("allowfullscreen")).toBe(true);
    expect(yt?.getAttribute("sandbox")).toBe(
      "allow-scripts allow-same-origin allow-popups allow-presentation",
    );
    expect(yt?.getAttribute("referrerpolicy")).toBe("strict-origin-when-cross-origin");
    expect(vimeo?.getAttribute("src")).toBe("https://player.vimeo.com/video/1");
    expect(vimeo?.hasAttribute("allow")).toBe(false);
    // The reader doesn't add a second player above it.
    expect(bodyHasVideo(out)).toBe(true);
  });

  it("leaves feed HTML alone in browsers", () => {
    setShellServer(`${server}/`);
    const out = prepareHtml('<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ"></iframe>');
    expect(out).toContain('src="https://www.youtube.com/embed/dQw4w9WgXcQ"');
    expect(bodyHasVideo(`<iframe src="${server}/embed/youtube/dQw4w9WgXcQ"></iframe>`)).toBe(false);
  });
});

import { describe, expect, it } from "vitest";
import { escapeHtml, textParagraph } from "../../lib/html";
import { audioOf, clock, hasTranscript, imageSrc, isShort, thumbnailOf, videoOf, youtubeId } from "./media";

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

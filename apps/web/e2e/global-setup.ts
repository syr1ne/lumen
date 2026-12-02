// Serves a small RSS feed for the tests to subscribe to. The server reaches it
// on 127.0.0.1: allowed while the Lumen server has a single account.
import { createServer } from "node:http";

export const FEED_PORT = Number(process.env.FEED_PORT ?? 18099);

const FEED = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Gazette</title><link>http://127.0.0.1:${FEED_PORT}/</link>
  <item><guid>e2e-1</guid><title>First story</title><link>http://127.0.0.1:${FEED_PORT}/1</link>
    <description>&lt;p&gt;Hello from the &lt;b&gt;first&lt;/b&gt; story.&lt;/p&gt;</description>
    <pubDate>Wed, 25 Nov 2026 10:00:00 GMT</pubDate></item>
  <item><guid>e2e-2</guid><title>Second story</title><link>http://127.0.0.1:${FEED_PORT}/2</link>
    <description>&lt;p&gt;The second one.&lt;/p&gt;</description>
    <pubDate>Thu, 26 Nov 2026 10:00:00 GMT</pubDate></item>
</channel></rss>`;

const BASE = `http://127.0.0.1:${FEED_PORT}`;

// A 1×1 PNG.
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

const PHOTOS = `<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
  <title>E2E Photos</title><link>${BASE}/</link>
  <item><guid>p1</guid><title>Sunrise</title><link>${BASE}/p1</link>
    <media:content url="${BASE}/p1.png" medium="image" type="image/png"/>
    <media:content url="${BASE}/p2.png" medium="image" type="image/png"/>
    <pubDate>Wed, 25 Nov 2026 09:00:00 GMT</pubDate></item>
</channel></rss>`;

const PODCAST = `<?xml version="1.0"?>
<rss version="2.0" xmlns:podcast="https://podcastindex.org/namespace/1.0"><channel>
  <title>E2E Podcast</title><link>${BASE}/</link>
  <item><guid>ep1</guid><title>Episode one</title><link>${BASE}/ep1</link>
    <description>The first episode.</description>
    <enclosure url="${BASE}/ep1.mp3" type="audio/mpeg" length="1000"/>
    <podcast:transcript url="${BASE}/ep1.vtt" type="text/vtt"/>
    <pubDate>Wed, 25 Nov 2026 08:00:00 GMT</pubDate></item>
</channel></rss>`;

const TRANSCRIPT =
  "WEBVTT\n\n00:00:01.000 --> 00:00:04.000\n<v Ana>Welcome to the show.\n\n00:00:05.000 --> 00:00:09.000\n<v Ben>Glad to be here, thanks for having me on today.\n";

/** One minute of silence as 8 kHz 8-bit mono WAV: a file every browser plays. */
function silentWav(seconds: number): Buffer {
  const rate = 8000;
  const data = rate * seconds;
  const b = Buffer.alloc(44 + data, 0x80);
  b.write("RIFF", 0);
  b.writeUInt32LE(36 + data, 4);
  b.write("WAVEfmt ", 8);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(rate, 24);
  b.writeUInt32LE(rate, 28);
  b.writeUInt16LE(1, 32);
  b.writeUInt16LE(8, 34);
  b.write("data", 36);
  b.writeUInt32LE(data, 40);
  return b;
}
const WAV = silentWav(60);

const SOUNDS = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Sounds</title><link>${BASE}/</link>
  <item><guid>snd1</guid><title>Quiet hour</title><link>${BASE}/snd1</link>
    <description>Sixty seconds of quiet.</description>
    <enclosure url="${BASE}/quiet.wav" type="audio/wav" length="${WAV.length}"/>
    <pubDate>Wed, 25 Nov 2026 04:00:00 GMT</pubDate></item>
</channel></rss>`;

const SOCIAL = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Social</title><link>${BASE}/</link>
  <item><guid>s1</guid><link>${BASE}/s1</link><author>ana@example.com (Ana)</author>
    <description>&lt;p&gt;Posting from the e2e social feed.&lt;/p&gt;</description>
    <pubDate>Wed, 25 Nov 2026 07:00:00 GMT</pubDate></item>
  <item><guid>s2</guid><title>你好世界</title><link>${BASE}/s2</link>
    <description>&lt;p&gt;今天的新闻：你好世界。&lt;/p&gt;</description>
    <pubDate>Wed, 25 Nov 2026 06:00:00 GMT</pubDate></item>
</channel></rss>`;

const BLOG = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Blog</title><link>${BASE}/</link>
  <item><guid>b1</guid><title>A long read</title><link>${BASE}/long</link>
    <description>Just the teaser.</description>
    <pubDate>Wed, 25 Nov 2026 05:00:00 GMT</pubDate></item>
</channel></rss>`;

// Five stories a day apart (Many 1 is the newest), for sorting, marking
// above / below and history.
// Entries of very different heights (one-line to long titles and summaries),
// for the timeline's row measuring.
const ARRIVALS = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Arrivals</title><link>${BASE}/</link>
${[1, 2, 3, 4, 5, 6, 7, 8]
  .map(
    (
      n,
    ) => `  <item><guid>arr${n}</guid><title>${"Arrival ".repeat(n * 2)}${n}</title><link>${BASE}/arr${n}</link>
    <description>${"Some words to wrap. ".repeat(n * 6)}</description>
    <pubDate>${new Date(Date.now() - n * 60_000).toUTCString()}</pubDate></item>`,
  )
  .join("\n")}
</channel></rss>`;

const MANY = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Many</title><link>${BASE}/</link>
${[1, 2, 3, 4, 5]
  .map(
    (n) => `  <item><guid>m${n}</guid><title>Many ${n}</title><link>${BASE}/m${n}</link>
    <description>Story number ${n}.</description>
    <pubDate>${new Date(Date.UTC(2026, 10, 20 - n, 12)).toUTCString()}</pubDate></item>`,
  )
  .join("\n")}
</channel></rss>`;

const LONG = `<!doctype html><html><head><title>A long read</title></head><body>
<nav><a href="/">Home</a></nav><article><h1>A long read</h1>
${"<p>The whole article continues here with plenty of words so readability keeps it as the main content of the page.</p>".repeat(6)}
</article><footer>footer</footer></body></html>`;

// A long article for the reader's extras (batch B3): headings for the
// contents, code to colour, words to find, categories and an attachment.
const DOC_HTML = `<p>Intro with a needle in it.</p>
<h2>First part</h2><p>${"Filler words for scrolling. ".repeat(40)}</p>
<h2>Second part</h2><pre><code class="language-js">const answer = 42; // the needle
function hello() { return "hi"; }</code></pre><p>${"More filler to read. ".repeat(40)}</p>
<h3>A detail</h3><p>Another needle here.</p>
<h2>Third part</h2><p>${"The end is near. ".repeat(60)}</p>`;
const DOCS = `<?xml version="1.0"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
  <title>E2E Docs</title><link>${BASE}/</link>
  <item><guid>d1</guid><title>A guide with code</title><link>${BASE}/guide</link>
    <author>docs@example.com (Dana Writer)</author>
    <category>Guides</category><category>Code</category>
    <description>A guide.</description>
    <content:encoded><![CDATA[${DOC_HTML}]]></content:encoded>
    <enclosure url="${BASE}/manual.pdf" type="application/pdf" length="2048000"/>
    <pubDate>Wed, 25 Nov 2026 03:00:00 GMT</pubDate></item>
  <item><guid>d2</guid><title>A short note</title><link>${BASE}/note</link>
    <description>&lt;p&gt;Just a short note.&lt;/p&gt;</description>
    <pubDate>Wed, 25 Nov 2026 02:00:00 GMT</pubDate></item>
</channel></rss>`;

// Categories and hidden feeds (9-categories, 9-hidden): videos, a second
// pictures feed and a feed to hide.
const CLIPS = `<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
  <title>E2E Clips</title><link>${BASE}/</link>
${[1, 2]
  .map(
    (n) => `  <item><guid>clip${n}</guid><title>Clip ${n}</title><link>${BASE}/clip${n}</link>
    <media:content url="${BASE}/clip.mp4" medium="video" type="video/mp4"/>
    <media:thumbnail url="${BASE}/p1.png"/>
    <pubDate>Wed, 25 Nov 2026 0${n}:30:00 GMT</pubDate></item>`,
  )
  .join("\n")}
</channel></rss>`;

// A YouTube-like channel with enough videos for several rows of tiles
// (9-videos-grid.spec.ts). Each has a video to play: the Videos grid shows
// only entries with one (or a GIF), not a thumbnail alone (eff5994, and
// the server's with_videos since 34afb1d).
const CHANNEL = `<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/">
  <title>E2E Channel</title><link rel="alternate" href="${BASE}/"/>
${Array.from({ length: 24 }, (_, i) => i + 1)
  .map(
    (n) => `  <entry><id>chan${n}</id><title>Channel video ${n} with a title long enough to wrap</title>
    <link rel="alternate" href="${BASE}/chan${n}"/>
    <published>${new Date(Date.UTC(2026, 10, 24, 12) - n * 3_600_000).toISOString()}</published>
    <media:group><media:content url="${BASE}/clip.mp4" type="video/mp4" medium="video"/>
      <media:thumbnail url="${BASE}/p1.png" width="480" height="360"/></media:group></entry>`,
  )
  .join("\n")}
</feed>`;

const GALLERY = `<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
  <title>E2E Gallery</title><link>${BASE}/</link>
  <item><guid>g1</guid><title>Mountain</title><link>${BASE}/g1</link>
    <description>A mountain at dawn.</description>
    <media:content url="${BASE}/p1.png" medium="image" type="image/png"/>
    <pubDate>Wed, 25 Nov 2026 01:00:00 GMT</pubDate></item>
  <item><guid>g2</guid><title>Lake</title><link>${BASE}/g2</link>
    <media:content url="${BASE}/p2.png" medium="image" type="image/png"/>
    <pubDate>Wed, 25 Nov 2026 00:30:00 GMT</pubDate></item>
</channel></rss>`;

const SECRETS = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Secrets</title><link>${BASE}/</link>
  <item><guid>sec1</guid><title>Secret one</title><link>${BASE}/sec1</link>
    <description>Nobody should see this while locked.</description>
    <pubDate>Wed, 25 Nov 2026 11:00:00 GMT</pubDate></item>
</channel></rss>`;

// Followed and unfollowed again by the add-feed test (9-categories).
const FRESH = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Fresh</title><link>${BASE}/</link>
  <item><guid>fr1</guid><title>Fresh news</title><link>${BASE}/fr1</link>
    <pubDate>Wed, 25 Nov 2026 12:00:00 GMT</pubDate></item>
</channel></rss>`;

const PAGE = `<!doctype html><html><head><title>E2E Gazette</title>
<link rel="alternate" type="application/rss+xml" title="E2E Gazette" href="/feed.xml"></head>
<body>The gazette.</body></html>`;

// Discovery (7-discover.spec.ts): a feed to preview, a page without a feed
// to scrape, and an OPML file to import from.
const WEEKLY = `<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>E2E Weekly</title><link>${BASE}/</link><description>One post a week.</description>
${[1, 2, 3]
  .map(
    (n) => `  <item><guid>w${n}</guid><title>Week ${n}</title><link>${BASE}/w${n}</link>
    <pubDate>${new Date(Date.UTC(2026, 10, 1 + 7 * n, 12)).toUTCString()}</pubDate></item>`,
  )
  .join("\n")}
</channel></rss>`;

// Rows of every shape (lu-rows): titles of one line and of many, summaries
// of one line, of many, and none, with and without a picture.
const WORDS = "lumen reads feeds and keeps the text the pictures and the sounds in one quiet place";
const ROWS = `<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
  <title>E2E Rows</title><link>${BASE}/</link>
${[1, 2, 3, 4, 5, 6, 7, 8]
  .map(
    (n) => `  <item><guid>r${n}</guid><link>${BASE}/r${n}</link>
    <title>${n % 2 ? `Row ${n}` : `Row ${n} ${WORDS} ${WORDS}`}</title>
    ${n % 3 === 0 ? "" : `<description>${n % 4 === 1 ? "Short." : `${WORDS}. ${WORDS}. ${WORDS}.`}</description>`}
    ${n % 2 === 0 ? `<media:thumbnail url="${BASE}/p1.png"/>` : ""}
    <pubDate>${new Date(Date.UTC(2026, 10, 10, n)).toUTCString()}</pubDate></item>`,
  )
  .join("\n")}
</channel></rss>`;

const NOTICES = `<!doctype html><html><head><title>E2E Notices</title></head><body>
<div class="notice"><h2><a href="/n/1">Road works</a></h2><time datetime="2026-11-20T09:00:00Z">20 Nov</time>
  <div class="text"><p>Main street is closed.</p></div></div>
<div class="notice"><h2><a href="/n/2">Market day</a></h2><time datetime="2026-11-21T09:00:00Z">21 Nov</time></div>
</body></html>`;

export default async function globalSetup() {
  const server = createServer((req, res) => {
    const routes: Record<string, [string, string | Buffer]> = {
      "/feed.xml": ["application/rss+xml", FEED],
      "/photos.xml": ["application/rss+xml", PHOTOS],
      "/podcast.xml": ["application/rss+xml", PODCAST],
      "/social.xml": ["application/rss+xml", SOCIAL],
      "/blog.xml": ["application/rss+xml", BLOG],
      "/sounds.xml": ["application/rss+xml", SOUNDS],
      "/many.xml": ["application/rss+xml", MANY],
      "/arrivals.xml": ["application/rss+xml", ARRIVALS],
      "/docs.xml": ["application/rss+xml", DOCS],
      "/long": ["text/html", LONG],
      "/weekly.xml": ["application/rss+xml", WEEKLY],
      "/notices.html": ["text/html; charset=utf-8", NOTICES],
      "/clips.xml": ["application/rss+xml", CLIPS],
      "/gallery.xml": ["application/rss+xml", GALLERY],
      "/channel.xml": ["application/atom+xml", CHANNEL],
      "/secrets.xml": ["application/rss+xml", SECRETS],
      "/fresh.xml": ["application/rss+xml", FRESH],
      "/rows.xml": ["application/rss+xml", ROWS],
      "/clip.mp4": ["video/mp4", Buffer.alloc(0)],
      "/ep1.vtt": ["text/vtt", TRANSCRIPT],
      "/p1.png": ["image/png", PNG],
      "/p2.png": ["image/png", PNG],
      "/ep1.mp3": ["audio/mpeg", Buffer.alloc(0)],
    };
    // Media files answer byte ranges, as real hosts do (seeking needs them).
    if (req.url === "/quiet.wav") {
      const range = /bytes=(\d+)-(\d*)/.exec(req.headers.range ?? "");
      const start = range ? Number(range[1]) : 0;
      const end = range?.[2] ? Math.min(Number(range[2]), WAV.length - 1) : WAV.length - 1;
      const head = { "content-type": "audio/wav", "accept-ranges": "bytes" };
      if (!range) {
        res.writeHead(200, { ...head, "content-length": WAV.length }).end(WAV);
        return;
      }
      res
        .writeHead(206, {
          ...head,
          "content-range": `bytes ${start}-${end}/${WAV.length}`,
          "content-length": end - start + 1,
        })
        .end(WAV.subarray(start, end + 1));
      return;
    }
    const hit = routes[req.url ?? ""];
    if (hit) {
      res.writeHead(200, { "content-type": hit[0] }).end(hit[1]);
    } else {
      res.writeHead(200, { "content-type": "text/html" }).end(PAGE);
    }
  });
  await new Promise<void>((resolve) => server.listen(FEED_PORT, "127.0.0.1", resolve));
  return async () => {
    await new Promise((resolve) => server.close(resolve));
  };
}

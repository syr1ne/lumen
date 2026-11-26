// A tiny HTTP server that generates feeds and media for the end-to-end
// tests, so they never touch the internet. Every feed takes a `seed` query
// parameter that prefixes titles, so each test gets its own unique entries.
//
//   /articles.xml?seed=S&n=N   RSS with N articles
//   /podcast.xml?seed=S        podcast with audio, cover art and a WebVTT transcript (&transcript=0: none)
//   /pictures.xml?seed=S       Media RSS with images of known sizes
//   /social.xml?seed=S         short posts with images
//   /opml?seed=S               OPML with a nested folder of two feeds
//   /long.xml?seed=S           one article far taller than the window
//   /videos.xml?seed=S         YouTube-style entries: two videos and one Short
//   /media/tone.wav, /media/tone.vtt, /media/pic-N.png, /media/cover.png
//   /llm/v1/...                a fake OpenAI-compatible AI provider (see `llm`)

import { createServer } from "node:http";
import { deflateSync } from "node:zlib";

const PORT = Number(process.env.FIXTURES_PORT ?? 8478);
const BASE = `http://127.0.0.1:${PORT}`;
const DAY = 86_400_000;
// Fixed "now" so dates are stable: two days before the test run.
const now = Date.now() - 2 * DAY;

const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function rss(title, items, ns = "") {
  return `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"${ns}><channel><title>${esc(title)}</title><link>${BASE}/</link><description>Fixture feed</description>
${items.join("\n")}
</channel></rss>`;
}

function articles(seed, n) {
  const items = [];
  for (let i = 1; i <= n; i++) {
    items.push(`<item><guid>${seed}-a${i}</guid><title>${seed} article ${i}</title>
<link>${BASE}/post/${seed}/${i}</link><pubDate>${new Date(now - i * 3_600_000).toUTCString()}</pubDate>
<description>${esc(`<p>Body of ${seed} article ${i}. It mentions the word quokka${seed} for search.</p><p>Second paragraph.</p>`)}</description></item>`);
  }
  return rss(`${seed} Articles`, items);
}

function podcast(seed, transcript = true) {
  const items = [1, 2].map(
    (i) => `<item><guid>${seed}-ep${i}</guid><title>${seed} episode ${i}</title>
<link>${BASE}/ep/${seed}/${i}</link><pubDate>${new Date(now - i * DAY).toUTCString()}</pubDate>
<description>${esc(`<p>Show notes for ${seed} episode ${i}.</p>`)}</description>
<enclosure url="${BASE}/media/tone.wav?${seed}-${i}" length="88244" type="audio/wav"/>
<itunes:duration>0:10</itunes:duration>
<itunes:image href="${BASE}/media/cover.png"/>
${transcript ? `<podcast:transcript url="${BASE}/media/tone.vtt" type="text/vtt"/>` : ""}</item>`,
  );
  return rss(
    `${seed} Podcast`,
    items,
    ' xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:podcast="https://podcastindex.org/namespace/1.0"',
  );
}

function long(seed) {
  const paras = Array.from({ length: 120 }, (_, i) => `<p>${seed} paragraph ${i + 1}. ${"Lorem ipsum dolor sit amet. ".repeat(6)}</p>`).join("");
  return rss(`${seed} Long`, [
    `<item><guid>${seed}-long</guid><title>${seed} long read</title><link>${BASE}/post/${seed}/long</link>
<pubDate>${new Date(now).toUTCString()}</pubDate><description>${esc(paras + `<p>${seed} the end</p>`)}</description></item>`,
  ]);
}

function videos(seed) {
  const items = [
    ["v1", "https://www.youtube.com/watch?v=" + seed + "A1"],
    ["short", "https://www.youtube.com/shorts/" + seed + "S1"],
    ["v2", "https://www.youtube.com/watch?v=" + seed + "A2"],
  ].map(
    ([id, link], i) => `<item><guid>${seed}-${id}</guid><title>${seed} video ${id}</title><link>${link}</link>
<pubDate>${new Date(now - i * 3_600_000).toUTCString()}</pubDate>
<media:content url="${BASE}/media/pic-1.png" medium="image" width="64" height="48"/></item>`,
  );
  return rss(`${seed} Videos`, items, ' xmlns:media="http://search.yahoo.com/mrss/"');
}

function pictures(seed) {
  const sizes = [[64, 48], [48, 64], [64, 64], [80, 40], [40, 80], [60, 45]];
  const items = sizes.map(
    ([w, h], i) => `<item><guid>${seed}-p${i}</guid><title>${seed} picture ${i + 1}</title>
<link>${BASE}/pic/${seed}/${i}</link><pubDate>${new Date(now - i * 3_600_000).toUTCString()}</pubDate>
<media:content url="${BASE}/media/pic-${i}.png?w=${w}&amp;h=${h}" type="image/png" width="${w}" height="${h}"/></item>`,
  );
  return rss(`${seed} Pictures`, items, ' xmlns:media="http://search.yahoo.com/mrss/"');
}

function social(seed) {
  const items = [1, 2, 3].map(
    (i) => `<item><guid>${seed}-s${i}</guid><link>${BASE}/s/${seed}/${i}</link>
<pubDate>${new Date(now - i * 3_600_000).toUTCString()}</pubDate>
<description>${esc(`<p>${seed} post ${i}: hello from the fixture server.</p>` + (i === 1 ? `<p><img src="${BASE}/media/pic-1.png?w=64&h=48"><img src="${BASE}/media/pic-2.png?w=48&h=64"></p>` : ""))}</description></item>`,
  );
  return rss(`${seed} Social`, items);
}

function opml(seed) {
  return `<?xml version="1.0"?><opml version="2.0"><head><title>Fixture</title></head><body>
<outline text="${seed} Outer"><outline text="${seed} Inner">
<outline type="rss" text="${seed}-one" xmlUrl="${BASE}/articles.xml?seed=${seed}-one&amp;n=2"/>
<outline type="rss" text="${seed}-two" xmlUrl="${BASE}/articles.xml?seed=${seed}-two&amp;n=2"/>
</outline></outline></body></opml>`;
}

// 10 seconds of a quiet 440 Hz tone, 8 kHz mono 8-bit PCM.
function wav() {
  const rate = 8000, secs = 10, n = rate * secs;
  const b = Buffer.alloc(44 + n);
  b.write("RIFF", 0); b.writeUInt32LE(36 + n, 4); b.write("WAVE", 8);
  b.write("fmt ", 12); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22);
  b.writeUInt32LE(rate, 24); b.writeUInt32LE(rate, 28); b.writeUInt16LE(1, 32); b.writeUInt16LE(8, 34);
  b.write("data", 36); b.writeUInt32LE(n, 40);
  for (let i = 0; i < n; i++) b[44 + i] = 128 + Math.round(8 * Math.sin((2 * Math.PI * 440 * i) / rate));
  return b;
}
const WAV = wav();

const VTT = `WEBVTT

00:00:00.000 --> 00:00:03.000
<v Host>Welcome to the fixture show.

00:00:03.000 --> 00:00:06.000
<v Guest>Thanks for having me.

00:00:06.000 --> 00:00:09.500
<v Host>Let's talk about feeds.
`;

// Minimal solid-colour PNG.
const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc = (buf) => {
  let c = 0xffffffff;
  for (const x of buf) c = crcTable[(c ^ x) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};
function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type), data]);
  const c = Buffer.alloc(4); c.writeUInt32BE(crc(td));
  return Buffer.concat([len, td, c]);
}
function png(w, h, [r, g, b]) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const o = y * (w * 3 + 1) + 1 + x * 3;
    raw[o] = r; raw[o + 1] = (g + y * 2) % 256; raw[o + 2] = b;
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0)),
  ]);
}
const COLORS = [[200, 80, 60], [60, 140, 200], [90, 170, 90], [220, 180, 50], [150, 90, 200], [40, 160, 160]];

function send(res, status, type, body, extra = {}) {
  res.writeHead(status, { "content-type": type, "cache-control": "no-store", ...extra });
  res.end(body);
}

// ── Fake AI provider ────────────────────────────────────────────────────
// Answers are predictable so tests can assert on them: summaries, list and
// article translations ("[TR] "), rankings (reversed), chat with one tool
// call ("search for X"), embeddings (bag of letters) and speech (the tone).

function chatAnswer(body) {
  const msgs = body.messages ?? [];
  const system = msgs[0]?.role === "system" ? String(msgs[0].content) : "";
  const last = msgs[msgs.length - 1] ?? {};
  const text = typeof last.content === "string" ? last.content
    : (last.content ?? []).filter((p) => p.type === "text").map((p) => p.text).join("\n");
  if (system.includes("Summarise the article")) return { text: "**Fixture** summary: the entry is about testing." };
  if (system.includes("`title` and `description`")) {
    const items = JSON.parse(text);
    return { text: JSON.stringify(items.map((i) => ({ id: i.id, title: `[TR] ${i.title}`, description: i.description ? `[TR] ${i.description}` : "" }))) };
  }
  if (system.includes("<lumen-b")) return { text: text.replace(/<p>/g, "<p>[TR] ").replace(/(<lumen-b i="999999">)/, "$1[TR] ") };
  if (system.includes("Rank the entries")) {
    const ids = text.split("\n").map((l) => Number(l.split(" | ")[0])).filter((n) => n > 0);
    return { text: JSON.stringify(ids.reverse()) };
  }
  if (system.includes("short title")) return { text: "Fixture chat" };
  if (last.role === "tool") return { text: `Here is what I found: ${String(last.content).slice(0, 120)}` };
  const m = /search for (\w+)/i.exec(text);
  if (m && (body.tools ?? []).some((t) => t.function?.name === "search_entries")) {
    return { tool: { name: "search_entries", args: { query: m[1] } } };
  }
  return { text: `You said: ${text}` };
}

function llm(req, res, path, body) {
  if (path === "/llm/v1/models") return send(res, 200, "application/json", JSON.stringify({ data: [{ id: "fixture-chat" }, { id: "fixture-embed" }] }));
  if (path === "/llm/v1/embeddings") {
    const inputs = Array.isArray(body.input) ? body.input : [body.input];
    const data = inputs.map((t, index) => {
      const v = new Array(26).fill(0);
      for (const ch of String(t).toLowerCase()) { const c = ch.charCodeAt(0) - 97; if (c >= 0 && c < 26) v[c] += 1; }
      return { index, embedding: v };
    });
    return send(res, 200, "application/json", JSON.stringify({ data, usage: { prompt_tokens: 3 } }));
  }
  if (path === "/llm/v1/audio/speech") return send(res, 200, "audio/mpeg", WAV);
  if (path === "/llm/v1/audio/transcriptions") {
    return send(res, 200, "text/vtt", "WEBVTT\n\n00:00:00.000 --> 00:00:03.000\nA transcript made by the fixture.\n\n00:00:03.000 --> 00:00:06.000\nSecond line.\n");
  }
  if (path !== "/llm/v1/chat/completions") return send(res, 404, "application/json", "{}");
  const answer = chatAnswer(body);
  res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
  const chunk = (o) => res.write(`data: ${JSON.stringify({ model: "fixture-chat", ...o })}\n\n`);
  if (answer.tool) {
    chunk({ choices: [{ delta: { tool_calls: [{ index: 0, id: "call_1", function: { name: answer.tool.name, arguments: JSON.stringify(answer.tool.args) } }] }, finish_reason: "tool_calls" }] });
  } else {
    const words = answer.text.match(/\S+\s*/g) ?? [answer.text];
    for (const w of words) chunk({ choices: [{ delta: { content: w } }] });
    chunk({ choices: [{ delta: {}, finish_reason: "stop" }] });
  }
  chunk({ choices: [], usage: { prompt_tokens: 20, completion_tokens: 8 } });
  res.end("data: [DONE]\n\n");
}

// Webhook receiver: POST /hook/<name> stores the last body; GET returns it.
const hooks = new Map();

createServer((req, res) => {
  const url = new URL(req.url, BASE);
  if (url.pathname.startsWith("/llm/")) {
    let raw = "";
    req.on("data", (c) => (raw += c));
    req.on("end", () => {
      let body = {};
      try { body = raw ? JSON.parse(raw) : {}; } catch { /* not JSON */ }
      llm(req, res, url.pathname, body);
    });
    return;
  }
  if (url.pathname.startsWith("/hook/")) {
    if (req.method === "POST") {
      let body = "";
      req.on("data", (c) => (body += c));
      req.on("end", () => {
        hooks.set(url.pathname, { body, headers: req.headers });
        send(res, 200, "application/json", "{}");
      });
      return;
    }
    return send(res, 200, "application/json", JSON.stringify(hooks.get(url.pathname) ?? null));
  }
  const seed = url.searchParams.get("seed") ?? "x";
  const p = url.pathname;
  if (p === "/articles.xml") return send(res, 200, "application/rss+xml", articles(seed, Number(url.searchParams.get("n") ?? 5)));
  if (p === "/podcast.xml") return send(res, 200, "application/rss+xml", podcast(seed, url.searchParams.get("transcript") !== "0"));
  if (p === "/pictures.xml") return send(res, 200, "application/rss+xml", pictures(seed));
  if (p === "/social.xml") return send(res, 200, "application/rss+xml", social(seed));
  if (p === "/long.xml") return send(res, 200, "application/rss+xml", long(seed));
  if (p === "/videos.xml") return send(res, 200, "application/rss+xml", videos(seed));
  if (p === "/opml") return send(res, 200, "text/x-opml", opml(seed));
  if (p === "/listing") {
    const items = [1, 2, 3].map((i) => `<li class="item"><a href="/post/${seed}/${i}">${seed} listed ${i}</a></li>`).join("");
    return send(res, 200, "text/html; charset=utf-8", `<html><head><title>${seed} listing</title></head><body><ul>${items}</ul></body></html>`);
  }
  if (p === "/media/tone.vtt") return send(res, 200, "text/vtt", VTT);
  if (p === "/media/tone.wav") {
    const range = /bytes=(\d+)-(\d*)/.exec(req.headers.range ?? "");
    if (range) {
      const start = Number(range[1]);
      const end = range[2] ? Number(range[2]) : WAV.length - 1;
      return send(res, 206, "audio/wav", WAV.subarray(start, end + 1), {
        "accept-ranges": "bytes",
        "content-range": `bytes ${start}-${end}/${WAV.length}`,
      });
    }
    return send(res, 200, "audio/wav", WAV, { "accept-ranges": "bytes" });
  }
  const pic = /^\/media\/pic-(\d+)\.png$/.exec(p);
  if (pic) {
    const w = Number(url.searchParams.get("w") ?? 64), h = Number(url.searchParams.get("h") ?? 48);
    return send(res, 200, "image/png", png(w, h, COLORS[Number(pic[1]) % COLORS.length]));
  }
  if (p === "/media/cover.png") return send(res, 200, "image/png", png(64, 64, [30, 120, 100]));
  if (p.startsWith("/post/") || p.startsWith("/ep/") || p.startsWith("/pic/") || p.startsWith("/s/")) {
    return send(res, 200, "text/html", `<html><body><article><h1>${esc(p)}</h1><p>Fixture page.</p></article></body></html>`);
  }
  if (p === "/health") return send(res, 200, "text/plain", "ok");
  send(res, 404, "text/plain", "not found");
}).listen(PORT, "127.0.0.1", () => console.log(`fixtures on ${BASE}`));

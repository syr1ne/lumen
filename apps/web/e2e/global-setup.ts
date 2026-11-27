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

const PAGE = `<!doctype html><html><head><title>E2E Gazette</title>
<link rel="alternate" type="application/rss+xml" title="E2E Gazette" href="/feed.xml"></head>
<body>The gazette.</body></html>`;

export default async function globalSetup() {
  const server = createServer((req, res) => {
    if (req.url === "/feed.xml") {
      res.writeHead(200, { "content-type": "application/rss+xml" }).end(FEED);
    } else {
      res.writeHead(200, { "content-type": "text/html" }).end(PAGE);
    }
  });
  await new Promise<void>((resolve) => server.listen(FEED_PORT, "127.0.0.1", resolve));
  return async () => {
    await new Promise((resolve) => server.close(resolve));
  };
}

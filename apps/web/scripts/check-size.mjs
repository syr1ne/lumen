// Initial JS budget (docs/PERFORMANCE.md): the scripts index.html loads,
// gzipped, must stay at or under 200 KB.
import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";

const BUDGET = 200 * 1024;
const dist = new URL("../dist/", import.meta.url);
const html = readFileSync(new URL("index.html", dist), "utf8");
const srcs = [
  ...html.matchAll(/<(?:script[^>]+src|link[^>]+rel="modulepreload"[^>]+href)="\/?([^"]+\.js)"/g),
].map((m) => m[1]);
if (srcs.length === 0) throw new Error("no scripts found in dist/index.html");
let total = 0;
for (const src of new Set(srcs)) {
  const size = gzipSync(readFileSync(new URL(src, dist))).length;
  total += size;
  console.log(`${src}: ${(size / 1024).toFixed(1)} KB gzip`);
}
console.log(`initial JS: ${(total / 1024).toFixed(1)} KB gzip (budget ${BUDGET / 1024} KB)`);
if (total > BUDGET) process.exit(1);

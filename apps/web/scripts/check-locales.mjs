// Fails when the locale files don't have exactly the same keys, or a value is
// empty. English (en.json) is the reference.
import { readFileSync } from "node:fs";

const dir = new URL("../locales/", import.meta.url);
const load = (name) => JSON.parse(readFileSync(new URL(`${name}.json`, dir), "utf8"));
const en = load("en");
let failed = false;
for (const name of ["en", "zh-CN", "ja"]) {
  const cat = load(name);
  const missing = Object.keys(en).filter((k) => !(k in cat));
  const extra = Object.keys(cat).filter((k) => !(k in en));
  const empty = Object.entries(cat)
    .filter(([, v]) => typeof v !== "string" || v.trim() === "")
    .map(([k]) => k);
  for (const [what, keys] of [
    ["missing", missing],
    ["not in en.json", extra],
    ["empty", empty],
  ]) {
    if (keys.length) {
      failed = true;
      console.error(`${name}.json: ${what}: ${keys.join(", ")}`);
    }
  }
}
if (failed) process.exit(1);
console.log(`locales OK (${Object.keys(en).length} keys in en, zh-CN, ja)`);

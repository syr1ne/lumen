// Fails when src/api/schema.d.ts is not what openapi-typescript generates
// from apps/server/openapi.json (run `pnpm gen:api` after a server change).
import { execFileSync, execSync } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

execSync("pnpm --dir tools/openapi install --frozen-lockfile --silent", { stdio: "inherit" });
const out = join(mkdtempSync(join(tmpdir(), "lumen-api-")), "schema.d.ts");
execFileSync("tools/openapi/node_modules/.bin/openapi-typescript", ["../server/openapi.json", "-o", out], {
  stdio: "ignore",
});
const committed = readFileSync(new URL("../src/api/schema.d.ts", import.meta.url), "utf8");
if (readFileSync(out, "utf8") !== committed) {
  console.error("src/api/schema.d.ts is stale: run `pnpm gen:api`");
  process.exit(1);
}
console.log("API types match openapi.json");

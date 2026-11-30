#!/usr/bin/env node
// Removes build output and installed dependencies so the next `pnpm install:all` starts from nothing:
// Rust `target/`, every `node_modules`, and the Studio and docs-site build folders.
// Not touched: sources, lock files, crates/kaanal-server/ui-dist (the embedded Studio bundle: rebuild it
// with `cd ui && pnpm build`), `.kaanal/`, `internal/`.
//
//   node scripts/clean.mjs         remove them
//   node scripts/clean.mjs --dry   only list what would go
//
// Stop any running kaanal first: Windows will not delete target/debug/kaanal.exe while it runs.

import { existsSync, rmSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// a fixed list, never built from input
const TARGETS = [
  "target",
  "target-review",
  "node_modules",
  "ui/node_modules",
  "ui/dist",
  "site/node_modules",
  "site/dist",
  "site/.astro",
  "site/public/schema",
];

const dry = process.argv.includes("--dry");
let failed = 0;
for (const rel of TARGETS) {
  const dir = path.join(ROOT, rel);
  if (!existsSync(dir)) continue;
  if (dry) {
    console.log(`would remove ${rel}`);
    continue;
  }
  try {
    rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
    console.log(`removed ${rel}`);
  } catch (e) {
    failed++;
    console.error(`clean: could not remove ${rel}: ${e.message} (is kaanal or a dev server still running?)`);
  }
}
console.log(dry ? "dry run: nothing was removed" : failed ? `done with ${failed} failure(s)` : "clean");
process.exit(failed ? 1 : 0);

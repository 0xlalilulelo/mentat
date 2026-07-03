// Convert authored card packs (docs/packs/*.yaml) into the JSON the Rust core
// imports (Impl. Update v1.5, CR-1/CR-2: author in YAML, convert to JSON, parse
// with serde_json — the same pipeline as the curriculum seed). Run before
// dev/build so the bundled Tauri resources are always up to date.
import { readFileSync, writeFileSync, mkdirSync, readdirSync, existsSync } from "node:fs";
import { basename, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const srcDir = resolve(root, "docs/packs");
const outDir = resolve(root, "src-tauri/resources/packs");

mkdirSync(outDir, { recursive: true });

const files = existsSync(srcDir)
  ? readdirSync(srcDir).filter((f) => f.endsWith(".yaml") || f.endsWith(".yml"))
  : [];
for (const file of files) {
  const data = parse(readFileSync(resolve(srcDir, file), "utf8"));
  if (!data?.pack || !Array.isArray(data?.cards)) {
    throw new Error(`[packs] ${file} is not a card pack (missing pack/cards)`);
  }
  const out = resolve(outDir, `${data.pack}.json`);
  writeFileSync(out, JSON.stringify(data));
  console.log(`[packs] ${data.pack}: ${data.cards.length} cards -> ${out}`);
}
if (files.length === 0) console.log("[packs] no packs in docs/packs, nothing to do");

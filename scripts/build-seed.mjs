// Convert the hand-authored curriculum YAML into the JSON the Rust core imports
// (PRD §5.5: author in YAML, convert to JSON, parse with serde_json). Run before
// dev/build so the bundled Tauri resource is always up to date.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { formatFindings, lintSeed } from "./seed-lint.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const src = resolve(root, "docs/mentat-curriculum-seed-v5.yaml");
const out = resolve(root, "src-tauri/resources/mentat-curriculum.json");

const data = parse(readFileSync(src, "utf8"));

// Refuse to bundle a seed whose chapter lists contain non-chapters (covers,
// scan file names, garbled text...). Repair with: node scripts/seed-fix.mjs
const findings = lintSeed(data);
if (findings.length > 0) {
  console.error(`[seed] ${findings.length} chapter-list problem(s) in ${src}:`);
  console.error(formatFindings(findings));
  console.error("[seed] fix them by hand or run: node scripts/seed-fix.mjs");
  process.exit(1);
}

const tracks = Array.isArray(data?.tracks) ? data.tracks.length : 0;
const phases = Array.isArray(data?.phases) ? data.phases.length : 0;
let modules = 0;
let units = 0;
let subunits = 0;
for (const t of data?.tracks ?? []) {
  for (const m of t.modules ?? []) {
    modules += 1;
    for (const u of m.units ?? []) {
      units += 1;
      subunits += (u.subunits ?? []).length;
    }
  }
}

mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify(data, null, 2));
console.log(
  `[seed] ${tracks} tracks, ${modules} modules, ${units} units, ${subunits} sub-units, ${phases} phases -> ${out}`,
);

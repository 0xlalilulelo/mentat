// Remove non-chapter entries from the curriculum seed's chapter lists, editing
// only the affected lines so the hand-authored YAML keeps its formatting and
// comments. Run:  node scripts/seed-fix.mjs [--dry-run] [--drop-list "<unit name>"]...
//
// --drop-list removes a unit's whole chapter list (the book is then tracked as
// one item). Use it when a list is beyond repair, e.g. made-up bookmark labels.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isMap, isScalar, isSeq, parse, parseDocument } from "yaml";
import { formatFindings, lintSeed, repairList } from "./seed-lint.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const seedPath = resolve(root, "docs/mentat-curriculum-seed-v5.yaml");

const args = process.argv.slice(2);
const dryRun = args.includes("--dry-run");
const dropLists = new Set(args.flatMap((a, i) => (a === "--drop-list" ? [args[i + 1]] : [])));

const source = readFileSync(seedPath, "utf8");
const eol = source.includes("\r\n") ? "\r\n" : "\n";
const lines = source.split(eol);
const lineStarts = lines.reduce((acc, line) => [...acc, acc[acc.length - 1] + line.length + eol.length], [0]);
const lineOf = (offset) => {
  let lo = 0;
  let hi = lineStarts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (lineStarts[mid] <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo;
};

const doc = parseDocument(source);
/** line index -> replacement text, or null to delete the line */
const edits = new Map();
const report = [];

const unitsOf = (doc) =>
  (doc.get("tracks")?.items ?? []).flatMap((track) =>
    (track.get("modules")?.items ?? []).flatMap((module) => module.get("units")?.items ?? []),
  );

for (const unit of unitsOf(doc)) {
  if (!isMap(unit)) continue;
  const pair = unit.items.find((p) => isScalar(p.key) && p.key.value === "subunits");
  if (!pair) continue;
  const unitName = String(unit.get("name"));
  const keyLine = lineOf(pair.key.range[0]);
  const seq = pair.value;
  const items = isSeq(seq) ? seq.items : [];
  const dropAll = dropLists.has(unitName);
  const { keep } = dropAll ? { keep: items.map(() => null) } : repairList(items.map((i) => i.value));

  items.forEach((item, i) => {
    if (keep[i] === item.value) return;
    const line = lineOf(item.range[0]);
    if (lineOf(item.range[1]) !== line || !/^\s*- /.test(lines[line])) {
      throw new Error(`unexpected layout at line ${line + 1}: ${lines[line]}`);
    }
    const indent = lines[line].match(/^\s*/)[0];
    edits.set(line, keep[i] === null ? null : `${indent}- ${JSON.stringify(keep[i])}`);
    report.push(`  ${keep[i] === null ? "drop " : "clean"} ${unitName} › ${JSON.stringify(String(item.value)).slice(0, 70)}`);
  });

  if (keep.every((k) => k === null)) {
    // Nothing left: remove the key too, so the unit is tracked as one item.
    edits.set(keyLine, null);
    report.push(`  list removed: ${unitName}`);
  }
}

for (const name of dropLists) {
  if (!report.some((r) => r === `  list removed: ${name}`)) {
    throw new Error(`--drop-list: no chapter list found for unit "${name}"`);
  }
}

const fixed = lines.flatMap((line, i) => (edits.has(i) ? (edits.get(i) === null ? [] : [edits.get(i)]) : [line])).join(eol);
const remaining = lintSeed(parse(fixed));

console.log(report.join("\n"));
console.log(`[seed-fix] ${edits.size} line(s) changed; ${remaining.length} finding(s) remain`);
if (remaining.length) console.log(formatFindings(remaining));
if (!dryRun) writeFileSync(seedPath, fixed);

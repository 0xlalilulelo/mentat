// Copy pdf.js runtime assets into public/ so the in-app PDF reader can decode
// every PDF offline. pdf.js loads these lazily by URL:
//   - wasm/          JBIG2 + OpenJPEG (JPEG 2000) image decoders, QCMS colour.
//                    Scanned books (glyphless OCR + JPX/JBIG2 page images) render
//                    blank without these — the reason a scan showed no text.
//   - standard_fonts substitute glyphs for non-embedded standard-14 fonts.
//   - cmaps/         CID/CJK character maps.
//   - iccs/          ICC colour profiles.
// Bundled from node_modules (offline; no CDN). Run before dev/build.
import { cpSync, mkdirSync, existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const src = resolve(root, "node_modules/pdfjs-dist");
const out = resolve(root, "public/pdfjs");

const DIRS = ["wasm", "standard_fonts", "cmaps", "iccs"];

mkdirSync(out, { recursive: true });
let copied = 0;
for (const d of DIRS) {
  const from = resolve(src, d);
  if (!existsSync(from)) {
    console.warn(`[pdfjs] missing ${d} in pdfjs-dist — skipped`);
    continue;
  }
  cpSync(from, resolve(out, d), { recursive: true });
  copied += 1;
}
console.log(`[pdfjs] copied ${copied}/${DIRS.length} asset dirs -> ${out}`);

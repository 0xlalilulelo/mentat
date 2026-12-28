// Checks the curriculum seed's chapter lists ("sub-units") for entries that are
// not chapters at all. The lists were extracted from book files' own tables of
// contents, which also carry covers, copyright pages, scan file names and, for
// broken files, binary garbage. A friend's reading plan must not include those.
//
// Used by build-seed.mjs (the build fails on any finding) and runnable directly:
//   node scripts/seed-lint.mjs          report
//   node scripts/seed-lint.mjs --fix    remove flagged lines from the YAML

/** Whole-title matches for pages that are not reading material. */
const FRONT_BACK_MATTER = [
  /^(the\s+)?(front|back|inside)?\s*cover(\s+(page|image|art))?$/,
  /^(half[\s-]?)?tit+le(\s+page)?$/,
  /^copyright(\s+(page|notice|information|and permissions))?$/,
  /^((table|list)\s+of\s+|brief\s+|detailed\s+)?contents$/,
  /^(general\s+|subject\s+|name\s+)?index(\s+of\s+.+)?$/,
  /^list\s+of\s+(illustrations|figures|maps|tables|plates|abbreviations)$/,
  /^(photo|photographic|illustration|image|art|picture)\s+credits$/,
  /^(series\s+page|editorial\s+board|back\s+ad|newsletter\s+sign[\s-]?up)$/,
  /^end\s+user\s+licen[sc]e\s+agreement$/,
  /^dedication$/,
  /^about\s+the\s+(author|authors|publisher|translator|editor|type)$/,
  /^(also|other\s+(books|works)|books)\s+by\b.*$/,
  /^titles\s+of\s+related\s+interest\b.*$/,
  /^(praise|advance\s+praise|acclaim)\s+for\b.*$/,
  /^(colophon|frontispiece|imprint|endpapers?|advertisements?)$/,
];

const FILE_NAME = /\.(pdf|epub|mobi|azw3?|x?html?|xml|opf|ncx|jpe?g|png|gif|txt|docx?)$/i;
// Labels a PDF tool or a downloader made up, not ones an author wrote.
const PLACEHOLDER = /^(download|binder|img|image|fm|scan|page|doc|document|untitled|unknown)\s*(\d+|\(\d+\))?$/i;
const BARE_NUMBER = /^\d+$/;
const ROMAN = /^(?=[ivxlcdm])m{0,3}(cm|cd|d?c{0,3})(xc|xl|l?x{0,3})(ix|iv|v?i{0,3})$/i;

// Control characters never belong in a title.
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;
// The seed is written in Latin and Greek script; these ranges only ever appear
// when a broken file's bytes were decoded as text.
const UNEXPECTED_SCRIPT =
  /[\u0700-\u08ff\u1100-\u11ff\u2e80-\u9fff\ua000-\ud7ff\ue000-\uf8ff\ufe00-\ufe0f\ufff0-\uffff]/u;
const ORDINARY = /[\p{L}\p{N}\s.,:;'"’‘“”()\-–—&?!/[\]§%+#*…]/u;
const GREEK = /[\u0370-\u03ff\u1f00-\u1fff]/u;
const MAX_SYMBOL_SHARE = 0.12;
const MAX_ACCENTED_SHARE = 0.3;
const MIN_LENGTH_FOR_SHARE_CHECK = 8;

function isGarbled(text) {
  if (CONTROL.test(text) || UNEXPECTED_SCRIPT.test(text)) return true;
  const chars = [...text];
  if (chars.length < MIN_LENGTH_FOR_SHARE_CHECK) return false;
  const symbols = chars.filter((c) => !ORDINARY.test(c)).length;
  if (symbols / chars.length > MAX_SYMBOL_SHARE) return true;
  // Mojibake reads as a run of accented Latin letters; real titles (even French
  // or German ones) carry only a few. Greek text is exempt.
  const letters = chars.filter((c) => /\p{L}/u.test(c) && !GREEK.test(c));
  const accented = letters.filter((c) => c.charCodeAt(0) > 0x7f).length;
  return letters.length > 0 && accented / letters.length > MAX_ACCENTED_SHARE;
}

/**
 * @param {unknown} name a sub-unit entry from the seed
 * @returns {string | null} why it is not a chapter title, or null if it is fine
 */
export function lintSubunit(name) {
  if (typeof name !== "string") return "not text";
  const text = name.trim();
  if (text === "") return "empty";
  if (isGarbled(text)) return "garbled text";
  if (FILE_NAME.test(text)) return "file name";
  if (PLACEHOLDER.test(text)) return "placeholder label";
  const normalized = text.toLowerCase().replace(/\s+/g, " ");
  if (FRONT_BACK_MATTER.some((re) => re.test(normalized))) return "front/back matter";
  return null;
}

/** True for "12" or "IV": only meaningful as part of a numbered run. */
export function isBareNumber(name) {
  if (typeof name !== "string") return false;
  const text = name.trim();
  return BARE_NUMBER.test(text) || ROMAN.test(text);
}

/**
 * A chapter list like "I, II, III…" is real structure, so bare numbers are
 * accepted when they sit in a run. A lone number among titled chapters is a
 * stray page label.
 */
function isStrayNumber(list, index) {
  return (
    isBareNumber(list[index]) &&
    !isBareNumber(list[index - 1]) &&
    !isBareNumber(list[index + 1])
  );
}

/**
 * @typedef {{track: string, module: string, unit: string, index: number, name: string, reason: string}} Finding
 * @param {any} seed the parsed curriculum seed
 * @returns {Finding[]}
 */
export function lintSeed(seed) {
  const findings = [];
  for (const track of seed?.tracks ?? []) {
    for (const module of track.modules ?? []) {
      for (const unit of module.units ?? []) {
        if (!("subunits" in unit)) continue;
        const where = { track: track.name, module: module.name, unit: unit.name };
        const list = unit.subunits ?? [];
        if (list.length === 0) {
          findings.push({ ...where, index: -1, name: "", reason: "empty sub-unit list" });
        }
        list.forEach((name, index) => {
          const reason = lintSubunit(name) ?? (isStrayNumber(list, index) ? "bare number" : null);
          if (reason) findings.push({ ...where, index, name: String(name), reason });
        });
      }
    }
  }
  return findings;
}

export function formatFindings(findings) {
  return findings
    .map((f) => `  [${f.reason}] ${f.track} › ${f.unit} › ${JSON.stringify(f.name)}`)
    .join("\n");
}

// ---- repair ---------------------------------------------------------------

/** A title with stray control characters removed (NUL padding and the like). */
export function stripControlCharacters(name) {
  return name.replace(/[\u0000-\u001f\u007f-\u009f]/g, "").trim();
}

/**
 * Decide what to do with each entry of one chapter list.
 * @param {unknown[]} list
 * @returns {{keep: (string | null)[], changed: boolean}} per entry: the title to
 *   keep (possibly cleaned), or null to drop it
 */
export function repairList(list) {
  // Pass 1: clean what can be cleaned, drop what is not a title.
  const cleaned = list.map((name) => {
    const reason = lintSubunit(name);
    if (reason === null) return name;
    if (reason === "garbled text" && typeof name === "string") {
      const stripped = stripControlCharacters(name);
      if (stripped !== name && lintSubunit(stripped) === null) return stripped;
    }
    return null;
  });
  // Pass 2: with the junk gone, drop numbers left standing alone.
  const survivors = cleaned.filter((n) => n !== null);
  const stray = new Set(survivors.filter((_, i) => isStrayNumber(survivors, i)));
  const keep = cleaned.map((n) => (n !== null && stray.has(n) ? null : n));
  return { keep, changed: keep.some((n, i) => n !== list[i]) };
}

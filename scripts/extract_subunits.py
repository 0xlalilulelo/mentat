#!/usr/bin/env python3
# =============================================================================
# extract_subunits.py  —  Mentat curriculum chapter/section extractor  (v2)
# =============================================================================
# Walks your book folder, reads each work's EMBEDDED table of contents, and
# writes chapter/section "sub-units" you can fold into the curriculum seed.
# Optionally matches each file to a unit in your seed YAML.
#
# Reads only each file's STRUCTURE (the TOC: chapter titles + positions).
# It does NOT extract, copy, or store book text. Copyright-safe and fast.
#
# ---- What changed in v2 -----------------------------------------------------
#   1. ADAPTIVE DEPTH. Instead of one fixed MAX_DEPTH for every book, the depth
#      is chosen per-book to land near chapter granularity: it starts at the
#      top level and only descends when a level is too sparse (e.g. a textbook
#      whose top level is just "Part I/II/III"), and stops before a level
#      explodes into hundreds of sub-entries. Tune with the DEPTH_* knobs.
#   2. HARD-FAILS if SEED_PATH is set but PyYAML is missing — the old version
#      silently skipped matching and wrote JSON, which looked like a path bug.
#   3. STRONGER CLEANING. Space-insensitive front/back-matter filter (catches
#      "Title Page", "Titlepage", "Cover Page", Gutenberg/transcriber lines,
#      etc.), title-divider removal, de-duplication, and redundant-number drop.
#   4. AUTHOR-AWARE MATCHER with greedy 1:1 assignment. Splits "Title - Author"
#      filenames and requires an author OR a strong title match, then assigns
#      each file to a DISTINCT unit (multi-volume units — those whose name
#      contains "Vol" — may take several files). Kills the title-token false
#      positives the old Jaccard matcher produced.
#
# ---- Dependencies -----------------------------------------------------------
#   pip install pymupdf pyyaml
#     - pyyaml   : REQUIRED if SEED_PATH is set (reads the seed, writes YAML).
#     - pymupdf  : reading PDF outlines (skip only if you have no PDFs).
#   EPUB parsing uses only the Python standard library.
#
# ---- Usage ------------------------------------------------------------------
#   1. Edit CONFIG below (BOOKS_DIR, SEED_PATH).
#   2. python extract_subunits.py
#   3. Review:  subunits.yaml        (chapter lists, keyed by matched unit)
#               coverage_report.tsv  (per-book status; open in Excel)
#   Books flagged NO_TOC have no embedded outline (often scanned PDFs).
#   Books flagged TOO_GRANULAR have a pathological flat outline (hundreds of
#   top-level entries) — handle those manually.
# =============================================================================

import os, sys, json, zipfile, posixpath, difflib, re
import xml.etree.ElementTree as ET
from pathlib import Path

# ============================ CONFIG =========================================
BOOKS_DIR       = r"D:\mentat\curriculum book list"                  # folder to scan (recursively)
SEED_PATH       = r"D:\mentat\docs\mentat-curriculum-seed-v2.yaml"   # "" = skip matching
OUT_DIR         = r""                                               # "" = write next to this script

# Adaptive-depth controls (replace the old fixed MAX_DEPTH):
ABS_MAX_DEPTH        = 4    # never descend past this TOC level, whatever happens
DEPTH_MIN_DIVISIONS  = 3    # if a level yields fewer than this (after cleaning), try one level deeper
DEPTH_MAX_DIVISIONS  = 120  # never descend into a level that would exceed this; flag if even level 1 does

MATCH_AUTHOR_TITLE_MIN = 0.34  # title overlap needed when the author also matches
MATCH_TITLE_ONLY_MIN   = 0.80  # title overlap needed when the author does NOT match
DROP_FRONTMATTER       = True
# =============================================================================

try:
    import yaml
    HAVE_YAML = True
except ImportError:
    HAVE_YAML = False

try:
    import fitz  # PyMuPDF
    HAVE_FITZ = True
except ImportError:
    HAVE_FITZ = False


# ----------------------------- text helpers ----------------------------------
STOP = set("the a an of and or to in on for with from into de la el his her vol volume "
           "new revised edition translated trans ed eds selected complete works book "
           "books part parts second third".split())

# Front/back-matter and ebook-artifact titles to drop (compared space-insensitively).
_BLOCK_PHRASES = [
    "cover", "cover page", "title", "title page", "titlepage", "half title", "frontispiece",
    "copyright", "copyright page", "uncopyright", "contents", "table of contents", "toc",
    "index", "indexes", "name index", "subject index", "general index", "dedication",
    "dedication page", "epigraph", "acknowledgments", "acknowledgements", "foreword",
    "preface", "prologue", "introduction", "bibliography", "select bibliography",
    "bibliographical note", "further reading", "notes", "endnotes", "note", "abbreviations",
    "chronology", "dates", "glossary", "maps", "illustrations", "figures", "plates",
    "references", "sources", "credits", "permissions", "colophon", "imprint",
    "about the author", "about the publisher", "also by",
]

def lname(tag: str) -> str:
    """Local XML tag name without namespace."""
    return tag.rsplit("}", 1)[-1].lower()

def norm(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", (s or "").lower()).strip()

def n2(s: str) -> str:
    """Normalize with ALL non-alphanumerics removed (space-insensitive key)."""
    return re.sub(r"[^a-z0-9]", "", (s or "").lower())

def toks(s: str):
    return [w for w in norm(s).split() if w not in STOP and len(w) > 1]

def clean_div(title: str) -> str:
    return re.sub(r"\s+", " ", (title or "").strip())

_BLOCK = {n2(p) for p in _BLOCK_PHRASES}

def clean_divisions(divs, unit_title_tokens=None):
    """Drop front/back-matter, title-dividers, duplicates, and redundant bare numbers."""
    tt = unit_title_tokens or set()
    out = []
    for d in divs:
        d = clean_div(d)
        z, nd = n2(d), norm(d)
        if not z:
            continue
        dt = set(w for w in nd.split() if w not in STOP and len(w) > 1)
        if any(ch.isdigit() for ch in d):           # numbered entries are kept...
            if dt and dt <= tt:                      # ...unless they are just the work title again
                continue
            out.append(d)
            continue
        if DROP_FRONTMATTER and (z in _BLOCK or nd.startswith("list of")
                                 or "gutenberg" in z or "transcriber" in z):
            continue
        if dt and dt <= tt:                          # title-divider (e.g. "THE CONFESSIONS")
            continue
        out.append(d)
    # exact de-dup, preserve order
    seen, dd = set(), []
    for d in out:
        k = norm(d)
        if k not in seen:
            seen.add(k); dd.append(d)
    # if there are >=3 real (named) entries, drop bare-integer entries as redundant numbering
    named = [d for d in dd if not d.strip().isdigit()]
    return named if len(named) >= 3 else dd


# ----------------------------- adaptive depth --------------------------------
def choose_depth(toc):
    """Pick a TOC depth that lands near chapter granularity.

    `toc` is a list of (level, title). Returns the chosen depth (>=1), or 0 if empty.
    Strategy: start at level 1; descend only while the current level is too sparse
    (after cleaning) AND the next level would not exceed DEPTH_MAX_DIVISIONS.
    """
    if not toc:
        return 0
    maxlvl = min(ABS_MAX_DEPTH, max(l for l, _ in toc))

    def cleaned_count(d):
        return len(clean_divisions([t for (l, t) in toc if l <= d]))

    d = 1
    while d < maxlvl:
        if cleaned_count(d) >= DEPTH_MIN_DIVISIONS:
            break
        if cleaned_count(d + 1) > DEPTH_MAX_DIVISIONS:
            break
        d += 1
    return d

def divisions_at(toc, depth):
    return [t for (l, t) in toc if l <= depth]


# ----------------------------- EPUB ------------------------------------------
def _opf_path(zf: zipfile.ZipFile) -> str:
    root = ET.fromstring(zf.read("META-INF/container.xml"))
    for el in root.iter():
        if lname(el.tag) == "rootfile" and el.get("full-path"):
            return el.get("full-path")
    raise ValueError("no rootfile in container.xml")

def _resolve(base_opf: str, href: str) -> str:
    href = href.split("#", 1)[0]
    return posixpath.normpath(posixpath.join(posixpath.dirname(base_opf), href))

def _epub_nav_toc(zf, opf_path, manifest):
    """EPUB3 nav document. Returns full (depth, title) list up to ABS_MAX_DEPTH."""
    nav_item = next((m for m in manifest.values()
                     if "nav" in (m.get("properties") or "")), None)
    if not nav_item:
        return None
    root = ET.fromstring(zf.read(_resolve(opf_path, nav_item["href"])))
    target = None
    for el in root.iter():
        if lname(el.tag) == "nav":
            etype = next((v for k, v in el.attrib.items() if lname(k) == "type"), "")
            if etype == "toc":
                target = el; break
    if target is None:
        return None
    out = []
    def walk(ol, depth):
        for li in [c for c in ol if lname(c.tag) == "li"]:
            a = next((c for c in li if lname(c.tag) in ("a", "span")), None)
            if a is not None:
                txt = clean_div("".join(a.itertext()))
                if txt:
                    out.append((depth, txt))
            child = next((c for c in li if lname(c.tag) == "ol"), None)
            if child is not None and depth < ABS_MAX_DEPTH:
                walk(child, depth + 1)
    top = next((c for c in target if lname(c.tag) == "ol"), None)
    if top is None:
        return None
    walk(top, 1)
    return out

def _epub_ncx_toc(zf, opf_path, manifest):
    """EPUB2 toc.ncx. Returns full (depth, title) list up to ABS_MAX_DEPTH."""
    ncx_item = next((m for m in manifest.values()
                     if m.get("media-type") == "application/x-dtbncx+xml"), None)
    if not ncx_item:
        return None
    root = ET.fromstring(zf.read(_resolve(opf_path, ncx_item["href"])))
    navmap = next((el for el in root.iter() if lname(el.tag) == "navmap"), None)
    if navmap is None:
        return None
    out = []
    def walk(node, depth):
        for np in [c for c in node if lname(c.tag) == "navpoint"]:
            label = next((c for c in np if lname(c.tag) == "navlabel"), None)
            txt = ""
            if label is not None:
                t = next((c for c in label if lname(c.tag) == "text"), None)
                txt = clean_div("".join(t.itertext())) if t is not None else ""
            if txt:
                out.append((depth, txt))
            if depth < ABS_MAX_DEPTH:
                walk(np, depth + 1)
    walk(navmap, 1)
    return out

def extract_epub_toc(path: Path):
    with zipfile.ZipFile(path) as zf:
        opf_path = _opf_path(zf)
        opf_root = ET.fromstring(zf.read(opf_path))
        manifest = {}
        for el in opf_root.iter():
            if lname(el.tag) == "item":
                manifest[el.get("id")] = {"href": el.get("href"),
                                          "media-type": el.get("media-type"),
                                          "properties": el.get("properties")}
        toc = _epub_nav_toc(zf, opf_path, manifest) or _epub_ncx_toc(zf, opf_path, manifest)
        title = None
        for el in opf_root.iter():
            if lname(el.tag) == "title":
                title = clean_div("".join(el.itertext())); break
    return toc or [], title


# ----------------------------- PDF -------------------------------------------
def extract_pdf_toc(path: Path):
    if not HAVE_FITZ:
        return None, None  # signal: cannot process
    doc = fitz.open(path)
    raw = doc.get_toc(simple=True)  # [[level, title, page], ...] — all levels
    title = (doc.metadata or {}).get("title") or None
    doc.close()
    toc = [(lvl, clean_div(t)) for (lvl, t, _pg) in raw
           if lvl <= ABS_MAX_DEPTH and clean_div(t)]
    return toc, (clean_div(title) if title else None)


# ----------------------------- seed matching ---------------------------------
def load_seed_units(seed_path: str):
    if not seed_path:
        return []
    if not HAVE_YAML:  # should never reach here: main() hard-fails earlier
        return []
    with open(seed_path, "r", encoding="utf-8") as f:
        seed = yaml.safe_load(f)
    units = []
    for track in seed.get("tracks", []):
        for mod in track.get("modules", []):
            for unit in mod.get("units", []):
                res = unit.get("resource") or {}
                if not res:
                    continue  # practice units with no book never match a file
                ttoks = set(toks(res.get("title")))
                atoks = set(w for w in toks(res.get("author")) if len(w) > 2)
                units.append({"name": unit.get("name", ""),
                              "title_tokens": ttoks,
                              "author_tokens": atoks,
                              "multivol": bool(re.search(r"\bvol", unit.get("name", ""), re.I))})
    return units

def _split_meta(stem: str):
    """Split a 'Title - Author' / 'Title -- Author' filename stem."""
    for sep in (" -- ", " - "):
        if sep in stem:
            left, right = stem.rsplit(sep, 1)
            return left, right
    return stem, ""

def rank_units(stem: str, units):
    """Return up to 5 (author_match, title_score, unit_name) candidates, best first."""
    tpart, apart = _split_meta(stem)
    bt = set(toks(tpart))
    ba = set(toks(apart)) or set(toks(stem))
    scored = []
    for u in units:
        tt = u["title_tokens"]
        if not tt:
            continue
        inter = len(bt & tt)
        ts = max(inter / max(1, len(tt)), inter / max(1, len(bt)))
        am = 1 if (u["author_tokens"] and (u["author_tokens"] & (ba | bt))) else 0
        scored.append((am, round(ts, 3), u["name"]))
    scored.sort(reverse=True)
    return scored[:5]

def _accept(am, ts):
    return (am and ts >= MATCH_AUTHOR_TITLE_MIN) or (ts >= MATCH_TITLE_ONLY_MIN)


# ----------------------------- main ------------------------------------------
def main():
    books = Path(BOOKS_DIR)
    if not books.is_dir():
        sys.exit(f"BOOKS_DIR not found: {BOOKS_DIR}")

    # Loud failure instead of silently skipping the seed (the v1 trap).
    if SEED_PATH and not HAVE_YAML:
        sys.exit(
            "ERROR: SEED_PATH is set but PyYAML is not installed, so the seed cannot be\n"
            "       read and matching cannot run.\n"
            "  Fix:   pip install pyyaml        (and: pip install pymupdf  for PDFs)\n"
            "  Then re-run. To skip matching entirely, set SEED_PATH = \"\" in CONFIG.")
    if not HAVE_FITZ:
        print("! PyMuPDF not installed — PDFs will be marked UNSUPPORTED.  pip install pymupdf")

    out_dir = Path(OUT_DIR) if OUT_DIR else Path(__file__).resolve().parent
    units = load_seed_units(SEED_PATH)
    multivol = {u["name"] for u in units if u["multivol"]}
    unit_tt = {u["name"]: u["title_tokens"] for u in units}
    unit_tlen = {u["name"]: len(u["title_tokens"]) for u in units}

    files = sorted(p for p in books.rglob("*") if p.suffix.lower() in (".epub", ".pdf"))
    if not files:
        sys.exit("No .epub or .pdf files found under BOOKS_DIR.")

    # ---- pass 1: extract TOCs and pick a depth per book ----
    recs = []
    for p in files:
        fmt = p.suffix.lower().lstrip(".")
        status, toc, detected = "OK", [], None
        try:
            if fmt == "epub":
                toc, detected = extract_epub_toc(p)
            else:
                toc, detected = extract_pdf_toc(p)
                if toc is None:
                    status, toc = "UNSUPPORTED_FORMAT", []
        except Exception as e:
            status, toc = f"ERROR:{type(e).__name__}", []

        depth = choose_depth(toc)
        raw_divs = divisions_at(toc, depth) if depth else []
        if status == "OK" and depth and len(clean_divisions(raw_divs)) > DEPTH_MAX_DIVISIONS:
            status = "TOO_GRANULAR"
        recs.append({"path": p, "name": p.name, "fmt": fmt, "depth": depth,
                     "raw_divs": raw_divs, "detected": detected, "status": status})

    # ---- pass 2: author-aware greedy assignment (multi-volume units may repeat) ----
    if units:
        for r in recs:
            r["cands"] = rank_units(r["path"].stem, units)
        order = sorted(recs, key=lambda r: r["cands"][0][:2] if r["cands"] else (0, 0),
                       reverse=True)
        taken = set()
        for r in recs:
            r["unit"], r["score"], r["am"] = None, 0.0, 0
        for r in order:
            for am, ts, uname in r.get("cands", []):
                if _accept(am, ts) and (uname in multivol or uname not in taken):
                    r["unit"], r["score"], r["am"] = uname, ts, am
                    if uname not in multivol:
                        taken.add(uname)
                    break
    else:
        for r in recs:
            r["unit"], r["score"], r["am"] = None, 0.0, 0

    # ---- clean divisions and build outputs ----
    matched, unmatched, rows = {}, [], []
    for r in recs:
        tt = unit_tt.get(r["unit"], set())
        divs = clean_divisions(r["raw_divs"], tt)
        if r["status"] == "OK" and not divs:
            r["status"] = "NO_TOC" if not r["raw_divs"] else "NO_USABLE_TOC"
        am = r.get("am", 0)
        conf = ""
        if r["unit"]:
            conf = "strong" if (am == 1 or (r["score"] >= MATCH_TITLE_ONLY_MIN
                                            and unit_tlen.get(r["unit"], 0) >= 2)) else "weak"
            matched.setdefault(r["unit"], []).append(
                {"source_file": r["name"], "format": r["fmt"], "subunits": divs})
        else:
            unmatched.append({"source_file": r["name"], "format": r["fmt"],
                              "detected_title": r["detected"] or r["path"].stem,
                              "subunits": divs})
        rows.append([r["name"], r["fmt"], str(r["depth"]), str(len(divs)),
                     r["unit"] or "", f"{r['score']:.2f}", conf, r["status"]])

    # ---- write subunits ----
    payload = {"matched": matched, "unmatched": unmatched}
    if HAVE_YAML:
        out_path = out_dir / "subunits.yaml"
        with open(out_path, "w", encoding="utf-8") as f:
            f.write("# Generated by extract_subunits.py (v2) — review before merging.\n")
            f.write("# 'matched' is keyed by seed unit name; each value is a LIST of files\n")
            f.write("# (more than one => a collision or a multi-volume set to resolve).\n\n")
            yaml.safe_dump(payload, f, allow_unicode=True, sort_keys=False, default_flow_style=False)
    else:
        out_path = out_dir / "subunits.json"
        with open(out_path, "w", encoding="utf-8") as f:
            json.dump(payload, f, ensure_ascii=False, indent=2)

    # ---- write coverage report ----
    rep_path = out_dir / "coverage_report.tsv"
    with open(rep_path, "w", encoding="utf-8") as f:
        f.write("file\tformat\tdepth\tsubunits\tmatched_unit\tmatch_score\tconfidence\tstatus\n")
        for r in rows:
            f.write("\t".join(r) + "\n")

    # ---- console summary ----
    def n(st):
        return sum(1 for r in rows if r[7] == st)
    collisions = sum(1 for u, v in matched.items() if len(v) > 1)
    print(f"\nScanned {len(files)} files")
    print(f"  auto-segmented (OK)      : {n('OK')}")
    print(f"  no embedded TOC          : {n('NO_TOC')}")
    if n('NO_USABLE_TOC'): print(f"  TOC was all front-matter : {n('NO_USABLE_TOC')}")
    if n('TOO_GRANULAR'):  print(f"  TOC too granular (flag)  : {n('TOO_GRANULAR')}")
    if n('UNSUPPORTED_FORMAT'): print(f"  PDFs skipped (no PyMuPDF): {n('UNSUPPORTED_FORMAT')}")
    errs = sum(1 for r in rows if r[7].startswith("ERROR"))
    if errs: print(f"  errors                   : {errs}")
    print(f"  matched to a seed unit   : {sum(len(v) for v in matched.values())} / {len(files)}")
    if collisions:
        print(f"  units with >1 file       : {collisions}  (collisions / multi-volume — see report)")
    print(f"\nWrote: {out_path}\n       {rep_path}")

if __name__ == "__main__":
    main()
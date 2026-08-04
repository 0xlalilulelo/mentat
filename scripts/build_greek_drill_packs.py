#!/usr/bin/env python3
"""Build the Koine Greek parsing + verse-context cloze packs (v1.7 CR-5/CR-6).

Derives two pack-format-v2 card packs from the same open-licensed MorphGNT
data the vocabulary pack uses (see build_vocab_pack.py; CC BY-SA 3.0):

  koine-greek-parsing  (CR-5) — ParseGreek-style drills: front = an attested
    inflected form, answer = structured pickers (tense/voice/mood/person/number
    for verbs, case/number/gender for nominals). Only unambiguous forms are
    drilled: a surface form with more than one attested parse (or lemma) is
    excluded, so every card has exactly one right answer.

  koine-greek-cloze    (CR-6) — vocabulary in real syntax: the shortest usable
    GNT clause containing the target lemma, with the inflected form blanked.
    One card per lemma, ordered by lemma frequency.

The answer-spec dimensions are pack DATA (PRD §11.1) — Hebrew/Latin packs ship
their own axes with zero code changes.

Usage:
  python scripts/build_greek_drill_packs.py [--data-dir scripts/data] [--out-dir docs/packs]
"""

from __future__ import annotations

import argparse
import sys
import unicodedata
from collections import Counter, defaultdict
from dataclasses import dataclass
from pathlib import Path

import yaml

from build_vocab_pack import (
    MORPHGNT_BASE,
    MORPHGNT_BOOKS,
    fetch,
    freq_band,
    load_lexemes,
)

# ---- Selection thresholds ----------------------------------------------------

PARSE_LEMMA_MIN = 50  # lemma frequency floor for parsing drills (Mounce core)
PARSE_FORM_MIN = 15  # form attestation floor (ParseGreek's cutoff)
PARSE_CARD_CAP = 1000  # printed when it truncates — never a silent cap
CLOZE_LEMMA_CAP = 500  # one context card per lemma, most frequent first
CLOZE_MIN_TOKENS = 4
CLOZE_MAX_TOKENS = 12

BOOK_ABBREV = [
    "Mt", "Mk", "Lk", "Jn", "Ac", "Ro", "1Co", "2Co", "Ga", "Eph", "Php",
    "Col", "1Th", "2Th", "1Ti", "2Ti", "Tit", "Phm", "Heb", "Jas", "1Pe",
    "2Pe", "1Jn", "2Jn", "3Jn", "Jud", "Re",
]

# MorphGNT ccat-parse column: person tense voice mood case number gender degree.
TENSE = {"P": "Present", "I": "Imperfect", "F": "Future", "A": "Aorist", "X": "Perfect", "Y": "Pluperfect"}
VOICE = {"A": "Active", "M": "Middle", "P": "Passive"}
MOOD = {"I": "Indicative", "D": "Imperative", "S": "Subjunctive", "O": "Optative", "N": "Infinitive", "P": "Participle"}
CASE = {"N": "Nominative", "G": "Genitive", "D": "Dative", "A": "Accusative", "V": "Vocative"}
NUMBER = {"S": "Singular", "P": "Plural"}
GENDER = {"M": "Masculine", "F": "Feminine", "N": "Neuter"}
PERSON = {"1": "1st", "2": "2nd", "3": "3rd"}

NOMINAL_POS = {"N-", "A-", "RA", "RP", "RR", "RD"}

LEAD_PUNCT = "([«‘“"
# NB: no U+2019 here — in SBLGNT it is the elision mark (ἀλλ’, δι’), part of
# the attested surface form, not trailing punctuation.
TRAIL_PUNCT = ".,·;:!?)]»”"
# SBLGNT editorial siglia (variant/transposition markers) — never card content.
EDITORIAL = "⸀⸁⸂⸃⸄⸅⸆⸇⟦⟧"


@dataclass(frozen=True)
class Token:
    ref: str  # BBCCVV
    pos: str
    parse: str
    text: str  # surface with punctuation
    norm: str  # normalized surface
    lemma: str


def load_tokens(data_dir: Path) -> list[Token]:
    tokens: list[Token] = []
    for book in MORPHGNT_BOOKS:
        path = data_dir / "morphgnt" / f"{book}-morphgnt.txt"
        fetch(f"{MORPHGNT_BASE}/{book}-morphgnt.txt", path)
        for line in path.read_text(encoding="utf-8").splitlines():
            cols = line.split()
            if len(cols) != 7:
                continue
            text = cols[3].translate(str.maketrans("", "", EDITORIAL))
            tokens.append(Token(cols[0], cols[1], cols[2], text, cols[5], cols[6]))
    return tokens


def fmt_ref(ref: str) -> str:
    book, ch, vs = int(ref[0:2]), int(ref[2:4]), int(ref[4:6])
    return f"{BOOK_ABBREV[book - 1]} {ch}:{vs}"


def fold(form: str) -> str:
    """NFC + lowercase — merges sentence-initial capitals into one form."""
    return unicodedata.normalize("NFC", form).lower()


# ---- CR-5: parsing drills ------------------------------------------------------

@dataclass(frozen=True)
class Sig:
    """The parse a drill asks for; `shape` decides which dimensions appear."""

    shape: str  # finite | infinitive | participle | nominal
    values: tuple[tuple[str, str], ...]  # ordered (dimension, correct value)


def signature(pos: str, parse: str) -> Sig | None:
    p = parse
    if pos == "V-":
        mood = MOOD.get(p[3])
        tense, voice = TENSE.get(p[1]), VOICE.get(p[2])
        if not (mood and tense and voice):
            return None
        if mood == "Infinitive":
            return Sig("infinitive", (("Tense", tense), ("Voice", voice), ("Mood", mood)))
        if mood == "Participle":
            case, number, gender = CASE.get(p[4]), NUMBER.get(p[5]), GENDER.get(p[6])
            if not (case and number and gender):
                return None
            return Sig(
                "participle",
                (("Tense", tense), ("Voice", voice), ("Mood", mood),
                 ("Case", case), ("Number", number), ("Gender", gender)),
            )
        person, number = PERSON.get(p[0]), NUMBER.get(p[5])
        if not (person and number):
            return None
        return Sig(
            "finite",
            (("Tense", tense), ("Voice", voice), ("Mood", mood),
             ("Person", person), ("Number", number)),
        )
    if pos in NOMINAL_POS:
        case, number, gender = CASE.get(p[4]), NUMBER.get(p[5]), GENDER.get(p[6])
        if not (case and number and gender):
            return None
        return Sig("nominal", (("Case", case), ("Number", number), ("Gender", gender)))
    return None


DIMENSION_OPTIONS = {
    "Tense": list(TENSE.values()),
    "Voice": list(VOICE.values()),
    "Mood": list(MOOD.values()),
    "Person": list(PERSON.values()),
    "Number": list(NUMBER.values()),
    "Case": list(CASE.values()),
    "Gender": list(GENDER.values()),
}


def human_parse(sig: Sig) -> str:
    return " ".join(v.lower() for _, v in sig.values)


def build_parsing_cards(tokens: list[Token], lexemes: dict) -> list[dict]:
    lemma_counts = Counter(t.lemma for t in tokens)
    # form -> distinct (lemma, sig); form -> count; form -> first ref
    parses: dict[str, set[tuple[str, Sig]]] = defaultdict(set)
    counts: Counter = Counter()
    first_ref: dict[str, str] = {}
    for t in tokens:
        if lemma_counts[t.lemma] < PARSE_LEMMA_MIN:
            continue
        sig = signature(t.pos, t.parse)
        if sig is None:
            continue
        form = fold(t.norm)
        parses[form].add((t.lemma, sig))
        counts[form] += 1
        first_ref.setdefault(form, t.ref)

    cards: list[dict] = []
    ambiguous = 0
    for form, count in counts.most_common():
        if count < PARSE_FORM_MIN:
            continue
        options = parses[form]
        if len(options) != 1:
            ambiguous += 1  # more than one right answer — not drillable
            continue
        lemma, sig = next(iter(options))
        entry = lexemes.get(lemma) or {}
        gloss = str(entry.get("gloss") or "").strip()
        back_parts = [human_parse(sig), lemma]
        if gloss:
            back_parts.append(gloss)
        back_parts.append(f"e.g. {fmt_ref(first_ref[form])}")
        cards.append({
            "key": f"parse-{form}",
            "front": form,
            "back": " — ".join(back_parts[:1]) + " · " + " · ".join(back_parts[1:]),
            "answer": {
                "kind": "choices",
                "dimensions": [
                    {"name": name, "options": DIMENSION_OPTIONS[name]}
                    for name, _ in sig.values
                ],
                "correct": [value for _, value in sig.values],
            },
            "tags": ["parsing", sig.shape],
        })
    if len(cards) > PARSE_CARD_CAP:
        print(f"[drill-packs] parsing capped at {PARSE_CARD_CAP} (of {len(cards)} eligible)")
        cards = cards[:PARSE_CARD_CAP]
    print(f"[drill-packs] parsing: {len(cards)} cards ({ambiguous} ambiguous forms skipped)")
    return cards


# ---- CR-6: verse-context cloze -------------------------------------------------

def clauses(verse_tokens: list[Token]) -> list[list[Token]]:
    out: list[list[Token]] = []
    cur: list[Token] = []
    for t in verse_tokens:
        cur.append(t)
        if t.text and t.text[-1] in ".,·;:!?":
            out.append(cur)
            cur = []
    if cur:
        out.append(cur)
    return out


def cloze_wrap(token_text: str) -> str | None:
    core = token_text.strip(LEAD_PUNCT + TRAIL_PUNCT)
    if not core:
        return None
    start = token_text.find(core)  # slice, not split — correct even if core recurs
    return f"{token_text[:start]}{{{{{core}}}}}{token_text[start + len(core):]}"


def build_cloze_cards(tokens: list[Token], lexemes: dict) -> list[dict]:
    lemma_counts = Counter(t.lemma for t in tokens)
    verses: dict[str, list[Token]] = defaultdict(list)
    for t in tokens:
        verses[t.ref].append(t)

    # Candidate clause per lemma: shortest usable, earliest canonical.
    best: dict[str, tuple[int, str, list[Token], Token]] = {}
    for ref, vtoks in verses.items():
        for clause in clauses(vtoks):
            if not (CLOZE_MIN_TOKENS <= len(clause) <= CLOZE_MAX_TOKENS):
                continue
            for tok in clause:
                core = tok.text.strip(LEAD_PUNCT + TRAIL_PUNCT)
                if not core:
                    continue
                # A duplicated surface form would make the blank ambiguous.
                if sum(1 for x in clause if x.text.strip(LEAD_PUNCT + TRAIL_PUNCT) == core) > 1:
                    continue
                key = (len(clause), ref)
                if tok.lemma not in best or key < (best[tok.lemma][0], best[tok.lemma][1]):
                    best[tok.lemma] = (len(clause), ref, clause, tok)

    cards: list[dict] = []
    ranked = [
        (lemma, count)
        for lemma, count in lemma_counts.most_common()
        if lemma in best and (lexemes.get(lemma) or {}).get("gloss")
        and (lexemes.get(lemma) or {}).get("dodson-pos") != "N-PRI"
    ][:CLOZE_LEMMA_CAP]
    for lemma, count in ranked:
        _, ref, clause, tok = best[lemma]
        pieces = []
        ok = True
        for t in clause:
            if t is tok:
                wrapped = cloze_wrap(t.text)
                if wrapped is None:
                    ok = False
                    break
                pieces.append(wrapped)
            else:
                pieces.append(t.text)
        if not ok:
            continue
        entry = lexemes[lemma]
        gloss = str(entry["gloss"]).strip()
        sig = signature(tok.pos, tok.parse)
        parse_str = human_parse(sig) if sig else ""
        back = " · ".join(p for p in [lemma, gloss, parse_str, fmt_ref(ref)] if p)
        strongs = entry.get("strongs")
        cards.append({
            "key": f"ctx-g{strongs}" if strongs else f"ctx-lex-{lemma}",
            "type": "cloze",
            "cloze_text": " ".join(pieces),
            "back": back,
            "tags": ["context", freq_band(count)],
        })
    print(f"[drill-packs] cloze: {len(cards)} cards")
    return cards


# ---- Pack assembly -------------------------------------------------------------

HEADER = """\
# GENERATED by scripts/build_greek_drill_packs.py — do not hand-edit; regenerate.
# Derived from MorphGNT SBLGNT + morphological-lexicon (CC BY-SA 3.0); this
# derived data file is therefore CC BY-SA 3.0. See build_greek_drill_packs.py.
"""


class NoAliasDumper(yaml.SafeDumper):
    """Emit repeated option lists verbatim — YAML aliases at this volume trip
    the JS parser's resource-exhaustion guard in build-packs.mjs."""

    def ignore_aliases(self, data: object) -> bool:  # noqa: ARG002
        return True


def write_pack(out_dir: Path, pack_id: str, deck_name: str, cards: list[dict]) -> None:
    pack = {
        "pack": pack_id,
        "version": 2,
        "deck": {
            "name": deck_name,
            "track": "Languages",
            "module": "Languages — Koine (NT) Greek",
        },
        "cards": cards,
    }
    out = out_dir / f"{pack_id}.yaml"
    body = yaml.dump(
        pack, Dumper=NoAliasDumper, allow_unicode=True, sort_keys=False, width=200
    )
    out.write_text(HEADER + body, encoding="utf-8", newline="\n")
    print(f"[drill-packs] {pack_id}: {len(cards)} cards -> {out}")


def main() -> int:
    ap = argparse.ArgumentParser()
    root = Path(__file__).resolve().parent.parent
    ap.add_argument("--data-dir", type=Path, default=root / "scripts" / "data")
    ap.add_argument("--out-dir", type=Path, default=root / "docs" / "packs")
    args = ap.parse_args()

    print("[drill-packs] loading MorphGNT tokens…")
    tokens = load_tokens(args.data_dir)
    print(f"[drill-packs] {len(tokens):,} tokens")
    lexemes = load_lexemes(args.data_dir)

    args.out_dir.mkdir(parents=True, exist_ok=True)
    write_pack(
        args.out_dir,
        "koine-greek-parsing",
        "Languages — Koine Greek — Parsing",
        build_parsing_cards(tokens, lexemes),
    )
    write_pack(
        args.out_dir,
        "koine-greek-cloze",
        "Languages — Koine Greek — In Context",
        build_cloze_cards(tokens, lexemes),
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())

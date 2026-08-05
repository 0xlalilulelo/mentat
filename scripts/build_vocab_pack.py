#!/usr/bin/env python3
"""Build the Koine Greek NT vocabulary card pack (Impl. Update v1.5, CR-2).

Derives a frequency-ordered vocabulary pack from open-licensed data:

  - MorphGNT SBLGNT (https://github.com/morphgnt/sblgnt, CC BY-SA 3.0):
    morphologically tagged NT text -> lemma frequencies + parts of speech.
  - MorphGNT morphological-lexicon (https://github.com/morphgnt/morphological-lexicon,
    CC BY-SA 3.0; glosses derived from the public-domain Dodson lexicon):
    full citation forms (lexical form with article/genitive) + short glosses.

Card design (docs/Mentat-Implementation-Update-v1.5-Language-Learning.md, CR-2):
  front = full lexical form (e.g. "ἀγάπη, -ης, ἡ")
  back  = Erasmian pronunciation · gloss · part of speech · NT frequency
  tags  = frequency band (freq-50plus | freq-20-49 | freq-10-19) + POS

Selection: every lemma occurring >= 10x in the NT, except proper nouns under
50x (frequent names like Ἰησοῦς or Παῦλος keep a card; rare ones are
transparent transliterations not worth review time). Order = frequency
descending — the introduction order the importer preserves (card.position).

Paradigm cloze cards (CR-11) — the beginner core (article, declension endings,
εἰμί, the λύω verb system, pronouns, principal parts) — are hand-authored below
and SPLICED into the frequency order at pedagogically-timed positions, so e.g.
the article paradigm arrives a few study-days in, and the aorist months later,
roughly tracking a first-year grammar's pace. Inflection tables are facts (not
copyrightable), authored here from standard Koine morphology.

Usage:
  python scripts/build_vocab_pack.py [--data-dir scripts/data] [--out docs/packs/koine-greek-nt-vocab.yaml]

Sources are downloaded into --data-dir on first run and cached after that.
"""

from __future__ import annotations

import argparse
import sys
import unicodedata
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

import yaml

MORPHGNT_BASE = "https://raw.githubusercontent.com/morphgnt/sblgnt/master"
MORPHGNT_BOOKS = [
    "61-Mt", "62-Mk", "63-Lk", "64-Jn", "65-Ac", "66-Ro", "67-1Co", "68-2Co",
    "69-Ga", "70-Eph", "71-Php", "72-Col", "73-1Th", "74-2Th", "75-1Ti",
    "76-2Ti", "77-Tit", "78-Phm", "79-Heb", "80-Jas", "81-1Pe", "82-2Pe",
    "83-1Jn", "84-2Jn", "85-3Jn", "86-Jud", "87-Re",
]
LEXEMES_URL = "https://raw.githubusercontent.com/morphgnt/morphological-lexicon/master/lexemes.yaml"

MIN_COUNT = 10
PROPER_NOUN_MIN_COUNT = 50
# Production siblings (v1.7 CR-7): the most frequent lemmas also get a
# gloss -> Greek typed card, ladder-gated on the recognition card's stability.
PRODUCTION_MAX = 300

POS_LABEL = {
    "N-": "noun", "V-": "verb", "A-": "adj", "D-": "adv", "C-": "conj",
    "P-": "prep", "RA": "article", "RP": "pron", "RR": "rel. pron",
    "RD": "dem. pron", "RI": "pron", "X-": "particle", "I-": "interj",
}

# ---- Erasmian pronunciation (Mounce-flavored, for English speakers) ---------

VOWELS = set("αεηιουω")
# Diphthongs; second element must carry no diaeresis (checked by caller).
DIPHTHONGS = {"αι", "ει", "οι", "υι", "αυ", "ευ", "ου", "ηυ"}
# Sound when the nucleus follows onset consonants / stands alone.
DIPHTHONG_SOUND = {
    "αι": ("igh", "eye"), "ει": ("ay", "ay"), "οι": ("oy", "oy"),
    "υι": ("wee", "wee"), "αυ": ("ow", "ow"), "ευ": ("yoo", "yoo"),
    "ηυ": ("yoo", "yoo"), "ου": ("oo", "oo"),
}
VOWEL_SOUND = {"α": "ah", "ε": "eh", "η": "ay", "ι": "ih", "ο": "o", "υ": "oo", "ω": "oh"}
CONSONANT_SOUND = {
    "β": "b", "γ": "g", "δ": "d", "ζ": "dz", "θ": "th", "κ": "k", "λ": "l",
    "μ": "m", "ν": "n", "ξ": "ks", "π": "p", "ρ": "r", "σ": "s", "ς": "s",
    "τ": "t", "φ": "f", "χ": "kh", "ψ": "ps",
}
ACUTE, GRAVE, CIRCUMFLEX = "́", "̀", "͂"
ROUGH, DIAERESIS, IOTA_SUB = "̔", "̈", "ͅ"
ACCENTS = {ACUTE, GRAVE, CIRCUMFLEX}


def _decompose(word: str) -> list[tuple[str, set[str]]]:
    """Lowercased base letters with their combining marks."""
    out: list[tuple[str, set[str]]] = []
    for ch in unicodedata.normalize("NFD", word.lower()):
        if unicodedata.combining(ch):
            if out:
                out[-1][1].add(ch)
        elif ch.isalpha():
            out.append((ch, set()))
    return out


def erasmian(word: str) -> str:
    """Erasmian pronunciation guide, accented syllable in caps.

    ἀγάπη -> "ah-GAH-pay", ἄνθρωπος -> "AHN-throh-pos", καί -> "KIGH".
    """
    letters = _decompose(word)
    if not letters:
        return ""
    rough = any(ROUGH in marks for _, marks in letters[:2])

    # Tokenize into (is_vowel, sound, accented) units.
    units: list[tuple[bool, str, bool]] = []
    i = 0
    while i < len(letters):
        ch, marks = letters[i]
        if ch in VOWELS:
            pair = ch + letters[i + 1][0] if i + 1 < len(letters) else ""
            if pair in DIPHTHONGS and DIAERESIS not in letters[i + 1][1]:
                accented = bool((marks | letters[i + 1][1]) & ACCENTS)
                units.append((True, pair, accented))
                i += 2
                continue
            units.append((True, ch, bool(marks & ACCENTS)))
        elif ch in CONSONANT_SOUND:
            # Gamma-nasal: γ before γ/κ/ξ/χ sounds as "n".
            nxt = letters[i + 1][0] if i + 1 < len(letters) else ""
            sound = "n" if ch == "γ" and nxt in "γκξχ" else CONSONANT_SOUND[ch]
            units.append((False, sound, False))
        i += 1

    # Group into syllables: each vowel nucleus takes the consonants before it,
    # except that a cluster of 2+ leaves its first consonant with the previous
    # syllable (ἄνθρωπος -> ahn-throh-pos). Trailing consonants close the last.
    nuclei = [idx for idx, (v, _, _) in enumerate(units) if v]
    if not nuclei:
        return "".join(s for _, s, _ in units)
    syllables: list[tuple[str, bool]] = []
    start = 0
    for n, nucleus_idx in enumerate(nuclei):
        onset = units[start:nucleus_idx]
        if syllables and len(onset) >= 2:
            prev_text, prev_acc = syllables[-1]
            syllables[-1] = (prev_text + onset[0][1], prev_acc)
            onset = onset[1:]
        is_vowel_alone = not onset
        kind, sound, accented = units[nucleus_idx]
        if sound in DIPHTHONG_SOUND:
            sound = DIPHTHONG_SOUND[sound][1 if is_vowel_alone else 0]
        else:
            sound = VOWEL_SOUND[sound]
        text = "".join(s for _, s, _ in onset) + sound
        if n == len(nuclei) - 1:  # trailing consonants close the final syllable
            text += "".join(s for _, s, _ in units[nucleus_idx + 1 :])
        syllables.append((text, accented))
        start = nucleus_idx + 1
    if rough:
        first, acc = syllables[0]
        syllables[0] = (("rh" + first[1:]) if first.startswith("r") else ("h" + first), acc)
    return "-".join(t.upper() if acc else t for t, acc in syllables)


# ---- Data acquisition --------------------------------------------------------

def fetch(url: str, dest: Path) -> None:
    if dest.exists():
        return
    print(f"  fetching {url}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(url, timeout=60) as resp:
        dest.write_bytes(resp.read())


def load_frequencies(data_dir: Path) -> tuple[Counter, dict[str, str]]:
    """Lemma -> count, and lemma -> majority MorphGNT POS code."""
    counts: Counter = Counter()
    pos_votes: dict[str, Counter] = defaultdict(Counter)
    for book in MORPHGNT_BOOKS:
        path = data_dir / "morphgnt" / f"{book}-morphgnt.txt"
        fetch(f"{MORPHGNT_BASE}/{book}-morphgnt.txt", path)
        for line in path.read_text(encoding="utf-8").splitlines():
            cols = line.split()
            if len(cols) != 7:
                continue
            pos, lemma = cols[1], cols[6]
            counts[lemma] += 1
            pos_votes[lemma][pos] += 1
    pos = {lemma: votes.most_common(1)[0][0] for lemma, votes in pos_votes.items()}
    return counts, pos


def load_lexemes(data_dir: Path) -> dict:
    path = data_dir / "lexemes.yaml"
    fetch(LEXEMES_URL, path)
    return yaml.safe_load(path.read_text(encoding="utf-8"))


# ---- Paradigm cloze cards (CR-11) ---------------------------------------------
#
# (position, key, cloze_text). Position = where in the vocabulary stream the
# card is introduced (~position/15 study days in at the default budget). The
# forms in {{double braces}} are occluded on the card front. Singular / plural
# are separated by " / "; movable ν is written (ν).

PARADIGMS: list[tuple[int, str, str]] = [
    (60, "paradigm-article-nom-acc",
     "Article — nom · acc (m f n): ὁ {{ἡ}} τό / οἱ {{αἱ}} τά — τόν {{τήν}} τό / τούς {{τάς}} τά"),
    (70, "paradigm-article-gen-dat",
     "Article — gen · dat (m f n): τοῦ {{τῆς}} τοῦ / τῶν {{τῶν}} τῶν — τῷ {{τῇ}} τῷ / τοῖς {{ταῖς}} τοῖς"),
    (85, "paradigm-first-declension",
     "1st declension (γραφή): γραφή {{γραφῆς}} γραφῇ γραφήν / γραφαί γραφῶν {{γραφαῖς}} γραφάς"),
    (90, "paradigm-second-declension",
     "2nd declension (λόγος): λόγος {{λόγου}} λόγῳ {{λόγον}} / λόγοι λόγων λόγοις {{λόγους}}"),
    (100, "paradigm-eimi-present",
     "εἰμί — present indicative: εἰμί {{εἶ}} ἐστίν / ἐσμέν {{ἐστέ}} εἰσίν"),
    (110, "paradigm-eimi-imperfect",
     "εἰμί — imperfect indicative: ἤμην {{ἦς}} ἦν / ἦμεν ἦτε {{ἦσαν}}"),
    (140, "paradigm-ego",
     "ἐγώ — declension: ἐγώ {{μου}} μοι με / ἡμεῖς ἡμῶν {{ἡμῖν}} ἡμᾶς"),
    (145, "paradigm-su",
     "σύ — declension: σύ σου {{σοι}} σε / ὑμεῖς {{ὑμῶν}} ὑμῖν ὑμᾶς"),
    (160, "paradigm-autos",
     "αὐτός — nominative (m f n): αὐτός {{αὐτή}} αὐτό / αὐτοί αὐταί {{αὐτά}}"),
    (200, "paradigm-pres-act-ind",
     "Present active indicative (λύω): λύω {{λύεις}} λύει / λύομεν λύετε {{λύουσι(ν)}}"),
    (240, "paradigm-pres-mp-ind",
     "Present middle/passive indicative (λύω): λύομαι {{λύῃ}} λύεται / λυόμεθα {{λύεσθε}} λύονται"),
    (280, "paradigm-fut-act-ind",
     "Future active indicative (λύω): λύσω λύσεις {{λύσει}} / λύσομεν {{λύσετε}} λύσουσι(ν)"),
    (320, "paradigm-impf-act-ind",
     "Imperfect active indicative (λύω): ἔλυον {{ἔλυες}} ἔλυε(ν) / ἐλύομεν ἐλύετε {{ἔλυον}}"),
    (360, "paradigm-aor-act-ind",
     "First aorist active indicative (λύω): ἔλυσα {{ἔλυσας}} ἔλυσε(ν) / ἐλύσαμεν {{ἐλύσατε}} ἔλυσαν"),
    (400, "paradigm-aor-pass-ind",
     "Aorist passive indicative (λύω): ἐλύθην ἐλύθης {{ἐλύθη}} / ἐλύθημεν ἐλύθητε {{ἐλύθησαν}}"),
    (440, "paradigm-perf-act-ind",
     "Perfect active indicative (λύω): λέλυκα {{λέλυκας}} λέλυκε(ν) / λελύκαμεν λελύκατε {{λελύκασι(ν)}}"),
    (480, "paradigm-principal-parts",
     "Principal parts (λύω): λύω {{λύσω}} ἔλυσα {{λέλυκα}} λέλυμαι {{ἐλύθην}}"),
]


def splice_paradigms(cards: list[dict]) -> list[dict]:
    """Insert the paradigm cloze cards at their intended stream positions."""
    # Content self-check: a malformed entry (missing deletion, duplicate key)
    # would otherwise only surface at import time inside the app.
    keys = [k for _, k, _ in PARADIGMS]
    assert len(keys) == len(set(keys)), "duplicate paradigm key"
    for _, key, cloze in PARADIGMS:
        assert "{{" in cloze and "}}" in cloze, f"paradigm '{key}' has no cloze deletion"

    out = list(cards)
    for pos, key, cloze in sorted(PARADIGMS, key=lambda p: p[0]):
        card = {"key": key, "type": "cloze", "cloze_text": cloze, "tags": ["paradigm"]}
        out.insert(min(pos, len(out)), card)
    return out


# ---- Pack assembly -----------------------------------------------------------

def freq_band(count: int) -> str:
    if count >= 50:
        return "freq-50plus"
    if count >= 20:
        return "freq-20-49"
    return "freq-10-19"


def build_cards(counts: Counter, pos: dict[str, str], lexemes: dict) -> tuple[list[dict], list[str]]:
    cards: list[dict] = []
    skipped: list[str] = []
    used_keys: set[str] = set()
    produced = 0
    for lemma, count in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])):
        if count < MIN_COUNT:
            continue
        entry = lexemes.get(lemma)
        if not entry or not entry.get("gloss"):
            skipped.append(f"{lemma} ({count}x): no lexicon gloss")
            continue
        if entry.get("dodson-pos") == "N-PRI" and count < PROPER_NOUN_MIN_COUNT:
            continue  # infrequent proper noun — transparent transliteration

        front = str(entry.get("full-citation-form") or lemma).strip()
        gloss = str(entry["gloss"]).strip()
        pos_label = POS_LABEL.get(pos.get(lemma, ""), "")
        pron = erasmian(lemma)
        parts = [pron, gloss]
        if pos_label:
            parts.append(pos_label)
        parts.append(f"{count:,}×")
        back = " · ".join(p for p in parts if p)

        strongs = entry.get("strongs")
        key = f"g{strongs}" if strongs else f"lex-{lemma}"
        while key in used_keys:  # rare Strong's collisions between variant lemmas
            key += "b"
        used_keys.add(key)

        tags = [freq_band(count)]
        if pos_label:
            tags.append(pos_label.replace(". ", "-").replace(" ", "-"))
        card = {"key": key, "front": front, "back": back, "tags": tags}

        # Production sibling (v1.7 CR-7) for the core vocabulary: recall the
        # Greek from the gloss, typed. Placed right after its recognition
        # sibling so it is introduced promptly once the ladder unlocks it;
        # same-day burying keeps the pair from ever co-occurring.
        produce = (
            produced < PRODUCTION_MAX
            and count >= PROPER_NOUN_MIN_COUNT
            and entry.get("dodson-pos") != "N-PRI"
        )
        if produce:
            produced += 1
            card["variant_group"] = key
            cards.append(card)
            cards.append({
                "key": f"{key}-prod",
                "front": f"{gloss} — type the Greek" + (f" ({pos_label})" if pos_label else ""),
                "back": front,
                "answer": {"kind": "typed", "accept": [lemma], "normalize": "strip-diacritics"},
                "tags": [freq_band(count), "production"],
                "variant_group": key,
                "unlock": {"sibling_stability": "default"},
            })
        else:
            cards.append(card)
    return cards, skipped


HEADER = """\
# Koine Greek NT vocabulary card pack (Impl. Update v1.5, CR-2).
#
# GENERATED by scripts/build_vocab_pack.py — do not hand-edit; regenerate.
# Derived from open-licensed data:
#   - MorphGNT SBLGNT (CC BY-SA 3.0)               https://github.com/morphgnt/sblgnt
#   - MorphGNT morphological-lexicon (CC BY-SA 3.0) https://github.com/morphgnt/morphological-lexicon
#     (glosses derived from the public-domain Dodson lexicon)
# This derived data file is therefore CC BY-SA 3.0.
#
# Selection: every lemma occurring >=10x in the NT (proper nouns only >=50x),
# ordered by frequency descending — the new-card introduction order.
# Card backs: Erasmian pronunciation · gloss · part of speech · NT frequency.
"""


def main() -> int:
    ap = argparse.ArgumentParser()
    root = Path(__file__).resolve().parent.parent
    ap.add_argument("--data-dir", type=Path, default=root / "scripts" / "data")
    ap.add_argument("--out", type=Path, default=root / "docs" / "packs" / "koine-greek-nt-vocab.yaml")
    args = ap.parse_args()

    print("[vocab-pack] loading MorphGNT frequencies…")
    counts, pos = load_frequencies(args.data_dir)
    print(f"[vocab-pack] {len(counts):,} distinct lemmas, {sum(counts.values()):,} tokens")
    lexemes = load_lexemes(args.data_dir)

    cards, skipped = build_cards(counts, pos, lexemes)
    for s in skipped:
        print(f"[vocab-pack] skipped {s}", file=sys.stderr)
    cards = splice_paradigms(cards)

    pack = {
        "pack": "koine-greek-nt-vocab",
        # v2 (v1.7 CR-2): multi-blank paradigm clozes import as one sibling
        # card per blank; a studied v1 row keeps its history as sibling #1.
        "version": 2,
        "deck": {
            "name": "Languages — Koine (NT) Greek",
            "track": "Languages",
            "module": "Languages — Koine (NT) Greek",
        },
        "cards": cards,
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    body = yaml.safe_dump(pack, allow_unicode=True, sort_keys=False, width=200)
    args.out.write_text(HEADER + body, encoding="utf-8", newline="\n")

    bands = Counter(c["tags"][0] for c in cards)
    print(f"[vocab-pack] {len(cards):,} cards -> {args.out}")
    print(f"[vocab-pack] bands: {dict(bands)}; skipped (no gloss): {len(skipped)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

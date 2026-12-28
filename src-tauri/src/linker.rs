//! Curriculum file → resource auto-linker (data wiring; generic — it matches
//! strings and knows no subject). Walks a chosen library folder, derives each
//! document's title/author/ISBN (from a sibling Calibre `metadata.opf` when
//! present, else the file/folder name), and proposes a `file_path` for each
//! seeded resource by ISBN or normalized title+author. File names are read as a
//! bag of words, so "Author - Title", "title_author" and "Title (Publisher)"
//! all work, not only one naming scheme. Dry-run: `scan` only
//! proposes; `apply` writes the links the user approved. Tauri-free core.

use crate::domain::{LinkProposal, LinkScan};
use crate::error::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::Path;

const DOC_EXTS: &[&str] = &["epub", "pdf", "mobi", "azw3", "djvu"];
const STOP: &[&str] = &[
    "the",
    "a",
    "an",
    "of",
    "and",
    "to",
    "in",
    "on",
    "for",
    "with",
    "vol",
    "volume",
    "edition",
    "ed",
    "selected",
    "complete",
    "works",
    "new",
    "translation",
];
const MAX_FILES: usize = 8000;
/// Words in a file name that say nothing about which book it is (already
/// stemmed, see `stem`). Ignored when judging how much of a name is "extra".
const NOISE: &[&str] = &[
    "penguin",
    "classic",
    "oxford",
    "cambridge",
    "hackett",
    "routledge",
    "norton",
    "loeb",
    "press",
    "university",
    "library",
    "book",
    "ebook",
    "illustrated",
    "annotated",
    "unabridged",
    "revised",
    "retail",
    "epub",
    "pdf",
    "libgen",
    "lib",
    "org",
    "by",
    "tran",
    "translated",
    "unknown",
    "desconocido",
    "anonymou",
];
/// A surname shorter than this is too weak to identify anyone.
const MIN_AUTHOR_TOKEN: usize = 3;

/// The in-app reader opens these; other formats can only be handed to another program.
fn is_readable(fmt: &str) -> bool {
    matches!(fmt, "epub" | "pdf")
}

// Lower = preferred when matches tie. EPUB is readable in-app, so it wins.
fn format_priority(fmt: &str) -> i32 {
    match fmt {
        "epub" => 0,
        "pdf" => 1,
        "mobi" => 2,
        "azw3" => 3,
        _ => 4,
    }
}

// ---- Text normalization (pure) --------------------------------------------

fn normalize(s: &str) -> String {
    s.chars()
        // Apostrophes join a word ("Wheelock's" = "Wheelocks"), they don't split it.
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}'))
        .flat_map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().collect::<Vec<_>>()
            } else {
                vec![' ']
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Fold plurals and possessives together: "Roads"/"Road", "Wheelocks"/"Wheelock".
fn stem(t: &str) -> String {
    if t.chars().count() > 3 && t.ends_with('s') && !t.ends_with("ss") {
        t[..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn tokens(s: &str) -> HashSet<String> {
    normalize(s)
        .split_whitespace()
        .filter(|t| t.len() > 1 && !STOP.contains(t))
        .map(stem)
        .collect()
}

/// A title without its subtitle or parenthetical: "Present at the Creation:
/// My Years…" → "Present at the Creation"; "The Histories (Landmark)" → "The Histories".
fn main_title(title: &str) -> String {
    strip_brackets(title.split(':').next().unwrap_or(title))
}

/// Drop bracketed asides: "(Landmark)", "(trans.)", "[2nd ed]".
fn strip_brackets(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The surname of each person in an author field ("Avinash Dixit & Barry
/// Nalebuff" → dixit, nalebuff; "John of Damascus" → damascus). Only a surname
/// confirms an author: half the shelf is by a Thomas or a John.
fn surnames(author: &str) -> HashSet<String> {
    strip_brackets(author)
        .replace(" and ", "&")
        .split(['&', '/', ';', ','])
        .filter_map(|person| {
            normalize(person)
                .split_whitespace()
                .filter(|t| t.len() > 1 && !STOP.contains(t))
                .map(stem)
                .next_back()
        })
        .filter(|t| t.chars().count() >= MIN_AUTHOR_TOKEN)
        .collect()
}

/// The parts of a file name between its punctuation: "Zero to One_ Notes on
/// Startups - Peter Thiel" → [zero one] [notes startups] [peter thiel].
fn segments(text: &str) -> Vec<HashSet<String>> {
    text.replace(" -- ", "|")
        .replace(" - ", "|")
        .split(['|', '_', ':', '(', ')', '[', ']', ',', ';'])
        .map(tokens)
        .filter(|seg| !seg.is_empty())
        .collect()
}

/// "7th", "2019", "3": edition and year markers.
fn is_number_like(t: &str) -> bool {
    let digits = t.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) && t.len() - digits.len() <= 2
}

/// An ISBN written into a file name: a 13-digit 978/979 number (hyphens
/// allowed) or a 10-character ISBN-10 standing on its own.
fn isbn_in_name(name: &str) -> Option<String> {
    name.split(|c: char| !(c.is_ascii_digit() || c == '-' || c == 'X' || c == 'x'))
        .map(|run| run.replace('-', "").to_uppercase())
        .find(|run| {
            let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
            (run.len() == 13 && digits(run) && (run.starts_with("978") || run.starts_with("979")))
                || (run.len() == 10 && digits(&run[..9]))
        })
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    inter / union
}

/// Pull an ISBN-10/13 out of a free string (an OPF identifier, a stored isbn):
/// keep only digits and X, accept a 10- or 13-long result. Rejects ASINs etc.
fn extract_isbn(s: &str) -> Option<String> {
    let cleaned: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x')
        .collect();
    match cleaned.len() {
        10 | 13 => Some(cleaned.to_uppercase()),
        _ => None,
    }
}

// ---- OPF parsing (lightweight; Calibre output is consistent) ---------------

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

/// Byte index of the next `<{tag}` whose name is properly terminated (by `>`,
/// whitespace, or `/`) — so searching `dc:title` doesn't match `<dc:title-sort>`.
fn find_open(xml: &str, open: &str, from: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(rel) = xml[pos..].find(open) {
        let at = pos + rel;
        let after = at + open.len();
        match xml[after..].chars().next() {
            Some(c) if c == '>' || c == '/' || c.is_whitespace() => return Some(at),
            None => return None,
            _ => pos = after, // a longer-named sibling tag — keep looking
        }
    }
    None
}

/// Inner text of the first `<tag ...>…</tag>` (tag may carry attributes).
fn first_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = find_open(xml, &open, 0)?;
    let gt = xml[start..].find('>')? + start + 1;
    let close = format!("</{tag}>");
    let end = xml[gt..].find(&close)? + gt;
    Some(decode_entities(xml[gt..end].trim()))
}

/// Inner text of every `<tag ...>…</tag>` occurrence.
fn all_tag_texts(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(start) = find_open(xml, &open, pos) {
        let Some(gtrel) = xml[start..].find('>') else {
            break;
        };
        let gt = start + gtrel + 1;
        let Some(endrel) = xml[gt..].find(&close) else {
            break;
        };
        let end = gt + endrel;
        out.push(decode_entities(xml[gt..end].trim()));
        pos = end + close.len();
    }
    out
}

struct OpfMeta {
    title: Option<String>,
    author: Option<String>,
    isbn: Option<String>,
}

fn parse_opf(xml: &str) -> OpfMeta {
    let title = first_tag_text(xml, "dc:title").filter(|s| !s.is_empty());
    let creators = all_tag_texts(xml, "dc:creator");
    let author = if creators.is_empty() {
        None
    } else {
        Some(creators.join(", "))
    };
    let isbn = all_tag_texts(xml, "dc:identifier")
        .iter()
        .find_map(|v| extract_isbn(v));
    OpfMeta {
        title,
        author,
        isbn,
    }
}

// ---- Candidates + matching -------------------------------------------------

#[derive(Debug, Clone)]
struct Candidate {
    path: String,
    format: String,
    title: String,
    author: Option<String>,
    isbn: Option<String>,
}

struct ResourceLite {
    id: i64,
    title: String,
    author: Option<String>,
    isbn: Option<String>,
    track_name: Option<String>,
    already_linked: bool,
}

/// A resource's words, tokenised once per scan.
struct ResourceWords {
    /// The main title as a phrase, without a leading article ("art of war").
    phrase: String,
    main: HashSet<String>,
    full: HashSet<String>,
    author: HashSet<String>,
    surnames: HashSet<String>,
    isbn: Option<String>,
}

/// A candidate file's words, tokenised once per scan.
struct CandidateWords {
    title: HashSet<String>,
    author: HashSet<String>,
    /// Title and author together: a bare file name doesn't say which is which.
    bag: HashSet<String>,
    /// The same, as normalized running text.
    name: String,
    /// The title split at its punctuation.
    segments: Vec<HashSet<String>>,
    isbn: Option<String>,
}

fn resource_words(r: &ResourceLite) -> ResourceWords {
    let full = tokens(&r.title);
    let author_text = strip_brackets(r.author.as_deref().unwrap_or(""));
    let author = tokens(&author_text);
    let head = main_title(&r.title);
    let main = tokens(&head);
    // "Aristotle: Selections" — a "main title" that is only the author's name
    // identifies nothing, so fall back to the whole title.
    let use_full = main.is_empty() || main.is_subset(&author);
    let phrase = normalize(if use_full { &r.title } else { &head });
    let phrase = ["the ", "a ", "an "]
        .iter()
        .find_map(|article| phrase.strip_prefix(article))
        .unwrap_or(&phrase)
        .to_string();
    ResourceWords {
        phrase,
        main: if use_full { full.clone() } else { main },
        full,
        author,
        surnames: surnames(&author_text),
        isbn: r.isbn.as_deref().and_then(extract_isbn),
    }
}

fn candidate_words(c: &Candidate) -> CandidateWords {
    let title = tokens(&c.title);
    let author = c.author.as_deref().map(tokens).unwrap_or_default();
    CandidateWords {
        bag: title.union(&author).cloned().collect(),
        name: normalize(&format!(
            "{} {}",
            c.title,
            c.author.as_deref().unwrap_or("")
        )),
        segments: segments(&c.title),
        title,
        author,
        isbn: c.isbn.as_deref().and_then(extract_isbn),
    }
}

/// Score a resource against a candidate. `None` below the confidence floor.
#[cfg(test)]
fn score(r: &ResourceLite, c: &Candidate) -> Option<(f64, &'static str)> {
    score_words(&resource_words(r), &candidate_words(c))
}

fn score_words(r: &ResourceWords, c: &CandidateWords) -> Option<(f64, &'static str)> {
    if r.isbn.is_some() && r.isbn == c.isbn {
        return Some((1.0, "isbn"));
    }
    // The whole (main) title appears in the file's name.
    // A title with one significant word ("Politics", "A Summa of the Summa")
    // must also appear as written, or any book sharing that word would match.
    let as_written =
        r.main.len() > 1 || format!(" {} ", c.name).contains(&format!(" {} ", r.phrase));
    if !r.main.is_empty() && r.main.is_subset(&c.bag) && as_written {
        let author_hit = r.surnames.iter().any(|t| c.bag.contains(t));
        let is_extra = |t: &&String| {
            !r.full.contains(*t)
                && !r.author.contains(*t)
                && !NOISE.contains(&t.as_str())
                && !is_number_like(t)
        };
        let extras = c.bag.iter().filter(is_extra).count();
        let precision = r.main.len() as f64 / (r.main.len() + extras) as f64;
        // The title stands alone between punctuation ("Zero to One_ Notes on…"),
        // as opposed to running on into a longer one ("Calculus on Manifolds").
        let stands_alone = extras == 0
            || c.segments
                .iter()
                .any(|seg| r.main.is_subset(seg) && !seg.iter().any(|t| is_extra(&t)));
        if author_hit && stands_alone {
            return Some((1.0 + 0.3 * precision, "title+author"));
        }
        // Not confirmed: offered for the user to tick, never pre-checked. The
        // name must be little more than the title (unless the right author is
        // on it), and a one-word title must be the whole name.
        let close_enough = r.main.len() >= 2 && (author_hit || extras <= r.main.len());
        if extras == 0 || close_enough {
            return Some((precision, "title"));
        }
    }
    // Near-miss titles (a word missing or added) with separate title/author
    // metadata, as Calibre provides.
    let tj = jaccard(&r.full, &c.title);
    let aj = jaccard(&r.author, &c.author);
    if tj >= 0.7 || (tj >= 0.5 && aj >= 0.34) {
        let method = if aj >= 0.34 { "title+author" } else { "title" };
        Some((tj + 0.3 * aj, method))
    } else {
        None
    }
}

/// For each resource pick its best candidate (ISBN beats title; then score; then
/// a readable format). Builds the proposals and counts what was left unmatched.
fn match_resources(
    resources: &[ResourceLite],
    candidates: &[Candidate],
) -> (Vec<LinkProposal>, i64, HashSet<usize>) {
    let cand_words: Vec<CandidateWords> = candidates.iter().map(candidate_words).collect();
    let hits: Vec<Vec<(usize, f64, &'static str)>> = resources
        .iter()
        .map(|r| {
            let rw = resource_words(r);
            cand_words
                .iter()
                .enumerate()
                .filter_map(|(i, cw)| score_words(&rw, cw).map(|(s, m)| (i, s, m)))
                .collect()
        })
        .collect();
    // A file that names its author belongs to that author's book: don't also
    // offer it, on title alone, to a different book that shares the title.
    let claimed: HashSet<usize> = hits
        .iter()
        .flatten()
        .filter(|(_, _, method)| *method != "title")
        .map(|(i, _, _)| *i)
        .collect();

    let mut proposals = Vec::new();
    let mut unmatched = 0i64;
    let mut used: HashSet<usize> = HashSet::new();
    for (r, r_hits) in resources.iter().zip(&hits) {
        // ISBN matches rank first, then author-confirmed ones. Among confirmed
        // matches a file the app can open beats a closer-named one it can't;
        // among unconfirmed ones the closer name wins and format breaks ties.
        let rank = |&(i, s, method): &(usize, f64, &'static str)| {
            let format = candidates[i].format.as_str();
            let confirmed = method != "title";
            let readable = if is_readable(format) { 1.0 } else { 0.0 };
            let (first, second) = if confirmed {
                (readable, s)
            } else {
                (s, readable)
            };
            (
                method == "isbn",
                confirmed,
                first,
                second,
                -format_priority(format),
            )
        };
        let best = r_hits
            .iter()
            .filter(|(i, _, method)| *method != "title" || !claimed.contains(i))
            .fold(
                None,
                |best: Option<&(usize, f64, &'static str)>, hit| match best {
                    Some(b) if rank(hit) <= rank(b) => Some(b),
                    _ => Some(hit),
                },
            );
        match best {
            Some(&(i, s, method)) => {
                used.insert(i);
                proposals.push(LinkProposal {
                    resource_id: r.id,
                    resource_title: r.title.clone(),
                    track_name: r.track_name.clone(),
                    file_path: candidates[i].path.clone(),
                    format: candidates[i].format.clone(),
                    method: method.to_string(),
                    score: (s * 100.0).round() / 100.0,
                    already_linked: r.already_linked,
                });
            }
            None => unmatched += 1,
        }
    }
    (proposals, unmatched, used)
}

// ---- Filesystem + DB -------------------------------------------------------

fn ext_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| DOC_EXTS.contains(&e.as_str()))
}

/// Build a candidate from a document file, preferring a sibling `metadata.opf`.
fn candidate_for(path: &Path, format: String) -> Candidate {
    let opf = path.with_file_name("metadata.opf");
    let meta = std::fs::read_to_string(&opf).ok().map(|x| parse_opf(&x));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    // Filenames like "Leviathan -- Hobbes, Thomas" → title / author split.
    let (fname_title, fname_author) = match stem.split_once(" -- ") {
        Some((t, a)) => (t.trim().to_string(), Some(a.trim().to_string())),
        None => (stem.clone(), None),
    };
    let (title, author, isbn) = match meta {
        Some(m) => (
            m.title.unwrap_or(fname_title),
            m.author.or(fname_author),
            m.isbn,
        ),
        None => (fname_title, fname_author, None),
    };
    let isbn = isbn.or_else(|| isbn_in_name(&stem));
    Candidate {
        path: path.to_string_lossy().into_owned(),
        format,
        title,
        author,
        isbn,
    }
}

/// Recursively gather candidate document files under `root` (bounded).
fn collect_candidates(root: &Path) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if out.len() >= MAX_FILES {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            // Use the non-following file type: never descend into a symlink or
            // Windows junction, so a directory cycle can't hang the walk. (is_dir()
            // would resolve the link and re-push an ancestor forever.)
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                stack.push(p);
            } else if let Some(fmt) = ext_of(&p) {
                out.push(candidate_for(&p, fmt));
                if out.len() >= MAX_FILES {
                    break;
                }
            }
        }
    }
    out
}

fn load_resources(conn: &Connection) -> Result<Vec<ResourceLite>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.title, r.author, r.isbn, t.name, r.file_path
         FROM resource r LEFT JOIN track t ON t.id=r.track_id
         ORDER BY t.sort_order, r.sort_order, r.id",
    )?;
    let rows = stmt
        .query_map([], |row| {
            let file_path: Option<String> = row.get(5)?;
            Ok(ResourceLite {
                id: row.get(0)?,
                title: row.get(1)?,
                author: row.get(2)?,
                isbn: row.get(3)?,
                track_name: row.get(4)?,
                already_linked: file_path.is_some(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Dry-run: walk `root`, match against seeded resources, return proposals.
pub fn scan(conn: &Connection, root: &str) -> Result<LinkScan> {
    let candidates = collect_candidates(Path::new(root));
    let resources = load_resources(conn)?;
    let (proposals, unmatched, used) = match_resources(&resources, &candidates);
    Ok(LinkScan {
        root: root.to_string(),
        files_scanned: candidates.len() as i64,
        files_unused: (candidates.len() - used.len()) as i64,
        unmatched_resources: unmatched,
        proposals,
    })
}

/// Write the approved links. Each path must name an existing document file (boundary check
/// mirrors `set_resource_file`). Returns how many were applied.
pub fn apply(conn: &Connection, links: &[(i64, String)], now: &str) -> Result<i64> {
    let mut applied = 0i64;
    for (id, path) in links {
        if crate::util::is_document_file(Path::new(path)) {
            conn.execute(
                "UPDATE resource SET file_path=?2, updated_at=?3 WHERE id=?1",
                rusqlite::params![id, path, now],
            )?;
            applied += 1;
        }
    }
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_scores_titles() {
        assert_eq!(normalize("The Republic, Vol. II!"), "the republic vol ii");
        // Near-identical titles match; unrelated ones don't.
        let r = ResourceLite {
            id: 1,
            title: "Republic".into(),
            author: Some("Plato".into()),
            isbn: None,
            track_name: None,
            already_linked: false,
        };
        let good = Candidate {
            path: "/x/Republic - Plato.epub".into(),
            format: "epub".into(),
            title: "Republic".into(),
            author: Some("Plato".into()),
            isbn: None,
        };
        let bad = Candidate {
            path: "/x/Leviathan - Hobbes.epub".into(),
            format: "epub".into(),
            title: "Leviathan".into(),
            author: Some("Thomas Hobbes".into()),
            isbn: None,
        };
        assert!(score(&r, &good).is_some());
        assert!(score(&r, &bad).is_none());
    }

    #[test]
    fn isbn_match_wins_and_extracts() {
        assert_eq!(
            extract_isbn("978-0-19-953782-2").as_deref(),
            Some("9780199537822")
        );
        assert_eq!(
            extract_isbn("urn:isbn:9780199537822").as_deref(),
            Some("9780199537822")
        );
        assert_eq!(extract_isbn("B000FC10HA"), None); // ASIN is not an ISBN
        let r = ResourceLite {
            id: 1,
            title: "Confessions".into(),
            author: Some("Augustine".into()),
            isbn: Some("9780199537822".into()),
            track_name: None,
            already_linked: false,
        };
        // Different title, but the ISBN matches → high-confidence isbn method.
        let c = Candidate {
            path: "/x/conf.epub".into(),
            format: "epub".into(),
            title: "Confessiones".into(),
            author: None,
            isbn: Some("9780199537822".into()),
        };
        assert_eq!(score(&r, &c), Some((1.0, "isbn")));
    }

    #[test]
    fn parses_calibre_opf() {
        let xml = r#"<?xml version='1.0'?><package><metadata xmlns:dc="x" xmlns:opf="y">
            <dc:identifier opf:scheme="calibre" id="calibre_id">26</dc:identifier>
            <dc:title>The 22 Immutable Laws of Marketing</dc:title>
            <dc:creator opf:role="aut">Al Ries</dc:creator>
            <dc:creator opf:role="aut">Jack Trout</dc:creator>
            <dc:identifier opf:scheme="ISBN">978-0-88730-666-0</dc:identifier>
            </metadata></package>"#;
        let m = parse_opf(xml);
        assert_eq!(
            m.title.as_deref(),
            Some("The 22 Immutable Laws of Marketing")
        );
        assert_eq!(m.author.as_deref(), Some("Al Ries, Jack Trout"));
        assert_eq!(m.isbn.as_deref(), Some("9780887306660"));
    }

    #[test]
    fn opf_tag_match_requires_terminator() {
        // A longer-named sibling tag before the real one must not be captured.
        let xml = "<dc:title-sort>SORT</dc:title-sort><dc:title>Real Title</dc:title>";
        assert_eq!(
            first_tag_text(xml, "dc:title").as_deref(),
            Some("Real Title")
        );
        assert_eq!(
            all_tag_texts(xml, "dc:title"),
            vec!["Real Title".to_string()]
        );
        // Self-closing / attribute forms still resolve the real element.
        let attr = r#"<dc:title id="t">Hello</dc:title>"#;
        assert_eq!(first_tag_text(attr, "dc:title").as_deref(), Some("Hello"));
    }

    #[test]
    fn prefers_epub_over_pdf_on_equal_match() {
        let resources = vec![ResourceLite {
            id: 1,
            title: "Meditations".into(),
            author: Some("Marcus Aurelius".into()),
            isbn: None,
            track_name: None,
            already_linked: false,
        }];
        let candidates = vec![
            Candidate {
                path: "/x/Meditations.pdf".into(),
                format: "pdf".into(),
                title: "Meditations".into(),
                author: Some("Marcus Aurelius".into()),
                isbn: None,
            },
            Candidate {
                path: "/x/Meditations.epub".into(),
                format: "epub".into(),
                title: "Meditations".into(),
                author: Some("Marcus Aurelius".into()),
                isbn: None,
            },
        ];
        let (proposals, unmatched, _) = match_resources(&resources, &candidates);
        assert_eq!(unmatched, 0);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].format, "epub", "readable format preferred");
    }

    // ---- Someone else's library ------------------------------------------
    //
    // The first user's files were named "Title -- Author". A friend's are not:
    // these tests pin the matcher against the naming styles real libraries use.

    fn res(id: i64, title: &str, author: &str) -> ResourceLite {
        ResourceLite {
            id,
            title: title.into(),
            author: Some(author.into()),
            isbn: None,
            track_name: None,
            already_linked: false,
        }
    }

    fn file(name: &str) -> Candidate {
        let path = Path::new(name);
        candidate_for(path, ext_of(path).unwrap())
    }

    fn matched(r: &ResourceLite, name: &str) -> bool {
        score(r, &file(name)).is_some()
    }

    #[test]
    fn matches_common_file_naming_styles() {
        let leviathan = res(1, "Leviathan", "Thomas Hobbes");
        for name in [
            "Leviathan.epub",
            "Thomas Hobbes - Leviathan.epub",
            "Leviathan - Thomas Hobbes.pdf",
            "Hobbes, Thomas - Leviathan (Penguin Classics).epub",
            "leviathan_hobbes.epub",
            "Leviathan -- Hobbes, Thomas.epub",
        ] {
            assert!(matched(&leviathan, name), "should match: {name}");
        }
        let russell = res(2, "A History of Western Philosophy", "Bertrand Russell");
        for name in [
            "bertrand_russell_a_history_of_western_philosophy.epub",
            "A History of Western Philosophy by Bertrand Russell.epub",
            "[Bertrand Russell] A History of Western Philosophy (Routledge Classics).epub",
        ] {
            assert!(matched(&russell, name), "should match: {name}");
        }
    }

    #[test]
    fn a_subtitle_on_either_side_does_not_prevent_a_match() {
        // The file carries a subtitle the seed lacks…
        assert!(matched(
            &res(1, "Zero to One", "Peter Thiel"),
            "Zero to One_ Notes on Startups, or How to Build the Future - Peter Thiel.epub"
        ));
        assert!(matched(
            &res(2, "The Silk Roads", "Peter Frankopan"),
            "[Peter Frankopan] The Silk Roads A New History of the World.epub"
        ));
        // …or the seed carries one the file lacks.
        assert!(matched(
            &res(
                3,
                "Present at the Creation: My Years in the State Department",
                "Dean Acheson"
            ),
            "Present at the Creation - Dean Acheson.epub"
        ));
    }

    #[test]
    fn apostrophes_do_not_split_words() {
        assert!(matched(
            &res(1, "Wheelock's Latin", "Frederic Wheelock"),
            "Wheelocks Latin 7th Edition.pdf"
        ));
    }

    #[test]
    fn an_isbn_in_the_file_name_is_used() {
        let mut r = res(1, "Republic", "Plato");
        r.isbn = Some("9780872201361".into());
        let (_, method) = score(&r, &file("9780872201361.epub")).expect("isbn match");
        assert_eq!(method, "isbn");
    }

    /// A one-word title is too weak on its own: it must be the whole file
    /// name, or the author must be there too.
    #[test]
    fn a_one_word_title_needs_the_author_or_an_exact_name() {
        let politics = res(1, "Politics", "Aristotle");
        assert!(matched(&politics, "Politics.epub"));
        assert!(matched(&politics, "Aristotle - Politics.epub"));
        assert!(!matched(
            &politics,
            "The Politics of Fear - Frank Furedi.epub"
        ));
        assert!(!matched(
            &politics,
            "Politics Among Nations - Hans Morgenthau.epub"
        ));
    }

    #[test]
    fn unrelated_files_never_match() {
        let all = [
            res(1, "Leviathan", "Thomas Hobbes"),
            res(2, "A History of Western Philosophy", "Bertrand Russell"),
            res(3, "The Art of War", "Sun Tzu"),
            res(4, "Principles of Economics", "N. Gregory Mankiw"),
        ];
        for name in [
            "Harry Potter and the Philosopher's Stone.epub",
            "invoice-2024.pdf",
            "A History of Western Music - Grout.pdf",
            "The Art of Electronics - Horowitz.pdf",
            "Principles of Corporate Finance - Brealey.pdf",
        ] {
            for r in &all {
                assert!(!matched(r, name), "{} must not match {name}", r.title);
            }
        }
    }

    /// Several books share a title. A file that names one author belongs to
    /// that author's book only.
    #[test]
    fn same_title_books_are_told_apart_by_author() {
        let resources = [
            res(1, "The Art of War", "Sun Tzu"),
            res(2, "The Art of War", "Niccolò Machiavelli"),
            res(3, "Classical Mechanics", "John R. Taylor"),
            res(4, "Classical Mechanics", "Herbert Goldstein"),
        ];
        let candidates = [
            file("Sun Tzu - The Art of War.epub"),
            file("Machiavelli - The Art of War.epub"),
            file("Classical Mechanics - John R. Taylor.pdf"),
        ];
        let (proposals, unmatched, _) = match_resources(&resources, &candidates);
        let got: Vec<(i64, &str)> = proposals
            .iter()
            .map(|p| (p.resource_id, p.file_path.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, "Sun Tzu - The Art of War.epub"),
                (2, "Machiavelli - The Art of War.epub"),
                (3, "Classical Mechanics - John R. Taylor.pdf"),
            ]
        );
        assert_eq!(unmatched, 1, "Goldstein's book has no file and gets none");
    }

    /// A file that names no author is offered to every book with that title —
    /// the user reviews proposals before anything is applied.
    #[test]
    fn an_authorless_file_is_offered_to_each_same_title_book() {
        let resources = [
            res(1, "Leviathan", "Thomas Hobbes"),
            res(2, "Leviathan", "Thomas Hobbes"),
        ];
        let (proposals, _, _) = match_resources(&resources, &[file("Leviathan.epub")]);
        assert_eq!(proposals.len(), 2);
    }

    #[test]
    fn a_file_the_app_can_open_beats_a_closer_named_one_it_cannot() {
        let resources = [res(1, "Classical Mechanics", "John R. Taylor")];
        let candidates = [
            file("Classical Mechanics.djvu"),
            file("Classical Mechanics - Unknown.epub"),
            file("Classical Mechanics 2nd Edition.mobi"),
        ];
        let (proposals, _, _) = match_resources(&resources, &candidates);
        assert_eq!(proposals[0].format, "epub");
    }

    #[test]
    fn an_author_name_before_a_colon_is_not_the_title() {
        let selections = res(
            1,
            "Aristotle: Selections (De Anima, Metaphysics, Organon)",
            "Aristotle",
        );
        assert!(!matched(&selections, "Aristotle's ''Politics''.epub"));
        assert!(matched(
            &selections,
            "Aristotle Selections - De Anima, Metaphysics, Organon.epub"
        ));
    }

    #[test]
    fn a_title_with_one_significant_word_must_appear_as_written() {
        let summa = res(1, "A Summa of the Summa", "Thomas Aquinas / Peter Kreeft");
        assert!(!matched(&summa, "Thomas Aquinas's _Summa theologiae.epub"));
        assert!(matched(
            &summa,
            "A summa of the summa - the essential philosophical -- Kreeft, Peter.epub"
        ));
        assert!(matched(
            &res(2, "The Prince", "Niccolò Machiavelli"),
            "Machiavelli_ The Prince.epub"
        ));
    }

    fn method(r: &ResourceLite, name: &str) -> Option<&'static str> {
        score(r, &file(name)).map(|(_, m)| m)
    }

    /// Only a surname confirms an author: a shared first name proves nothing.
    #[test]
    fn a_shared_first_name_is_not_an_author_match() {
        assert_eq!(
            method(
                &res(1, "Leviathan", "Thomas Hobbes"),
                "Leviathan - Thomas Pynchon.epub"
            ),
            None
        );
        assert_eq!(
            method(
                &res(2, "The Prince", "Niccolo Machiavelli"),
                "The Little Prince - Niccolo Ammaniti.epub"
            ),
            None
        );
        assert_ne!(
            method(
                &res(3, "On the Orthodox Faith", "John of Damascus"),
                "John Behr - The Orthodox Faith.epub"
            ),
            Some("title+author")
        );
        assert_eq!(
            method(
                &res(4, "On the Orthodox Faith", "John of Damascus"),
                "On the Orthodox Faith - John of Damascus.epub"
            ),
            Some("title+author")
        );
    }

    /// Role notes in the seed's author field are not names.
    #[test]
    fn role_markers_are_not_author_names() {
        let r = res(1, "Arthasastra", "Kautilya / Patrick Olivelle (trans.)");
        assert_eq!(method(&r, "Arthasastra (trans).epub"), Some("title"));
        assert_eq!(
            method(&r, "Arthasastra - Olivelle.epub"),
            Some("title+author")
        );
    }

    /// The right author but a different work (or a companion to it) is left
    /// for the user to tick, never pre-checked.
    #[test]
    fn right_author_but_a_longer_title_is_not_confident() {
        assert_ne!(
            method(
                &res(1, "Calculus", "Michael Spivak"),
                "Michael Spivak - Calculus on Manifolds.pdf"
            ),
            Some("title+author")
        );
        assert_ne!(
            method(
                &res(2, "Politics", "Aristotle"),
                "The Cambridge Companion to Aristotle's Politics.pdf"
            ),
            Some("title+author")
        );
        // A subtitle set off by punctuation is still the same book.
        assert_eq!(
            method(
                &res(3, "Zero to One", "Peter Thiel"),
                "Zero to One_ Notes on Startups - Peter Thiel.epub"
            ),
            Some("title+author")
        );
        assert_eq!(
            method(
                &res(4, "Wheelock's Latin", "Frederic Wheelock"),
                "Wheelock's Latin - Richard A. LaFleur.epub"
            ),
            Some("title+author")
        );
    }

    #[test]
    fn a_confident_unreadable_file_beats_a_doubtful_readable_one() {
        let resources = [
            res(1, "Politics", "Aristotle"),
            res(2, "The Art of War", "Sun Tzu"),
        ];
        let candidates = [
            file("The Cambridge Companion to Aristotle's Politics.pdf"),
            file("Aristotle - Politics.mobi"),
            file("The Art of War - Robert Greene.epub"),
            file("The Art of War.djvu"),
        ];
        let (proposals, _, _) = match_resources(&resources, &candidates);
        assert_eq!(proposals[0].file_path, "Aristotle - Politics.mobi");
        assert_eq!(proposals[1].file_path, "The Art of War.djvu");
    }

    #[test]
    fn noise_words_are_stored_in_stemmed_form() {
        for word in NOISE {
            assert_eq!(stem(word), *word, "NOISE must hold the stemmed form");
        }
    }

    #[test]
    fn apply_links_documents_only() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO resource (id, title, created_at, updated_at) VALUES (1, 'A', 'n', 'n'), (2, 'B', 'n', 'n')",
            [],
        )
        .unwrap();
        let dir = std::env::temp_dir();
        let book = dir.join(format!("mentat-apply-{}.epub", std::process::id()));
        let program = dir.join(format!("mentat-apply-{}.exe", std::process::id()));
        std::fs::write(&book, b"x").unwrap();
        std::fs::write(&program, b"x").unwrap();
        let links = [
            (1, book.to_string_lossy().into_owned()),
            (2, program.to_string_lossy().into_owned()),
        ];
        assert_eq!(apply(&conn, &links, "now").unwrap(), 1);
        let linked: Option<String> = conn
            .query_row("SELECT file_path FROM resource WHERE id=2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(linked, None, "a program must never be linked as a book");
        let _ = std::fs::remove_file(&book);
        let _ = std::fs::remove_file(&program);
    }

    /// End to end against the real bundled seed, when it has been generated.
    #[test]
    fn a_partly_matching_folder_links_what_it_can_against_the_real_seed() {
        let Ok(json) = std::fs::read_to_string("resources/mentat-curriculum.json") else {
            return;
        };
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::migrate(&conn).unwrap();
        crate::seed::import_seed(&mut conn, &json).unwrap();
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-linktest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let wanted = [
            ("sub/Thomas Hobbes - Leviathan.epub", "Leviathan"),
            (
                "bertrand_russell_a_history_of_western_philosophy.epub",
                "A History of Western Philosophy",
            ),
            (
                "Zero to One_ Notes on Startups - Peter Thiel.epub",
                "Zero to One",
            ),
            (
                "City of God (Penguin Classics) - Augustine.epub",
                "City of God",
            ),
            (
                "[Peter Frankopan] The Silk Roads A New History of the World.epub",
                "The Silk Roads",
            ),
            ("Wheelocks Latin 7th Edition.pdf", "Wheelock's Latin"),
            ("the-republic-plato.epub", "Republic"),
        ];
        let noise = [
            "Harry Potter and the Philosopher's Stone.epub",
            "invoice-2024.pdf",
        ];
        for (name, _) in wanted {
            std::fs::write(root.join(name), b"").unwrap();
        }
        for name in noise {
            std::fs::write(root.join(name), b"").unwrap();
        }

        let found = scan(&conn, &root.to_string_lossy()).unwrap();

        let base = |p: &str| {
            Path::new(p)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        for (name, title) in wanted {
            let file_name = base(name);
            assert!(
                found
                    .proposals
                    .iter()
                    .any(|p| p.resource_title == title && base(&p.file_path) == file_name),
                "{title} should be linked to {file_name}"
            );
        }
        for p in &found.proposals {
            assert!(
                !noise.contains(&base(&p.file_path).as_str()),
                "unrelated file proposed for {}",
                p.resource_title
            );
        }
        let titles: HashSet<&str> = found
            .proposals
            .iter()
            .map(|p| p.resource_title.as_str())
            .collect();
        assert_eq!(titles.len(), wanted.len(), "no stray matches: {titles:?}");
        assert_eq!(found.files_scanned, 9);
        let _ = std::fs::remove_dir_all(&root);
    }
}

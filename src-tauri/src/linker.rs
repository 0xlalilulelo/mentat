//! Curriculum file → resource auto-linker (data wiring; generic — it matches
//! strings and knows no subject). Walks a chosen library folder, derives each
//! document's title/author/ISBN (from a sibling Calibre `metadata.opf` when
//! present, else the file/folder name), and proposes a `file_path` for each
//! seeded resource by ISBN or normalized title+author. Dry-run: `scan` only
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
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn tokens(s: &str) -> HashSet<String> {
    normalize(s)
        .split_whitespace()
        .filter(|t| t.len() > 1 && !STOP.contains(t))
        .map(String::from)
        .collect()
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

/// Score a resource against a candidate. `None` below the confidence floor.
fn score(r: &ResourceLite, c: &Candidate) -> Option<(f64, &'static str)> {
    if let (Some(ri), Some(ci)) = (
        r.isbn.as_deref().and_then(extract_isbn),
        c.isbn.as_deref().and_then(extract_isbn),
    ) {
        if ri == ci {
            return Some((1.0, "isbn"));
        }
    }
    let tj = jaccard(&tokens(&r.title), &tokens(&c.title));
    let aj = match (&r.author, &c.author) {
        (Some(ra), Some(ca)) => jaccard(&tokens(ra), &tokens(ca)),
        _ => 0.0,
    };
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
    let mut proposals = Vec::new();
    let mut unmatched = 0i64;
    let mut used: HashSet<usize> = HashSet::new();

    for r in resources {
        let mut best: Option<(usize, f64, &'static str)> = None;
        for (i, c) in candidates.iter().enumerate() {
            let Some((s, method)) = score(r, c) else {
                continue;
            };
            let better = match best {
                None => true,
                Some((bi, bs, bm)) => {
                    // ISBN matches rank first; then score; then preferred format.
                    let cur = (method == "isbn", s, -format_priority(&c.format));
                    let prev = (bm == "isbn", bs, -format_priority(&candidates[bi].format));
                    cur > prev
                }
            };
            if better {
                best = Some((i, s, method));
            }
        }
        match best {
            Some((i, s, method)) => {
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

/// Write the approved links. Each path must name an existing file (boundary check
/// mirrors `set_resource_file`). Returns how many were applied.
pub fn apply(conn: &Connection, links: &[(i64, String)], now: &str) -> Result<i64> {
    let mut applied = 0i64;
    for (id, path) in links {
        if Path::new(path).is_file() {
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
}
